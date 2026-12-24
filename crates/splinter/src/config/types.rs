//! Config data types: partial layers and resolved configuration.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// Log verbosity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

/// Graphics renderer backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Renderer {
    #[default]
    Cpu,
    Gpu,
}

/// What a surface is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    /// A layer-shell surface.
    #[default]
    Layer,
    /// The lock screen: one per output, and only while the session is locked.
    Lock,
}

/// Wayland layer-shell layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Background,
    Bottom,
    #[default]
    Top,
    Overlay,
}

/// Wayland layer-shell edge anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Left,
    Right,
    Top,
    Bottom,
}

/// Wayland layer-shell keyboard interactivity mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardMode {
    #[default]
    None,
    Exclusive,
    OnDemand,
}

/// Pointer/touch input handling mode for a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    #[default]
    Full,
    None,
}

fn de_with_field<'de, D, T>(deserializer: D, field: &str) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map_err(|e| serde::de::Error::custom(format!("{field}: {e}")))
}

/// Named tables (`[surfaces.bar]`, `[plugins.x]`). Each entry must be a table: serde's derive
/// would also accept a positional array such as `bar = [false]`.
fn de_named_tables<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct TableOnly<T>(T);

    impl<'de, T: Deserialize<'de>> Deserialize<'de> for TableOnly<T> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct Visitor<T>(std::marker::PhantomData<T>);
            impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
                type Value = T;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a table")
                }
                // The default error quotes the string, which may be a misplaced secret.
                fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<T, E> {
                    Err(E::invalid_type(
                        serde::de::Unexpected::Other("string"),
                        &self,
                    ))
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                    T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                }
            }
            d.deserialize_map(Visitor(std::marker::PhantomData))
                .map(TableOnly)
        }
    }

    let tables = BTreeMap::<String, TableOnly<T>>::deserialize(deserializer)?;
    Ok(tables.into_iter().map(|(k, v)| (k, v.0)).collect())
}

fn de_log_level<'de, D: Deserializer<'de>>(d: D) -> Result<Option<LogLevel>, D::Error> {
    de_with_field(d, "log_level")
}

fn de_renderer<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Renderer>, D::Error> {
    de_with_field(d, "renderer")
}

fn de_kind<'de, D: Deserializer<'de>>(d: D) -> Result<Option<SurfaceKind>, D::Error> {
    de_with_field(d, "kind")
}

fn de_layer<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Layer>, D::Error> {
    de_with_field(d, "layer")
}

fn de_anchor_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Anchor>>, D::Error> {
    de_with_field(d, "anchor")
}

fn de_keyboard<'de, D: Deserializer<'de>>(d: D) -> Result<Option<KeyboardMode>, D::Error> {
    de_with_field(d, "keyboard")
}

fn de_input<'de, D: Deserializer<'de>>(d: D) -> Result<Option<InputMode>, D::Error> {
    de_with_field(d, "input")
}

/// Partial configuration deserialized from a single config layer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PartialConfig {
    pub app_id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub ui: Option<String>,
    pub lua: Option<String>,
    pub css: Option<Vec<String>>,
    pub fonts: Option<Vec<String>>,
    #[serde(deserialize_with = "de_log_level")]
    pub log_level: Option<LogLevel>,
    #[serde(deserialize_with = "de_renderer")]
    pub renderer: Option<Renderer>,
    #[serde(deserialize_with = "de_named_tables")]
    pub surfaces: BTreeMap<String, PartialSurface>,
    #[serde(deserialize_with = "de_named_tables")]
    pub plugins: BTreeMap<String, PartialPlugin>,
    pub settings: serde_json::Map<String, serde_json::Value>,
}

/// Partial surface configuration deserialized from a single config layer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PartialSurface {
    #[serde(deserialize_with = "de_kind")]
    pub kind: Option<SurfaceKind>,
    pub enabled: Option<bool>,
    pub order: Option<i32>,
    #[serde(deserialize_with = "de_layer")]
    pub layer: Option<Layer>,
    #[serde(deserialize_with = "de_anchor_vec")]
    pub anchor: Option<Vec<Anchor>>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub exclusive_zone: Option<i32>,
    #[serde(deserialize_with = "de_keyboard")]
    pub keyboard: Option<KeyboardMode>,
    #[serde(deserialize_with = "de_input")]
    pub input: Option<InputMode>,
    pub monitors: Option<Vec<String>>,
    pub singleton: Option<bool>,
    pub visible: Option<bool>,
}

/// Partial plugin configuration deserialized from a single config layer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(from = "RawPlugin")]
pub struct PartialPlugin {
    pub enabled: Option<bool>,
    /// Package directory, relative to the file that names it.
    pub package: Option<String>,
    pub restart_on_exit: Option<bool>,
    pub settings: PluginSettings,
}

