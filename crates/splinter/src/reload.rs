//! Config reload (`docs/config.md` → Reload): what changed between the running config and the
//! one just read from disk.
//!
//! Pure: [`diff`] compares two loaded configs, and the run loop applies the result. `[settings]`
//! goes out on `config.settings`, changed surfaces are recreated while the others keep their
//! pages, and the plugin diff waits for the supervisor (W2-10). Keys read only at startup, such
//! as `ui` or `renderer`, are listed so the caller can say a restart is needed.

use std::collections::BTreeMap;

use splinter_ipc::schema::shell::ReloadReply;

use crate::config::load::Loaded;
use crate::config::packages::{PluginLaunch, PluginPlan};

/// Names added, removed or changed in a `[surfaces.*]` map.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NameDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

impl NameDiff {
    fn of<T: PartialEq>(old: &BTreeMap<String, T>, new: &BTreeMap<String, T>) -> Self {
        let mut diff = Self::default();
        for (name, value) in new {
            match old.get(name) {
                None => diff.added.push(name.clone()),
                Some(previous) if previous != value => diff.changed.push(name.clone()),
                Some(_) => {}
            }
        }
        diff.removed = old
            .keys()
            .filter(|name| !new.contains_key(*name))
            .cloned()
            .collect();
        diff
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }

    /// Every name that differs, sorted.
    pub fn all(&self) -> Vec<String> {
        let mut all: Vec<String> = self
            .added
            .iter()
            .chain(&self.removed)
            .chain(&self.changed)
            .cloned()
            .collect();
        all.sort();
        all
    }
}

/// Aliases of the running plugins that differ in the new plan, each in one list and sorted.
/// Plugins that aren't listed keep running.
///
/// Package ids are unique within a plan but can move between aliases, so stop everything in
/// `removed` and `replaced` before starting `added` and `replaced`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PluginDiff {
    /// Start: new or newly enabled.
    pub added: Vec<String>,
    /// Stop: gone or disabled.
    pub removed: Vec<String>,
    /// Stop, then start: something other than the settings changed.
    pub replaced: Vec<String>,
    /// Keep the instance and update its `plugin.<id>.config`.
    pub settings: Vec<String>,
}

impl PluginDiff {
    fn of(old: &PluginPlan, new: &PluginPlan) -> Self {
        let names = NameDiff::of(old, new);
        let (settings, replaced) = names.changed.into_iter().partition(|alias| {
            let with_new_settings = PluginLaunch {
                settings: new[alias].settings.clone(),
                ..old[alias].clone()
            };
            with_new_settings == new[alias]
        });
        Self {
            added: names.added,
            removed: names.removed,
            replaced,
            settings,
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Every alias that differs, sorted.
    pub fn all(&self) -> Vec<String> {
        let mut all = [
            self.added.as_slice(),
            &self.removed,
            &self.replaced,
            &self.settings,
        ]
        .concat();
        all.sort();
        all
    }
}

/// What a reload has to apply.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Diff {
    /// The new `[settings]`, if they changed.
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,
    pub surfaces: NameDiff,
    pub plugins: PluginDiff,
    /// Top-level keys that changed but are only read at startup.
    pub restart: Vec<&'static str>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.settings.is_none()
            && self.surfaces.is_empty()
            && self.plugins.is_empty()
            && self.restart.is_empty()
    }

    /// The `shell.reload` reply.
    pub fn reply(&self) -> ReloadReply {
        ReloadReply {
            settings: self.settings.is_some(),
            surfaces: self.surfaces.all(),
            plugins: self.plugins.all(),
            restart: self.restart.iter().map(|key| (*key).to_owned()).collect(),
        }
    }
}

