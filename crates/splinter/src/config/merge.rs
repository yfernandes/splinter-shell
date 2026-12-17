//! Merges the config layers. Spec: `docs/config.md` → Layering.

use super::types::{PartialConfig, PartialPlugin, PartialSurface};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Result of merging the manifest and user config layers.
#[derive(Debug, Clone, PartialEq)]
pub struct UserMerge {
    /// Merged manifest and user layers.
    ///
    /// The Lua layer is applied on top of this with [`merge`], and reload
    /// starts from it again.
    pub config: PartialConfig,
    /// Surface names defined only in the user layer, sorted.
    pub unknown_surfaces: Vec<String>,
    /// Plugin names defined only in the user layer, sorted.
    pub unknown_plugins: Vec<String>,
}

/// Merges `over` on top of `base`.
///
/// Present scalars and arrays in `over` replace those in `base` (an empty
/// array clears the base array). Named surfaces and plugins merge by key and
/// field by field. `settings` merges by key recursively for nested tables.
pub fn merge(base: PartialConfig, over: PartialConfig) -> PartialConfig {
    let PartialConfig {
        app_id: base_app_id,
        name: base_name,
        version: base_version,
        ui: base_ui,
        lua: base_lua,
        css: base_css,
        fonts: base_fonts,
        log_level: base_log_level,
        renderer: base_renderer,
        surfaces: base_surfaces,
        plugins: base_plugins,
        settings: base_settings,
    } = base;

    let PartialConfig {
        app_id: over_app_id,
        name: over_name,
        version: over_version,
        ui: over_ui,
        lua: over_lua,
        css: over_css,
        fonts: over_fonts,
        log_level: over_log_level,
        renderer: over_renderer,
        surfaces: over_surfaces,
        plugins: over_plugins,
        settings: over_settings,
    } = over;

    PartialConfig {
        app_id: over_app_id.or(base_app_id),
        name: over_name.or(base_name),
        version: over_version.or(base_version),
        ui: over_ui.or(base_ui),
        lua: over_lua.or(base_lua),
        css: over_css.or(base_css),
        fonts: over_fonts.or(base_fonts),
        log_level: over_log_level.or(base_log_level),
        renderer: over_renderer.or(base_renderer),
        surfaces: merge_named(base_surfaces, over_surfaces, merge_surface),
        plugins: merge_named(base_plugins, over_plugins, merge_plugin),
        settings: merge_settings(base_settings, over_settings),
    }
}

/// Merges `user` on top of `manifest` and reports names defined only in `user`.
pub fn merge_user(manifest: PartialConfig, user: PartialConfig) -> UserMerge {
    let unknown_surfaces = user
        .surfaces
        .keys()
        .filter(|name| !manifest.surfaces.contains_key(*name))
        .cloned()
        .collect();
    let unknown_plugins = user
        .plugins
        .keys()
        .filter(|name| !manifest.plugins.contains_key(*name))
        .cloned()
        .collect();

    UserMerge {
        config: merge(manifest, user),
        unknown_surfaces,
        unknown_plugins,
    }
}

fn merge_named<T>(
    mut base: BTreeMap<String, T>,
    over: BTreeMap<String, T>,
    merge_item: fn(T, T) -> T,
) -> BTreeMap<String, T> {
    for (name, over_item) in over {
        let merged = match base.remove(&name) {
            Some(base_item) => merge_item(base_item, over_item),
            None => over_item,
        };
        base.insert(name, merged);
    }
    base
}

fn merge_surface(base: PartialSurface, over: PartialSurface) -> PartialSurface {
    let PartialSurface {
        enabled: base_enabled,
        order: base_order,
        layer: base_layer,
        anchor: base_anchor,
        width: base_width,
        height: base_height,
        exclusive_zone: base_exclusive_zone,
        keyboard: base_keyboard,
        input: base_input,
        monitors: base_monitors,
        singleton: base_singleton,
        visible: base_visible,
    } = base;

    let PartialSurface {
        enabled: over_enabled,
        order: over_order,
        layer: over_layer,
        anchor: over_anchor,
        width: over_width,
        height: over_height,
        exclusive_zone: over_exclusive_zone,
        keyboard: over_keyboard,
        input: over_input,
        monitors: over_monitors,
        singleton: over_singleton,
        visible: over_visible,
    } = over;

    PartialSurface {
        enabled: over_enabled.or(base_enabled),
        order: over_order.or(base_order),
        layer: over_layer.or(base_layer),
        anchor: over_anchor.or(base_anchor),
        width: over_width.or(base_width),
        height: over_height.or(base_height),
        exclusive_zone: over_exclusive_zone.or(base_exclusive_zone),
        keyboard: over_keyboard.or(base_keyboard),
        input: over_input.or(base_input),
        monitors: over_monitors.or(base_monitors),
        singleton: over_singleton.or(base_singleton),
        visible: over_visible.or(base_visible),
    }
}