/// `[plugins.<alias>]` as written, with the keys that `package` replaced in W2-15.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawPlugin {
    #[serde(deserialize_with = "de_plugin_bool")]
    enabled: Option<bool>,
    package: Option<String>,
    #[serde(deserialize_with = "de_plugin_bool")]
    restart_on_exit: Option<bool>,
    settings: PluginSettings,
    #[serde(rename = "command")]
    _command: Replaced,
    #[serde(rename = "events")]
    _events: Replaced,
    #[serde(rename = "commands")]
    _commands: Replaced,
    #[serde(rename = "subscribe")]
    _subscribe: Replaced,
}

impl From<RawPlugin> for PartialPlugin {
    fn from(raw: RawPlugin) -> Self {
        Self {
            enabled: raw.enabled,
            package: raw.package,
            restart_on_exit: raw.restart_on_exit,
            settings: raw.settings,
        }
    }
}

/// A key that no longer exists: reading it is always an error that says what to do.
#[derive(Default)]
struct Replaced;

impl<'de> Deserialize<'de> for Replaced {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom(
            "plugins no longer take `command`, `events`, `commands` or `subscribe`: set \
             `package` to a directory with a `plugin.toml` that declares them \
             (docs/config.md, Plugin packages)",
        ))
    }
}

/// Like a plain bool, but the error doesn't quote the value.
fn de_plugin_bool<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Bool(value) => Ok(Some(value)),
        _ => Err(serde::de::Error::custom("expected true or false")),
    }
}

/// `[plugins.<alias>.settings]`: private to the plugin, unlike the shell's `[settings]`.
///
/// Not `Serialize`, and `Debug` shows no contents, so it can't reach the bus or a log by
/// accident. Reading it takes an explicit [`expose`](Self::expose).
#[derive(Clone, Default, PartialEq)]
pub struct PluginSettings(serde_json::Map<String, serde_json::Value>);

impl PluginSettings {
    pub fn new(values: serde_json::Map<String, serde_json::Value>) -> Self {
        Self(values)
    }

    /// The values. Only for the plugin's own `plugin.<id>.config`.
    pub fn expose(&self) -> &serde_json::Map<String, serde_json::Value> {
        &self.0
    }

    pub(super) fn expose_mut(&mut self) -> &mut serde_json::Map<String, serde_json::Value> {
        &mut self.0
    }

    pub(super) fn into_exposed(self) -> serde_json::Map<String, serde_json::Value> {
        self.0
    }
}

impl std::fmt::Debug for PluginSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PluginSettings(private)")
    }
}

impl<'de> Deserialize<'de> for PluginSettings {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::Object(values) => Ok(Self(values)),
            _ => Err(serde::de::Error::custom("plugin settings must be a table")),
        }
    }
}

/// Resolved, validated shell configuration.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Config {
    pub app_id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub ui: String,
    pub lua: Option<String>,
    pub css: Vec<String>,
    pub fonts: Vec<String>,
    pub log_level: LogLevel,
    pub renderer: Renderer,
    pub surfaces: BTreeMap<String, Surface>,
    pub plugins: BTreeMap<String, Plugin>,
    pub settings: serde_json::Map<String, serde_json::Value>,
}

/// Resolved surface configuration.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Surface {
    /// For [`SurfaceKind::Lock`] only `enabled` means anything; the rest are defaults.
    pub kind: SurfaceKind,
    pub enabled: bool,
    pub order: i32,
    pub layer: Layer,
    pub anchor: Vec<Anchor>,
    pub width: u32,
    pub height: u32,
    pub exclusive_zone: i32,
    pub keyboard: KeyboardMode,
    pub input: InputMode,
    pub monitors: Vec<String>,
    pub singleton: bool,
    pub visible: bool,
}

