//! Configuration defaults and validation.

use super::types::{
    Anchor, Config, InputMode, KeyboardMode, Layer, LogLevel, PartialConfig, PartialPlugin,
    PartialSurface, Plugin, Renderer, Surface,
};
use std::collections::BTreeMap;
use std::fmt;

/// Returns whether `id` is a valid shell `app_id` (`[a-z0-9-]+`, non-empty).
pub fn is_valid_app_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Error returned when resolving and validating a [`PartialConfig`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    MissingAppId,
    InvalidAppId(String),
    MissingUi,
    EmptyUi,
    InvalidPluginName { plugin: String },
    MissingPluginPackage { plugin: String },
    SurfaceUnanchoredWidth { surface: String },
    SurfaceUnanchoredHeight { surface: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingAppId => write!(f, "app_id: missing required field"),
            Self::InvalidAppId(id) => {
                write!(f, "app_id: invalid value `{id}`, expected [a-z0-9-]+")
            }
            Self::MissingUi => write!(f, "ui: missing required field"),
            Self::EmptyUi => write!(f, "ui: must not be empty"),
            Self::InvalidPluginName { plugin } => {
                write!(
                    f,
                    "plugins: invalid plugin name `{plugin}`, expected one channel segment \
                     ([a-z0-9][a-z0-9_-]*)"
                )
            }
            Self::MissingPluginPackage { plugin } => {
                write!(
                    f,
                    "plugins.{plugin}.package: enabled plugin requires a package directory"
                )
            }
            Self::SurfaceUnanchoredWidth { surface } => {
                write!(
                    f,
                    "surfaces.{surface}.width: width 0 requires both left and right anchors"
                )
            }
            Self::SurfaceUnanchoredHeight { surface } => {
                write!(
                    f,
                    "surfaces.{surface}.height: height 0 requires both top and bottom anchors"
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {}

impl PartialConfig {
    /// Applies defaults to all omitted fields and validates the resulting [`Config`].
    pub fn resolve(self) -> Result<Config, ConfigError> {
        let app_id = self.app_id.ok_or(ConfigError::MissingAppId)?;
        if !is_valid_app_id(&app_id) {
            return Err(ConfigError::InvalidAppId(app_id));
        }

        let ui = self.ui.ok_or(ConfigError::MissingUi)?;
        if ui.is_empty() {
            return Err(ConfigError::EmptyUi);
        }

        let surfaces = self
            .surfaces
            .into_iter()
            .map(|(name, partial)| {
                let surface = resolve_surface(partial);
                validate_surface(&name, &surface)?;
                Ok((name, surface))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;

        let plugins = self
            .plugins
            .into_iter()
            .map(|(name, partial)| {
                let plugin = resolve_plugin(partial);
                validate_plugin(&name, &plugin)?;
                Ok((name, plugin))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;

        Ok(Config {
            app_id,
            name: self.name,
            version: self.version,
            ui,
            lua: self.lua,
            css: self.css.unwrap_or_default(),
            fonts: self.fonts.unwrap_or_default(),
            log_level: self.log_level.unwrap_or(LogLevel::Info),
            renderer: self.renderer.unwrap_or(Renderer::Cpu),
            surfaces,
            plugins,
            settings: self.settings,
        })
    }
}

fn resolve_surface(partial: PartialSurface) -> Surface {
    Surface {
        enabled: partial.enabled.unwrap_or(true),
        order: partial.order.unwrap_or(0),
        layer: partial.layer.unwrap_or(Layer::Top),
        anchor: partial.anchor.unwrap_or_default(),
        width: partial.width.unwrap_or(0),
        height: partial.height.unwrap_or(0),
        exclusive_zone: partial.exclusive_zone.unwrap_or(0),
        keyboard: partial.keyboard.unwrap_or(KeyboardMode::None),
        input: partial.input.unwrap_or(InputMode::Full),
        monitors: partial.monitors.unwrap_or_default(),
        singleton: partial.singleton.unwrap_or(false),
        visible: partial.visible.unwrap_or(true),
    }
}

fn resolve_plugin(partial: PartialPlugin) -> Plugin {
    Plugin {
        enabled: partial.enabled.unwrap_or(true),
        package: partial.package.unwrap_or_default(),
        restart_on_exit: partial.restart_on_exit.unwrap_or(true),
        settings: partial.settings,
    }
}

fn validate_surface(name: &str, surface: &Surface) -> Result<(), ConfigError> {
    if !surface.enabled {
        return Ok(());
    }

    if surface.width == 0
        && !(surface.anchor.contains(&Anchor::Left) && surface.anchor.contains(&Anchor::Right))
    {
        return Err(ConfigError::SurfaceUnanchoredWidth {
            surface: name.to_owned(),
        });
    }

    if surface.height == 0
        && !(surface.anchor.contains(&Anchor::Top) && surface.anchor.contains(&Anchor::Bottom))
    {
        return Err(ConfigError::SurfaceUnanchoredHeight {
            surface: name.to_owned(),
        });
    }

    Ok(())
}

fn validate_plugin(name: &str, plugin: &Plugin) -> Result<(), ConfigError> {
    // The name is the `<alias>` in `ext.<alias>.*`, so a dot would reach into another plugin.
    if name.contains('.') || !splinter_ipc::channel::is_valid_channel(name) {
        return Err(ConfigError::InvalidPluginName {
            plugin: name.to_owned(),
        });
    }
    if plugin.enabled && plugin.package.is_empty() {
        return Err(ConfigError::MissingPluginPackage {
            plugin: name.to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docs_config_example_resolves() {
        let json = r#"{
            "app_id": "caelestia",
            "name": "Caelestia",
            "version": "0.1.0",
            "ui": "dist/app.js",
            "css": ["dist/app.css"],
            "fonts": ["dist/MaterialSymbolsRounded.ttf"],
            "lua": "shell.lua",
            "log_level": "info",
            "renderer": "cpu",
            "surfaces": {
                "bar": {
                    "enabled": true,
                    "order": 0,
                    "layer": "top",
                    "anchor": ["left", "top", "bottom"],
                    "width": 48,
                    "height": 0,
                    "exclusive_zone": 48,
                    "keyboard": "none",
                    "input": "full",
                    "monitors": [],
                    "singleton": false
                },
                "launcher": {
                    "layer": "overlay",
                    "anchor": ["top", "bottom", "left", "right"],
                    "keyboard": "on_demand",
                    "input": "none",
                    "visible": false
                }
            },
            "plugins": {
                "sysload": {
                    "enabled": true,
                    "package": "plugins/sysload",
                    "restart_on_exit": true
                }
            },
            "settings": {
                "bar_count": 20,
                "favourite_apps": ["firefox", "foot"]
            }
        }"#;

        let partial: PartialConfig = serde_json::from_str(json).unwrap();
        let cfg = partial.resolve().unwrap();

        assert_eq!(cfg.app_id, "caelestia");
        assert_eq!(cfg.name.as_deref(), Some("Caelestia"));
        assert_eq!(cfg.version.as_deref(), Some("0.1.0"));
        assert_eq!(cfg.ui, "dist/app.js");
        assert_eq!(cfg.css, vec!["dist/app.css"]);
        assert_eq!(cfg.fonts, vec!["dist/MaterialSymbolsRounded.ttf"]);
        assert_eq!(cfg.lua.as_deref(), Some("shell.lua"));
        assert_eq!(cfg.log_level, LogLevel::Info);
        assert_eq!(cfg.renderer, Renderer::Cpu);

        let bar = &cfg.surfaces["bar"];
        assert!(bar.enabled);
        assert_eq!(bar.order, 0);
        assert_eq!(bar.layer, Layer::Top);
        assert_eq!(bar.anchor, vec![Anchor::Left, Anchor::Top, Anchor::Bottom]);
        assert_eq!(bar.width, 48);
        assert_eq!(bar.height, 0);
        assert_eq!(bar.exclusive_zone, 48);
        assert_eq!(bar.keyboard, KeyboardMode::None);
        assert_eq!(bar.input, InputMode::Full);
        assert!(bar.monitors.is_empty());
        assert!(!bar.singleton);
        assert!(bar.visible);

        let launcher = &cfg.surfaces["launcher"];
        assert!(launcher.enabled);
        assert_eq!(launcher.order, 0);
        assert_eq!(launcher.layer, Layer::Overlay);
        assert_eq!(
            launcher.anchor,
            vec![Anchor::Top, Anchor::Bottom, Anchor::Left, Anchor::Right]
        );
        assert_eq!(launcher.width, 0);
        assert_eq!(launcher.height, 0);
        assert_eq!(launcher.exclusive_zone, 0);
        assert_eq!(launcher.keyboard, KeyboardMode::OnDemand);
        assert_eq!(launcher.input, InputMode::None);
        assert!(launcher.monitors.is_empty());
        assert!(!launcher.singleton);
        assert!(!launcher.visible);

        let sysload = &cfg.plugins["sysload"];
        assert!(sysload.enabled);
        assert_eq!(sysload.package, "plugins/sysload");
        assert!(sysload.restart_on_exit);

        assert_eq!(cfg.settings.get("bar_count"), Some(&serde_json::json!(20)));
        assert_eq!(
            cfg.settings.get("favourite_apps"),
            Some(&serde_json::json!(["firefox", "foot"]))
        );
    }

    #[test]
    fn all_defaults_applied() {
        let partial: PartialConfig = serde_json::from_str(
            r#"{
                "app_id": "minimal",
                "ui": "app.js",
                "surfaces": {
                    "full": {
                        "anchor": ["left", "right", "top", "bottom"]
                    }
                },
                "plugins": {
                    "p": {
                        "package": "my-plugin"
                    }
                }
            }"#,
        )
        .unwrap();

        let cfg = partial.resolve().unwrap();
        assert_eq!(cfg.name, None);
        assert_eq!(cfg.version, None);
        assert_eq!(cfg.lua, None);
        assert!(cfg.css.is_empty());
        assert!(cfg.fonts.is_empty());
        assert_eq!(cfg.log_level, LogLevel::Info);
        assert_eq!(cfg.renderer, Renderer::Cpu);
        assert!(cfg.settings.is_empty());

        let surf = &cfg.surfaces["full"];
        assert!(surf.enabled);
        assert_eq!(surf.order, 0);
        assert_eq!(surf.layer, Layer::Top);
        assert_eq!(surf.width, 0);
        assert_eq!(surf.height, 0);
        assert_eq!(surf.exclusive_zone, 0);
        assert_eq!(surf.keyboard, KeyboardMode::None);
        assert_eq!(surf.input, InputMode::Full);
        assert!(surf.monitors.is_empty());
        assert!(!surf.singleton);
        assert!(surf.visible);

        let plug = &cfg.plugins["p"];
        assert!(plug.enabled);
        assert!(plug.settings.expose().is_empty());
        assert!(plug.restart_on_exit);
    }

    #[test]
    fn validate_app_id_cases() {
        assert!(is_valid_app_id("myshell"));
        assert!(is_valid_app_id("my-shell"));
        assert!(is_valid_app_id("shell2"));
        assert!(is_valid_app_id("my-shell-2"));
        assert!(!is_valid_app_id(""));
        assert!(!is_valid_app_id("MyShell"));
        assert!(!is_valid_app_id("My-Shell"));
        assert!(!is_valid_app_id("my_shell"));
        assert!(!is_valid_app_id("my shell"));
        assert!(!is_valid_app_id("myshell!"));
    }

    #[test]
    fn config_error_cases_and_field_paths() {
        let missing_id = PartialConfig {
            ui: Some("app.js".into()),
            ..Default::default()
        }
        .resolve()
        .unwrap_err();
        assert_eq!(missing_id, ConfigError::MissingAppId);
        assert!(missing_id.to_string().contains("app_id"));

        let invalid_id = PartialConfig {
            app_id: Some("MyShell".into()),
            ui: Some("app.js".into()),
            ..Default::default()
        }
        .resolve()
        .unwrap_err();
        assert_eq!(invalid_id, ConfigError::InvalidAppId("MyShell".into()));
        assert!(invalid_id.to_string().contains("app_id"));

        let missing_ui = PartialConfig {
            app_id: Some("ok".into()),
            ..Default::default()
        }
        .resolve()
        .unwrap_err();
        assert_eq!(missing_ui, ConfigError::MissingUi);
        assert!(missing_ui.to_string().contains("ui"));

        let empty_ui = PartialConfig {
            app_id: Some("ok".into()),
            ui: Some(String::new()),
            ..Default::default()
        }
        .resolve()
        .unwrap_err();
        assert_eq!(empty_ui, ConfigError::EmptyUi);
        assert!(empty_ui.to_string().contains("ui"));

        let missing_package: PartialConfig =
            serde_json::from_str(r#"{"app_id": "ok", "ui": "app.js", "plugins": {"sysload": {}}}"#)
                .unwrap();
        let err = missing_package.resolve().unwrap_err();
        assert_eq!(
            err,
            ConfigError::MissingPluginPackage {
                plugin: "sysload".into()
            }
        );
        assert!(err.to_string().contains("plugins.sysload.package"));

        let empty_package: PartialConfig = serde_json::from_str(
            r#"{"app_id": "ok", "ui": "app.js", "plugins": {"sysload": {"package": ""}}}"#,
        )
        .unwrap();
        let err = empty_package.resolve().unwrap_err();
        assert_eq!(
            err,
            ConfigError::MissingPluginPackage {
                plugin: "sysload".into()
            }
        );
        assert!(err.to_string().contains("plugins.sysload.package"));

        let bad_width: PartialConfig = serde_json::from_str(
            r#"{"app_id": "ok", "ui": "app.js", "surfaces": {"bar": {"width": 0, "height": 48, "anchor": ["left", "top", "bottom"]}}}"#,
        )
        .unwrap();
        let err = bad_width.resolve().unwrap_err();
        assert_eq!(
            err,
            ConfigError::SurfaceUnanchoredWidth {
                surface: "bar".into()
            }
        );
        assert!(err.to_string().contains("surfaces.bar.width"));

        let bad_height: PartialConfig = serde_json::from_str(
            r#"{"app_id": "ok", "ui": "app.js", "surfaces": {"bar": {"width": 48, "height": 0, "anchor": ["left", "right", "top"]}}}"#,
        )
        .unwrap();
        let err = bad_height.resolve().unwrap_err();
        assert_eq!(
            err,
            ConfigError::SurfaceUnanchoredHeight {
                surface: "bar".into()
            }
        );
        assert!(err.to_string().contains("surfaces.bar.height"));
    }

    #[test]
    fn disabled_surface_and_plugin_skip_checks() {
        let partial: PartialConfig = serde_json::from_str(
            r#"{
                "app_id": "ok",
                "ui": "app.js",
                "surfaces": {
                    "bar": {
                        "enabled": false,
                        "width": 0,
                        "height": 0,
                        "anchor": []
                    }
                },
                "plugins": {
                    "sysload": {
                        "enabled": false
                    }
                }
            }"#,
        )
        .unwrap();

        let cfg = partial.resolve().unwrap();
        assert!(!cfg.surfaces["bar"].enabled);
        assert!(!cfg.plugins["sysload"].enabled);
        assert!(cfg.plugins["sysload"].package.is_empty());
    }
}
