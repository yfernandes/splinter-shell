//! Config reload (`docs/config.md` → Reload): what changed between the running config and the
//! one just read from disk.
//!
//! Pure: [`diff`] compares two resolved configs, and the run loop applies the result. `[settings]`
//! goes out on `config.settings`, changed surfaces are recreated while the others keep their
//! pages, and the plugin diff waits for the supervisor (Wave 2). Keys read only at startup, such
//! as `ui` or `renderer`, are listed so the caller can say a restart is needed.

use std::collections::BTreeMap;

use splinter_ipc::schema::shell::ReloadReply;

use crate::config::Config;

/// Names added, removed or changed in a `[surfaces.*]` or `[plugins.*]` map.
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

/// What a reload has to apply.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Diff {
    /// The new `[settings]`, if they changed.
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,
    pub surfaces: NameDiff,
    pub plugins: NameDiff,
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
pub fn diff(old: &Config, new: &Config) -> Diff {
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
        plugins: NameDiff::of(&old.plugins, &new.plugins),
        restart,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::config::{PartialConfig, Plugin};

    /// A resolved config from TOML.
    fn config(toml: &str) -> Config {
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
        partial.resolve().unwrap()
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
        new.surfaces.remove("bar");
        let mut osd = old.surfaces["dock"].clone();
        osd.layer = crate::config::Layer::Overlay;
        new.surfaces.insert("osd".into(), osd);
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

    #[test]
    fn plugins_are_diffed() {
        let plugin = |cmd: &str| Plugin {
            enabled: true,
            command: vec![cmd.into()],
            events: vec![],
            commands: vec![],
            subscribe: vec![],
            restart_on_exit: true,
        };
        let mut old = config("");
        old.plugins.insert("a".into(), plugin("a"));
        old.plugins.insert("b".into(), plugin("b"));
        let mut new = old.clone();
        new.plugins.insert("b".into(), plugin("b2"));
        new.plugins.remove("a");
        new.plugins.insert("c".into(), plugin("c"));
        let d = diff(&old, &new);
        assert_eq!(
            d.plugins,
            NameDiff {
                added: vec!["c".into()],
                removed: vec!["a".into()],
                changed: vec!["b".into()],
            }
        );
        assert!(d.surfaces.is_empty());
    }

    #[test]
    fn startup_keys_need_a_restart() {
        let old = config("");
        let mut new = old.clone();
        new.ui = "other.js".into();
        new.css = vec!["x.css".into()];
        new.renderer = match old.renderer {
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