/// Resolved plugin configuration.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plugin {
    pub enabled: bool,
    /// Package directory. May be empty when disabled.
    pub package: String,
    pub restart_on_exit: bool,
    /// As written; [`super::packages`] checks them against the package and adds its defaults.
    #[serde(skip)]
    pub settings: PluginSettings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_tables_reject_positional_arrays() {
        for json in [
            r#"{"surfaces":{"bar":[false]}}"#,
            r#"{"plugins":{"sysload":[false]}}"#,
        ] {
            let err = serde_json::from_str::<PartialConfig>(json).unwrap_err();
            assert!(
                err.to_string().contains("expected a table"),
                "{json}: {err}"
            );
        }
        let ok: PartialConfig =
            serde_json::from_str(r#"{"surfaces":{"bar":{"enabled":false}}}"#).unwrap();
        assert_eq!(ok.surfaces["bar"].enabled, Some(false));
    }

    #[test]
    fn presence_distinguishes_default_from_absent() {
        let absent: PartialConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.log_level, None);
        assert_eq!(absent.renderer, None);
        assert_eq!(absent.css, None);
        assert_eq!(absent.fonts, None);

        let present: PartialConfig = serde_json::from_str(
            r#"{
                "log_level": "info",
                "renderer": "cpu",
                "css": [],
                "fonts": []
            }"#,
        )
        .unwrap();
        assert_eq!(present.log_level, Some(LogLevel::Info));
        assert_eq!(present.renderer, Some(Renderer::Cpu));
        assert_eq!(present.css, Some(vec![]));
        assert_eq!(present.fonts, Some(vec![]));

        let surface_absent: PartialSurface = serde_json::from_str("{}").unwrap();
        assert_eq!(surface_absent.enabled, None);
        assert_eq!(surface_absent.order, None);
        assert_eq!(surface_absent.layer, None);
        assert_eq!(surface_absent.visible, None);

        let surface_present: PartialSurface = serde_json::from_str(
            r#"{
                "enabled": true,
                "order": 0,
                "layer": "top",
                "visible": true
            }"#,
        )
        .unwrap();
        assert_eq!(surface_present.enabled, Some(true));
        assert_eq!(surface_present.order, Some(0));
        assert_eq!(surface_present.layer, Some(Layer::Top));
        assert_eq!(surface_present.visible, Some(true));

        let plugin_absent: PartialPlugin = serde_json::from_str("{}").unwrap();
        assert_eq!(plugin_absent.enabled, None);
        assert_eq!(plugin_absent.restart_on_exit, None);

        let plugin_present: PartialPlugin =
            serde_json::from_str(r#"{"enabled": true, "restart_on_exit": true}"#).unwrap();
        assert_eq!(plugin_present.enabled, Some(true));
        assert_eq!(plugin_present.restart_on_exit, Some(true));
    }

    #[test]
    fn unknown_keys_rejected_except_settings() {
        let top_err = serde_json::from_str::<PartialConfig>(r#"{"bogus": 1}"#).unwrap_err();
        assert!(top_err.to_string().contains("bogus"));

        let surf_err =
            serde_json::from_str::<PartialSurface>(r#"{"unknown_field": true}"#).unwrap_err();
        assert!(surf_err.to_string().contains("unknown_field"));

        for key in ["command", "events", "commands", "subscribe"] {
            let json = format!(r#"{{"{key}": ["x"]}}"#);
            let err = serde_json::from_str::<PartialPlugin>(&json).unwrap_err();
            assert!(err.to_string().contains("set `package`"), "{key}: {err}");
        }

        let plug_err = serde_json::from_str::<PartialPlugin>(r#"{"extra": "nope"}"#).unwrap_err();
        assert!(plug_err.to_string().contains("extra"));

        let ok: PartialConfig = serde_json::from_str(
            r#"{"settings": {"bar_count": 20, "favourite_apps": ["firefox", "foot"], "nested": {"a": 1}}}"#,
        )
        .unwrap();
        assert_eq!(ok.settings.get("bar_count"), Some(&serde_json::json!(20)));
        assert!(ok.settings.contains_key("nested"));
    }

    #[test]
    fn unknown_enum_values_include_field_name_and_bad_value() {
        let err = serde_json::from_str::<PartialConfig>(r#"{"log_level": "trace"}"#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("log_level"), "msg: {msg}");
        assert!(msg.contains("trace"), "msg: {msg}");

        let err = serde_json::from_str::<PartialConfig>(r#"{"renderer": "vulkan"}"#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("renderer"), "msg: {msg}");
        assert!(msg.contains("vulkan"), "msg: {msg}");

        let err = serde_json::from_str::<PartialSurface>(r#"{"layer": "middle"}"#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("layer"), "msg: {msg}");
        assert!(msg.contains("middle"), "msg: {msg}");

        let err =
            serde_json::from_str::<PartialSurface>(r#"{"anchor": ["top", "center"]}"#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("anchor"), "msg: {msg}");
        assert!(msg.contains("center"), "msg: {msg}");

        let err = serde_json::from_str::<PartialSurface>(r#"{"keyboard": "always"}"#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("keyboard"), "msg: {msg}");
        assert!(msg.contains("always"), "msg: {msg}");

        let err = serde_json::from_str::<PartialSurface>(r#"{"input": "partial"}"#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("input"), "msg: {msg}");
        assert!(msg.contains("partial"), "msg: {msg}");
    }
}