/// What changed from `old` to `new`.
pub fn diff(old: &Loaded, new: &Loaded) -> Diff {
    let plugins = PluginDiff::of(&old.plugins, &new.plugins);
    let (old, new) = (&old.config, &new.config);
    let mut restart = Vec::new();
    let mut check = |key: &'static str, same: bool| {
        if !same {
            restart.push(key);
        }
    };
    check("app_id", old.app_id == new.app_id);
    check("ui", old.ui == new.ui);
    check("lua", old.lua == new.lua);
    check("css", old.css == new.css);
    check("fonts", old.fonts == new.fonts);
    check("log_level", old.log_level == new.log_level);
    check("renderer", old.renderer == new.renderer);
    Diff {
        settings: (old.settings != new.settings).then(|| new.settings.clone()),
        surfaces: NameDiff::of(&old.surfaces, &new.surfaces),
        plugins,
        restart,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::config::PartialConfig;
    use crate::config::packages::fixture::{HELLO, Shell};

    /// A resolved config from TOML.
    fn config(toml: &str) -> Loaded {
        let base = r#"
            app_id = "test"
            ui = "ui.js"
            [surfaces.bar]
            anchor = ["top", "left", "right"]
            height = 30
            [surfaces.dock]
            anchor = ["bottom"]
            height = 60
            width = 400
        "#;
        let mut partial: PartialConfig = toml::from_str(base).unwrap();
        let extra: PartialConfig = toml::from_str(toml).unwrap();
        partial = crate::config::merge::merge(partial, extra);
        Loaded {
            config: partial.resolve().unwrap(),
            plugins: PluginPlan::new(),
            warnings: vec![],
        }
    }

    #[test]
    fn same_config_is_empty() {
        let a = config("");
        let d = diff(&a, &a.clone());
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(d.reply(), ReloadReply::default());
    }

    #[test]
    fn settings_change_carries_the_new_settings() {
        let old = config("[settings]\ntheme = \"dark\"");
        let new = config("[settings]\ntheme = \"light\"\nsize = 2");
        let d = diff(&old, &new);
        let settings = d.settings.clone().unwrap();
        assert_eq!(settings["theme"], json!("light"));
        assert_eq!(settings["size"], json!(2));
        assert!(d.surfaces.is_empty() && d.plugins.is_empty() && d.restart.is_empty());
        assert!(d.reply().settings);
    }

    #[test]
    fn only_the_changed_surface_is_listed() {
        let old = config("");
        let new = config("[surfaces.dock]\nheight = 80");
        let d = diff(&old, &new);
        assert_eq!(d.surfaces.changed, ["dock"]);
        assert!(d.surfaces.added.is_empty() && d.surfaces.removed.is_empty());
        assert!(d.settings.is_none());
    }

    #[test]
    fn surfaces_added_and_removed() {
        let old = config("");
        let mut new = old.clone();
        new.config.surfaces.remove("bar");
        let mut osd = old.config.surfaces["dock"].clone();
        osd.layer = crate::config::Layer::Overlay;
        new.config.surfaces.insert("osd".into(), osd);
        let d = diff(&old, &new);
        assert_eq!(d.surfaces.added, ["osd"]);
        assert_eq!(d.surfaces.removed, ["bar"]);
        assert!(d.surfaces.changed.is_empty());
        assert_eq!(d.reply().surfaces, ["bar", "osd"]);
    }

    #[test]
    fn disabling_a_surface_is_a_change() {
        let d = diff(&config(""), &config("[surfaces.bar]\nenabled = false"));
        assert_eq!(d.surfaces.changed, ["bar"]);
    }

    /// `[plugins.<name>]` running `plugins/<name>`, then `extra` in the same table.
    fn plugin(name: &str, extra: &str) -> String {
        format!("[plugins.{name}]\npackage = \"plugins/{name}\"\n{extra}\n")
    }

    /// A shell with the packages `a`, `b` and `c`.
    fn shell(name: &str) -> Shell {
        let shell = Shell::new(name);
        for name in ["a", "b", "c"] {
            shell.package(
                name,
                &HELLO.replace("example/hello", &format!("test/{name}")),
            );
        }
        shell
    }

    #[test]
    fn plugins_added_removed_replaced_and_settings_only() {
        let shell = shell("reload-diff");
        shell.package("d", &HELLO.replace("example/hello", "test/d"));
        let load = |parts: &[String]| {
            shell.manifest(&parts.concat());
            shell.load().unwrap()
        };
        let old = load(&[plugin("a", ""), plugin("b", ""), plugin("d", "")]);
        assert!(diff(&old, &old.clone()).is_empty());

        let new_b = HELLO.replace("example/hello", "test/b")
            + "[[provides]]\n\
             capability = \"test.b@1\"\nvisibility = \"public\"\nstate = [\"x\"]\n";
        shell.package("b", &new_b);
        let new = load(&[
            plugin("b", "settings = { greeting = \"yo\" }"),
            plugin("c", ""),
            plugin("d", "settings = { greeting = \"yo\" }"),
        ]);
        let d = diff(&old, &new);
        assert_eq!(
            d.plugins,
            PluginDiff {
                added: vec!["c".into()],
                removed: vec!["a".into()],
                // Its settings changed too, which the replacement covers.
                replaced: vec!["b".into()],
                settings: vec!["d".into()],
            }
        );
        assert_eq!(d.reply().plugins, ["a", "b", "c", "d"]);
        assert!(d.surfaces.is_empty() && d.settings.is_none());
    }

    #[test]
    fn enabling_and_disabling_start_and_stop() {
        let shell = shell("reload-enable");
        shell.manifest(&plugin("a", ""));
        let on = shell.load().unwrap();
        shell.manifest(&plugin("a", "enabled = false"));
        let off = shell.load().unwrap();
        assert_eq!(diff(&on, &off).plugins.removed, ["a"]);
        assert_eq!(diff(&off, &on).plugins.added, ["a"]);
    }

    #[test]
    fn a_new_default_is_a_settings_change() {
        let shell = shell("reload-default");
        shell.manifest(&plugin("a", ""));
        let old = shell.load().unwrap();
        let manifest = HELLO.replace("example/hello", "test/a");
        shell.package("a", &manifest.replace("\"hi\"", "\"hey\""));
        let d = diff(&old, &shell.load().unwrap());
        assert_eq!(d.plugins.settings, ["a"]);
        assert!(d.plugins.replaced.is_empty());
    }

    #[test]
    fn an_invalid_replacement_keeps_the_running_config() {
        let shell = shell("reload-invalid");
        shell.manifest(&plugin("a", ""));
        let running = shell.load().unwrap();

        // `[settings]` changes too, but one bad package fails the load, so there is no diff to
        // apply and nothing half-applied.
        let good = HELLO.replace("example/hello", "test/a");
        shell.manifest(&(plugin("a", "") + "[settings]\ntheme = \"light\"\n"));
        shell.package("a", &good.replace("\"exec\"", "\"luau@1\""));
        let err = shell.load().unwrap_err();
        assert!(err.contains("`luau@1` is not supported"), "{err}");

        shell.package("a", &good);
        let d = diff(&running, &shell.load().unwrap());
        assert!(d.settings.is_some() && d.plugins.is_empty());
    }

    #[test]
    fn plugin_settings_never_show_in_the_diff_or_reply() {
        let marker = "s3cr3t-marker";
        let shell = shell("reload-private");
        shell.manifest(&plugin("a", ""));
        let old = shell.load().unwrap();
        shell.manifest(&plugin(
            "a",
            &format!("settings = {{ greeting = \"{marker}\" }}"),
        ));
        let d = diff(&old, &shell.load().unwrap());
        assert_eq!(d.plugins.settings, ["a"]);
        // `None`, so `config.settings` isn't published at all.
        assert_eq!(d.settings, None);
        let reply = serde_json::to_string(&d.reply()).unwrap();
        assert!(!format!("{d:?} {reply}").contains(marker));
    }

    #[test]
    fn startup_keys_need_a_restart() {
        let old = config("");
        let mut new = old.clone();
        new.config.ui = "other.js".into();
        new.config.css = vec!["x.css".into()];
        new.config.renderer = match old.config.renderer {
            crate::config::Renderer::Cpu => crate::config::Renderer::Gpu,
            crate::config::Renderer::Gpu => crate::config::Renderer::Cpu,
        };
        let d = diff(&old, &new);
        assert_eq!(d.restart, ["ui", "css", "renderer"]);
        assert_eq!(d.reply().restart, ["ui", "css", "renderer"]);
        assert!(d.settings.is_none() && d.surfaces.is_empty());
    }

    #[test]
    fn settings_and_surfaces_together() {
        let old = config("");
        let new = config("[settings]\na = 1\n[surfaces.bar]\nheight = 40");
        let d = diff(&old, &new);
        assert!(d.settings.is_some());
        assert_eq!(d.surfaces.changed, ["bar"]);
        assert!(!d.is_empty());
    }
}