fn merge_plugin(base: PartialPlugin, over: PartialPlugin) -> PartialPlugin {
    let PartialPlugin {
        enabled: base_enabled,
        command: base_command,
        events: base_events,
        commands: base_commands,
        subscribe: base_subscribe,
        restart_on_exit: base_restart_on_exit,
    } = base;

    let PartialPlugin {
        enabled: over_enabled,
        command: over_command,
        events: over_events,
        commands: over_commands,
        subscribe: over_subscribe,
        restart_on_exit: over_restart_on_exit,
    } = over;

    PartialPlugin {
        enabled: over_enabled.or(base_enabled),
        command: over_command.or(base_command),
        events: over_events.or(base_events),
        commands: over_commands.or(base_commands),
        subscribe: over_subscribe.or(base_subscribe),
        restart_on_exit: over_restart_on_exit.or(base_restart_on_exit),
    }
}

fn merge_settings(mut base: Map<String, Value>, over: Map<String, Value>) -> Map<String, Value> {
    for (key, over_val) in over {
        let merged = match (base.remove(&key), over_val) {
            (Some(Value::Object(base_map)), Value::Object(over_map)) => {
                Value::Object(merge_settings(base_map, over_map))
            }
            (_, val) => val,
        };
        base.insert(key, merged);
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Anchor, InputMode, KeyboardMode, Layer, LogLevel, Renderer};
    use serde_json::json;

    fn parse(json: &str) -> PartialConfig {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn author_only_finalizes_defaults_and_author_values() {
        let author = parse(
            r#"{
                "app_id": "myshell",
                "ui": "/opt/myshell/app.js",
                "log_level": "warn"
            }"#,
        );
        let merged = merge(author, PartialConfig::default());
        let cfg = merged.resolve().unwrap();

        assert_eq!(cfg.ui, "/opt/myshell/app.js");
        assert_eq!(cfg.log_level, LogLevel::Warn);
        assert_eq!(cfg.renderer, Renderer::Cpu);
        assert!(cfg.surfaces.is_empty());
        assert!(cfg.settings.is_empty());
    }

    #[test]
    fn user_scalar_override_falls_through_for_absent_fields() {
        let author = parse(
            r#"{
                "app_id": "myshell",
                "ui": "/opt/myshell/app.js",
                "log_level": "warn",
                "settings": { "bar_count": 7 }
            }"#,
        );
        let user = parse(r#"{ "log_level": "debug" }"#);
        let cfg = merge(author, user).resolve().unwrap();

        assert_eq!(cfg.ui, "/opt/myshell/app.js");
        assert_eq!(cfg.log_level, LogLevel::Debug);
        assert_eq!(cfg.settings.get("bar_count"), Some(&json!(7)));
    }

    #[test]
    fn array_fields_replace_deterministically() {
        let author = parse(
            r#"{
                "app_id": "myshell",
                "ui": "/opt/myshell/app.js",
                "css": ["author.css"],
                "fonts": ["Author.ttf"],
                "settings": {
                    "favourite_apps": ["org.author.App"]
                }
            }"#,
        );
        let user = parse(
            r#"{
                "css": ["user.css"],
                "settings": {
                    "favourite_apps": ["org.user.App"]
                }
            }"#,
        );
        let cfg = merge(author, user).resolve().unwrap();

        assert_eq!(cfg.css, vec!["user.css"]);
        assert_eq!(cfg.fonts, vec!["Author.ttf"]);
        assert_eq!(
            cfg.settings.get("favourite_apps"),
            Some(&json!(["org.user.App"]))
        );
    }

    #[test]
    fn layer_ordering_missing_user_keeps_author_defaults() {
        let author = parse(
            r#"{
                "app_id": "myshell",
                "ui": "/opt/myshell/app.js",
                "log_level": "warn",
                "settings": { "bar_count": 5 }
            }"#,
        );
        let user = PartialConfig::default();
        let merged = merge_user(author, user);
        assert!(merged.unknown_surfaces.is_empty());
        assert!(merged.unknown_plugins.is_empty());

        let cfg = merged.config.resolve().unwrap();
        assert_eq!(cfg.ui, "/opt/myshell/app.js");
        assert_eq!(cfg.log_level, LogLevel::Warn);
        assert_eq!(cfg.settings.get("bar_count"), Some(&json!(5)));
    }

    #[test]
    fn reload_base_is_pre_lua_merged_state() {
        let author = parse(
            r#"{
                "app_id": "myshell",
                "ui": "/opt/myshell/app.js",
                "log_level": "info"
            }"#,
        );
        let user = parse(r#"{ "log_level": "debug" }"#);
        let base = merge_user(author, user).config;

        // The reload base must carry the user's log_level so a Lua reload
        // applied over it sees the user override, not the author default.
        assert_eq!(base.log_level, Some(LogLevel::Debug));
        assert_eq!(base.ui.as_deref(), Some("/opt/myshell/app.js"));

        let lua_first = parse(r#"{ "name": "First" }"#);
        let cfg_first = merge(base.clone(), lua_first).resolve().unwrap();
        assert_eq!(cfg_first.log_level, LogLevel::Debug);
        assert_eq!(cfg_first.name.as_deref(), Some("First"));

        let lua_reload = parse(r#"{ "name": "Reloaded" }"#);
        let cfg_reload = merge(base, lua_reload).resolve().unwrap();
        assert_eq!(cfg_reload.log_level, LogLevel::Debug);
        assert_eq!(cfg_reload.name.as_deref(), Some("Reloaded"));
    }

    #[test]
    fn surfaces_and_plugins_merge_by_name() {
        let manifest = parse(
            r#"{
                "app_id": "caelestia",
                "ui": "app.js",
                "surfaces": {
                    "bar": {
                        "layer": "top",
                        "anchor": ["left", "top", "bottom"],
                        "width": 48,
                        "exclusive_zone": 48
                    },
                    "osd": {
                        "layer": "overlay",
                        "anchor": ["bottom"],
                        "width": 200,
                        "height": 40
                    },
                    "manifest_only": {
                        "anchor": ["left", "right", "top", "bottom"]
                    }
                },
                "plugins": {
                    "sysload": {
                        "command": ["python3", "sysload.py"],
                        "events": ["ext.sysload.load"],
                        "subscribe": ["hyprland.*"],
                        "restart_on_exit": true
                    },
                    "audio": {
                        "command": ["audio-daemon"],
                        "events": ["ext.audio.volume"]
                    },
                    "manifest_plug": {
                        "command": ["manifest-plug"]
                    }
                }
            }"#,
        );
        let user = parse(
            r#"{
                "surfaces": {
                    "bar": { "width": 60 },
                    "osd": { "enabled": false },
                    "extra_surf": {
                        "anchor": ["top", "left", "right"],
                        "height": 32
                    }
                },
                "plugins": {
                    "sysload": { "subscribe": ["niri.*"] },
                    "audio": { "enabled": false },
                    "extra_plug": {
                        "command": ["extra-plug"]
                    }
                }
            }"#,
        );

        let merged = merge_user(manifest, user);
        assert_eq!(merged.unknown_surfaces, vec!["extra_surf"]);
        assert_eq!(merged.unknown_plugins, vec!["extra_plug"]);

        let cfg = merged.config.resolve().unwrap();

        // One field changed keeps all others.
        let bar = &cfg.surfaces["bar"];
        assert!(bar.enabled);
        assert_eq!(bar.width, 60);
        assert_eq!(bar.exclusive_zone, 48);
        assert_eq!(bar.layer, Layer::Top);
        assert_eq!(bar.anchor, vec![Anchor::Left, Anchor::Top, Anchor::Bottom]);

        let sysload = &cfg.plugins["sysload"];
        assert!(sysload.enabled);
        assert_eq!(sysload.command, vec!["python3", "sysload.py"]);
        assert_eq!(sysload.events, vec!["ext.sysload.load"]);
        assert_eq!(sysload.subscribe, vec!["niri.*"]);
        assert!(sysload.restart_on_exit);

        // `enabled = false` keeps other fields and resolves disabled.
        let osd = &cfg.surfaces["osd"];
        assert!(!osd.enabled);
        assert_eq!(osd.layer, Layer::Overlay);
        assert_eq!(osd.width, 200);
        assert_eq!(osd.height, 40);

        let audio = &cfg.plugins["audio"];
        assert!(!audio.enabled);
        assert_eq!(audio.command, vec!["audio-daemon"]);
        assert_eq!(audio.events, vec!["ext.audio.volume"]);

        // Manifest-only entries are kept.
        assert!(cfg.surfaces.contains_key("manifest_only"));
        assert!(cfg.plugins.contains_key("manifest_plug"));

        // User-only entries are added.
        assert_eq!(cfg.surfaces["extra_surf"].height, 32);
        assert_eq!(cfg.plugins["extra_plug"].command, vec!["extra-plug"]);
    }

    #[test]
    fn override_equal_to_framework_default_wins_over_manifest() {
        let manifest = parse(
            r#"{
                "app_id": "myshell",
                "ui": "app.js",
                "log_level": "warn",
                "renderer": "gpu",
                "surfaces": {
                    "bar": {
                        "anchor": ["left", "right", "top", "bottom"],
                        "singleton": true,
                        "keyboard": "exclusive",
                        "input": "none",
                        "order": 5
                    }
                },
                "plugins": {
                    "p": {
                        "command": ["p"],
                        "restart_on_exit": false
                    }
                }
            }"#,
        );
        let user = parse(
            r#"{
                "log_level": "info",
                "renderer": "cpu",
                "surfaces": {
                    "bar": {
                        "singleton": false,
                        "keyboard": "none",
                        "input": "full",
                        "order": 0
                    }
                },
                "plugins": {
                    "p": {
                        "restart_on_exit": true
                    }
                }
            }"#,
        );

        let cfg = merge(manifest, user).resolve().unwrap();
        assert_eq!(cfg.log_level, LogLevel::Info);
        assert_eq!(cfg.renderer, Renderer::Cpu);
        assert!(!cfg.surfaces["bar"].singleton);
        assert_eq!(cfg.surfaces["bar"].keyboard, KeyboardMode::None);
        assert_eq!(cfg.surfaces["bar"].input, InputMode::Full);
        assert_eq!(cfg.surfaces["bar"].order, 0);
        assert!(cfg.plugins["p"].restart_on_exit);
    }

    #[test]
    fn empty_array_in_override_clears_base_array() {
        let base = parse(
            r#"{
                "app_id": "myshell",
                "ui": "app.js",
                "css": ["a.css", "b.css"],
                "fonts": ["Font.ttf"],
                "surfaces": {
                    "bar": {
                        "anchor": ["left", "right", "top", "bottom"],
                        "monitors": ["DP-1", "HDMI-A-1"]
                    }
                },
                "plugins": {
                    "p": {
                        "command": ["p"],
                        "events": ["ext.p.tick"],
                        "commands": ["ext.p.run"],
                        "subscribe": ["hyprland.*"]
                    }
                }
            }"#,
        );
        let over = parse(
            r#"{
                "css": [],
                "fonts": [],
                "surfaces": {
                    "bar": { "monitors": [] }
                },
                "plugins": {
                    "p": {
                        "events": [],
                        "commands": [],
                        "subscribe": []
                    }
                }
            }"#,
        );

        let cfg = merge(base, over).resolve().unwrap();
        assert!(cfg.css.is_empty());
        assert!(cfg.fonts.is_empty());
        assert!(cfg.surfaces["bar"].monitors.is_empty());
        assert!(cfg.plugins["p"].events.is_empty());
        assert!(cfg.plugins["p"].commands.is_empty());
        assert!(cfg.plugins["p"].subscribe.is_empty());
    }

    #[test]
    fn settings_merge_rules() {
        let base = parse(
            r##"{
                "app_id": "myshell",
                "ui": "app.js",
                "settings": {
                    "theme": {
                        "bg": "#000000",
                        "fg": "#ffffff",
                        "nested": { "a": 1, "b": 2 }
                    },
                    "items": [1, 2, 3],
                    "table_to_scalar": { "x": 10 },
                    "scalar_to_table": 42,
                    "to_null": { "keep": false }
                }
            }"##,
        );
        let over = parse(
            r##"{
                "settings": {
                    "theme": {
                        "bg": "#111111",
                        "accent": "#ff0000",
                        "nested": { "b": 20, "c": 3 }
                    },
                    "items": [4],
                    "table_to_scalar": "flat",
                    "scalar_to_table": { "y": 99 },
                    "to_null": null
                }
            }"##,
        );

        let cfg = merge(base, over).resolve().unwrap();
        assert_eq!(
            cfg.settings.get("theme"),
            Some(&json!({
                "bg": "#111111",
                "fg": "#ffffff",
                "accent": "#ff0000",
                "nested": { "a": 1, "b": 20, "c": 3 }
            }))
        );
        assert_eq!(cfg.settings.get("items"), Some(&json!([4])));
        assert_eq!(cfg.settings.get("table_to_scalar"), Some(&json!("flat")));
        assert_eq!(
            cfg.settings.get("scalar_to_table"),
            Some(&json!({ "y": 99 }))
        );
        assert_eq!(cfg.settings.get("to_null"), Some(&Value::Null));
    }

    #[test]
    fn three_layers_manifest_user_lua() {
        let manifest = parse(
            r#"{
                "app_id": "caelestia",
                "name": "Caelestia",
                "ui": "app.js",
                "log_level": "info",
                "surfaces": {
                    "bar": {
                        "anchor": ["left", "top", "bottom"],
                        "width": 48,
                        "exclusive_zone": 48
                    }
                },
                "settings": {
                    "a": 1,
                    "b": 2,
                    "c": 3
                }
            }"#,
        );
        let user = parse(
            r#"{
                "log_level": "warn",
                "surfaces": {
                    "bar": { "width": 60 }
                },
                "settings": {
                    "b": 20,
                    "c": 30
                }
            }"#,
        );
        let lua = parse(
            r#"{
                "log_level": "debug",
                "surfaces": {
                    "bar": { "exclusive_zone": 64 }
                },
                "settings": {
                    "c": 300
                }
            }"#,
        );

        let after_user = merge_user(manifest, user).config;
        let cfg = merge(after_user, lua).resolve().unwrap();

        assert_eq!(cfg.name.as_deref(), Some("Caelestia"));
        assert_eq!(cfg.log_level, LogLevel::Debug);
        assert_eq!(cfg.surfaces["bar"].width, 60);
        assert_eq!(cfg.surfaces["bar"].exclusive_zone, 64);
        assert_eq!(cfg.settings.get("a"), Some(&json!(1)));
        assert_eq!(cfg.settings.get("b"), Some(&json!(20)));
        assert_eq!(cfg.settings.get("c"), Some(&json!(300)));
    }

    #[test]
    fn unknown_names_are_sorted_and_empty_when_all_known() {
        let manifest = parse(
            r#"{
                "app_id": "myshell",
                "ui": "app.js",
                "surfaces": {
                    "bar": { "anchor": ["left", "right", "top", "bottom"] }
                },
                "plugins": {
                    "sysload": { "command": ["sysload"] }
                }
            }"#,
        );

        let known_only = parse(
            r#"{
                "surfaces": { "bar": { "order": 1 } },
                "plugins": { "sysload": { "restart_on_exit": false } }
            }"#,
        );
        let known_res = merge_user(manifest.clone(), known_only);
        assert!(known_res.unknown_surfaces.is_empty());
        assert!(known_res.unknown_plugins.is_empty());

        let with_unknown = parse(
            r#"{
                "surfaces": {
                    "zeta": { "anchor": ["top", "bottom", "left", "right"] },
                    "bar": { "order": 1 },
                    "alpha": { "anchor": ["top", "bottom", "left", "right"] }
                },
                "plugins": {
                    "z-plug": { "command": ["z"] },
                    "sysload": { "enabled": false },
                    "a-plug": { "command": ["a"] }
                }
            }"#,
        );
        let unknown_res = merge_user(manifest, with_unknown);
        assert_eq!(unknown_res.unknown_surfaces, vec!["alpha", "zeta"]);
        assert_eq!(unknown_res.unknown_plugins, vec!["a-plug", "z-plug"]);
    }
}
