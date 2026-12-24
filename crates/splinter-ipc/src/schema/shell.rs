//! Built-in `shell.*` and `config.*` channel payload types.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<MonitorList>("shell.monitors"),
    event::<PopupState>("shell.popup"),
    event::<ConfigSettings>("config.settings"),
    event::<ConfigError>("config.error"),
    event::<Value>("ui.*"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<SetExclusiveZoneArgs, OkReply>("shell.surface.set_exclusive_zone"),
    command::<SetInputRegionArgs, OkReply>("shell.surface.set_input_region"),
    command::<ClaimEdgeArgs, OkReply>("shell.surface.claim_edge"),
    command::<SetKeyboardModeArgs, OkReply>("shell.surface.set_keyboard_mode"),
    command::<SetVisibleArgs, OkReply>("shell.surface.set_visible"),
    command::<PopupArgs, OkReply>("shell.popup.open"),
    command::<PopupCloseArgs, OkReply>("shell.popup.close"),
    command::<PopupResizeArgs, OkReply>("shell.popup.resize"),
    command::<PopupArgs, PopupToggleReply>("shell.popup.toggle"),
    command::<UiSetArgs, OkReply>("ui.set"),
    command::<UiToggleArgs, UiToggleReply>("ui.toggle"),
    command::<ReloadArgs, ReloadReply>("shell.reload"),
];

/// Geometry and scale of a connected Wayland output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MonitorInfo {
    /// Compositor output identifier.
    pub id: u32,
    /// Connector name (for example `"DP-1"` or `"eDP-1"`).
    pub connector: String,
    /// Logical X position in compositor coordinates.
    pub x: i32,
    /// Logical Y position in compositor coordinates.
    pub y: i32,
    /// Logical width in pixels.
    pub width: u32,
    /// Logical height in pixels.
    pub height: u32,
    /// Output scale factor.
    pub scale: f64,
}

/// Snapshot of connected outputs published on `shell.monitors`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MonitorList {
    /// Currently connected outputs.
    pub monitors: Vec<MonitorInfo>,
}

/// Standard `{ "ok": bool }` command reply for shell surface operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct OkReply {
    /// Whether the surface operation succeeded.
    pub ok: bool,
}

/// Arguments for `shell.surface.set_exclusive_zone`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SetExclusiveZoneArgs {
    /// Target surface name from `shell.toml`.
    pub name: String,
    /// Exclusive zone size in logical pixels (`0` for none, `-1` to ignore other zones).
    pub zone: i32,
    /// Optional output connector filter (for example `"DP-1"`).
    #[serde(default)]
    pub monitor: Option<String>,
}

/// Axis-aligned rectangle in surface-local logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    /// Left offset in logical pixels.
    pub x: i32,
    /// Top offset in logical pixels.
    pub y: i32,
    /// Width in logical pixels.
    pub w: i32,
    /// Height in logical pixels.
    pub h: i32,
}

/// Arguments for `shell.surface.set_input_region`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SetInputRegionArgs {
    /// Target surface name from `shell.toml`.
    pub name: String,
    /// Interactive rectangles; an empty list makes the surface full passthrough.
    pub rects: Vec<Rect>,
    /// Optional output connector filter (for example `"DP-1"`).
    #[serde(default)]
    pub monitor: Option<String>,
}

/// Screen edge targeted by `shell.surface.claim_edge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// Left screen edge.
    Left,
    /// Right screen edge.
    Right,
    /// Top screen edge.
    Top,
    /// Bottom screen edge.
    Bottom,
}

/// Arguments for `shell.surface.claim_edge`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct ClaimEdgeArgs {
    /// Screen edge to reserve or release.
    pub edge: Edge,
    /// Strut thickness in logical pixels (`0` releases the edge).
    pub pixels: u32,
    /// Optional output connector filter (for example `"DP-1"`).
    #[serde(default)]
    pub monitor: Option<String>,
}

/// Layer-shell keyboard interactivity mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardMode {
    /// Surface never receives keyboard focus.
    None,
    /// Surface grabs exclusive keyboard focus on its layer.
    Exclusive,
    /// Surface receives keyboard focus when clicked or focused on demand.
    OnDemand,
}

/// Arguments for `shell.surface.set_keyboard_mode`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SetKeyboardModeArgs {
    /// Target surface name from `shell.toml`.
    pub name: String,
    /// Desired keyboard interactivity mode.
    pub mode: KeyboardMode,
    /// Optional output connector filter (for example `"DP-1"`).
    #[serde(default)]
    pub monitor: Option<String>,
}

/// Arguments for `shell.surface.set_visible`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SetVisibleArgs {
    /// Target surface name from `shell.toml`.
    pub name: String,
    /// Whether the surface should be mapped and visible.
    pub visible: bool,
    /// Optional output connector filter (for example `"DP-1"`).
    #[serde(default)]
    pub monitor: Option<String>,
}

/// Arguments for `shell.popup.open` and `shell.popup.toggle`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PopupArgs {
    /// The popup's surface name from `shell.toml`. Its table needs `visible = false`.
    pub name: String,
    /// Name of the surface it opens from, which has to be on screen.
    pub parent: String,
    /// Output connector of that parent (for example `"DP-1"`). When missing, the parent the popup
    /// is open on, or else the parent's first instance on screen.
    #[serde(default)]
    pub monitor: Option<String>,
    /// What it opens next to, in the parent's coordinates. Cut to the parent, and at least one
    /// pixel.
    pub anchor: Rect,
    /// Side of the anchor it opens on, the other one if only that has room. `bottom` when missing.
    #[serde(default)]
    pub edge: Option<Edge>,
    /// Space between the anchor and the popup in logical pixels. 0 when missing.
    #[serde(default)]
    pub gap: Option<i32>,
    /// Width in logical pixels. The one in `shell.toml` when missing.
    #[serde(default)]
    pub width: Option<u32>,
    /// Height in logical pixels. The one in `shell.toml` when missing.
    #[serde(default)]
    pub height: Option<u32>,
    /// Whether a press outside the shell's own surfaces closes it. `true` when missing.
    #[serde(default)]
    pub dismiss: Option<bool>,
    /// Anything the shell wants to tell the popup's page, such as what to show. Passed on in
    /// `shell.popup`.
    #[serde(default)]
    pub data: Option<Value>,
}

/// Arguments for `shell.popup.close`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PopupCloseArgs {
    /// Only close the popup with this surface name. Any popup when missing.
    #[serde(default)]
    pub name: Option<String>,
}

/// Arguments for `shell.popup.resize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PopupResizeArgs {
    /// The popup's surface name. Nothing happens, and the reply says so, unless it is open.
    pub name: String,
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
}

/// Reply for `shell.popup.toggle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PopupToggleReply {
    /// Whether the popup is open now.
    pub open: bool,
}

/// The popup on screen, published on `shell.popup` whenever it opens, changes or closes,
/// whoever caused it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PopupState {
    /// `null` when no popup is open.
    pub open: Option<OpenPopup>,
}

/// An open popup: the arguments it was opened with, filled in. They can be sent back with
/// `shell.popup.open`, with another size for example.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct OpenPopup {
    /// The popup's surface name.
    pub name: String,
    /// Name of the surface it belongs to.
    pub parent: String,
    /// Output connector of that parent.
    pub monitor: Option<String>,
    /// What it sits next to, as asked for.
    pub anchor: Rect,
    /// Side of the anchor asked for. Without room there it is on the other one.
    pub edge: Edge,
    /// Space between the anchor and the popup in logical pixels.
    pub gap: i32,
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
    /// Whether a press outside closes it.
    pub dismiss: bool,
    /// The shell's own data. `null` when none was given.
    pub data: Value,
}

/// Free-form `[settings]` table published on `config.settings`.
///
/// Keys inside this map belong to the shell and user configuration and pass
/// through unchanged without casing restrictions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(transparent)]
pub struct ConfigSettings(
    #[ts(type = "{ [key: string]: unknown }")] pub BTreeMap<String, Value>,
);

/// Reload parse or validation error published on `config.error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct ConfigError {
    /// Human-readable description of why configuration reload failed.
    pub message: String,
    /// Optional path of the file that failed to load or validate.
    #[serde(default)]
    pub path: Option<String>,
}

/// Arguments for `ui.set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UiSetArgs {
    /// State key under `ui.<key>`.
    pub key: String,
    /// JSON value to store and publish (`null` is accepted).
    pub value: Value,
}

/// Arguments for `ui.toggle`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UiToggleArgs {
    /// Boolean state key under `ui.<key>`.
    pub key: String,
}

/// Reply for `ui.toggle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UiToggleReply {
    /// New boolean value after toggling.
    pub value: bool,
}

/// Arguments for `shell.reload`: none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ReloadArgs {}

/// What `shell.reload` applied. A config that fails to load or validate is an error reply
/// instead, also published on `config.error`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ReloadReply {
    /// Whether `[settings]` changed and `config.settings` was published.
    pub settings: bool,
    /// Surfaces added, removed or recreated because their table changed.
    pub surfaces: Vec<String>,
    /// Plugins that start, stop, are replaced or get new settings. The reply doesn't wait for it.
    pub plugins: Vec<String>,
    /// Changed keys that only take effect when the shell restarts (for example `ui`).
    pub restart: Vec<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ConfigSettings;
    use crate::envelope::ErrorCode;
    use crate::schema::{commands, events, validate_command, validate_event, validate_reply};

    #[test]
    fn structs_must_be_objects_at_any_depth() {
        let args = json!(["bar", true]);
        let err = validate_command("shell.surface.set_visible", &args).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidPayload);

        let reply = json!([true]);
        assert!(validate_reply("shell.surface.set_visible", &reply).is_err());

        let nested = json!({ "name": "bar", "rects": [[0, 0, 10, 10]] });
        assert!(validate_command("shell.surface.set_input_region", &nested).is_err());

        let settings = json!({ "sizes": [1, [2, 3]], "table": { "a": [] } });
        assert!(validate_event("config.settings", &settings).is_ok());
    }

    #[test]
    fn exact_shell_and_config_channel_set_is_registered() {
        let mut event_names: Vec<&str> = events()
            .map(|s| s.channel)
            .filter(|c| c.starts_with("shell.") || c.starts_with("config."))
            .collect();
        event_names.sort_unstable();
        assert_eq!(
            event_names,
            vec![
                "config.error",
                "config.settings",
                "shell.monitors",
                "shell.popup"
            ]
        );

        let mut cmd_names: Vec<&str> = commands()
            .map(|s| s.channel)
            .filter(|c| c.starts_with("shell."))
            .collect();
        cmd_names.sort_unstable();
        assert_eq!(
            cmd_names,
            vec![
                "shell.popup.close",
                "shell.popup.open",
                "shell.popup.resize",
                "shell.popup.toggle",
                "shell.reload",
                "shell.surface.claim_edge",
                "shell.surface.set_exclusive_zone",
                "shell.surface.set_input_region",
                "shell.surface.set_keyboard_mode",
                "shell.surface.set_visible",
            ]
        );
    }

    #[test]
    fn shell_monitors_event_validates_and_rejects_bad_shapes() {
        let valid = json!({
            "monitors": [
                {
                    "id": 1,
                    "connector": "DP-1",
                    "x": 0,
                    "y": 0,
                    "width": 2560,
                    "height": 1440,
                    "scale": 1.25
                },
                {
                    "id": 2,
                    "connector": "HDMI-A-1",
                    "x": -1920,
                    "y": 0,
                    "width": 1920,
                    "height": 1080,
                    "scale": 1.0
                }
            ]
        });
        assert!(validate_event("shell.monitors", &valid).is_ok());

        let missing_field = json!({ "monitors": [{ "id": 1, "connector": "DP-1" }] });
        let err = validate_event("shell.monitors", &missing_field).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidPayload);
        assert!(err.message.contains("shell.monitors"));

        let extra_field = json!({
            "monitors": [],
            "extra": true
        });
        assert_eq!(
            validate_event("shell.monitors", &extra_field)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn surface_commands_accept_omitted_null_or_present_optional_monitor() {
        // set_exclusive_zone (including negative -1 and monitor omitted/null/present)
        for payload in [
            json!({ "name": "bar", "zone": 48 }),
            json!({ "name": "bar", "zone": -1, "monitor": null }),
            json!({ "name": "bar", "zone": 0, "monitor": "DP-1" }),
        ] {
            assert!(validate_command("shell.surface.set_exclusive_zone", &payload).is_ok());
        }
        assert!(validate_reply("shell.surface.set_exclusive_zone", &json!({ "ok": true })).is_ok());
        assert_eq!(
            validate_reply(
                "shell.surface.set_exclusive_zone",
                &json!({ "ok": "yes" })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        // set_input_region
        for payload in [
            json!({
                "name": "drawers",
                "rects": [{ "x": 0, "y": 10, "w": 320, "h": 600 }]
            }),
            json!({
                "name": "drawers",
                "rects": [],
                "monitor": null
            }),
            json!({
                "name": "drawers",
                "rects": [{ "x": 12, "y": 24, "w": 100, "h": 40 }],
                "monitor": "eDP-1"
            }),
        ] {
            assert!(validate_command("shell.surface.set_input_region", &payload).is_ok());
        }
        assert_eq!(
            validate_command(
                "shell.surface.set_input_region",
                &json!({ "name": "drawers", "rects": [{ "x": 0, "y": 0, "width": 10, "height": 10 }] })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        // claim_edge
        for edge in ["left", "right", "top", "bottom"] {
            assert!(
                validate_command(
                    "shell.surface.claim_edge",
                    &json!({ "edge": edge, "pixels": 48 })
                )
                .is_ok()
            );
        }
        assert!(
            validate_command(
                "shell.surface.claim_edge",
                &json!({ "edge": "left", "pixels": 0, "monitor": null })
            )
            .is_ok()
        );
        assert_eq!(
            validate_command(
                "shell.surface.claim_edge",
                &json!({ "edge": "center", "pixels": 48 })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        // set_keyboard_mode
        for mode in ["none", "exclusive", "on_demand"] {
            assert!(
                validate_command(
                    "shell.surface.set_keyboard_mode",
                    &json!({ "name": "launcher", "mode": mode })
                )
                .is_ok()
            );
        }
        assert!(
            validate_command(
                "shell.surface.set_keyboard_mode",
                &json!({ "name": "launcher", "mode": "on_demand", "monitor": null })
            )
            .is_ok()
        );
        assert_eq!(
            validate_command(
                "shell.surface.set_keyboard_mode",
                &json!({ "name": "launcher", "mode": "onDemand" })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        // set_visible
        for payload in [
            json!({ "name": "launcher", "visible": true }),
            json!({ "name": "launcher", "visible": false, "monitor": null }),
            json!({ "name": "launcher", "visible": true, "monitor": "DP-1" }),
        ] {
            assert!(validate_command("shell.surface.set_visible", &payload).is_ok());
        }
        assert_eq!(
            validate_command(
                "shell.surface.set_visible",
                &json!({ "name": "launcher", "visible": 1 })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn popup_state_can_be_sent_back_as_arguments() {
        let anchor = json!({ "x": 0, "y": 10, "w": 28, "h": 28 });
        let short = json!({ "name": "menu", "parent": "bar", "anchor": anchor });
        let open = json!({
            "name": "menu", "parent": "bar", "monitor": null, "anchor": anchor,
            "edge": "right", "gap": 8, "width": 200, "height": 90, "dismiss": true,
            "data": { "anyKey": [1] }
        });
        for channel in ["shell.popup.open", "shell.popup.toggle"] {
            assert!(validate_command(channel, &short).is_ok());
            assert!(validate_command(channel, &open).is_ok());
            let no_anchor = json!({ "name": "menu", "parent": "bar" });
            assert!(validate_command(channel, &no_anchor).is_err());
        }
        assert!(validate_event("shell.popup", &json!({ "open": open })).is_ok());
        assert!(validate_event("shell.popup", &json!({ "open": null })).is_ok());
        assert!(validate_command("shell.popup.close", &json!({})).is_ok());
        assert!(validate_command("shell.popup.close", &json!({ "name": "menu" })).is_ok());
        let resize = json!({ "name": "menu", "width": 200, "height": 90 });
        assert!(validate_command("shell.popup.resize", &resize).is_ok());
        assert!(validate_reply("shell.popup.resize", &json!({ "ok": false })).is_ok());
        for bad in [
            json!({ "name": "menu", "width": 200 }),
            json!({ "width": 200, "height": 90 }),
            json!({ "name": "menu", "width": 200, "height": 90, "data": 1 }),
        ] {
            assert!(validate_command("shell.popup.resize", &bad).is_err());
        }
        assert!(validate_reply("shell.popup.toggle", &json!({ "open": false })).is_ok());
    }

    #[test]
    fn config_settings_passes_user_keys_unchanged_and_rejects_non_objects() {
        let raw = json!({
            "bar_count": 20,
            "favouriteApps": ["firefox", "foot"],
            "nestedTheme": {
                "accentColor": "#cba6f7",
                "DARK_MODE": true
            }
        });
        assert!(validate_event("config.settings", &raw).is_ok());

        let parsed: ConfigSettings = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(parsed.0["favouriteApps"], json!(["firefox", "foot"]));
        assert_eq!(parsed.0["nestedTheme"]["accentColor"], json!("#cba6f7"));
        assert_eq!(serde_json::to_value(&parsed).unwrap(), raw);

        for non_object in [json!(null), json!([1, 2]), json!("bad"), json!(42)] {
            let err = validate_event("config.settings", &non_object).unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidPayload);
        }
    }

    #[test]
    fn config_error_accepts_missing_null_or_string_path() {
        for payload in [
            json!({ "message": "TOML parse error at line 4" }),
            json!({ "message": "TOML parse error at line 4", "path": null }),
            json!({
                "message": "unknown layer 'floating'",
                "path": "/home/user/.config/caelestia/config.toml"
            }),
        ] {
            assert!(validate_event("config.error", &payload).is_ok());
        }

        let err = validate_event("config.error", &json!({ "path": "config.toml" })).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidPayload);
        assert!(err.message.contains("message"));
    }

    #[test]
    fn ui_state_commands_and_events_validate_payloads_and_channels() {
        for payload in [
            json!({ "key": "launcher_open", "value": true }),
            json!({ "key": "launcher_open", "value": null }),
            json!({ "key": "tab", "value": { "index": 2, "items": ["a", "b"] } }),
        ] {
            assert!(validate_command("ui.set", &payload).is_ok());
        }

        for bad in [
            json!({ "key": "launcher_open" }),
            json!({ "value": true }),
            json!({ "key": "launcher_open", "value": true, "extra": 1 }),
            json!(["launcher_open", true]),
        ] {
            assert_eq!(
                validate_command("ui.set", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }

        assert!(validate_reply("ui.set", &json!({ "ok": true })).is_ok());
        assert_eq!(
            validate_reply("ui.set", &json!({ "ok": "yes" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        assert!(validate_command("ui.toggle", &json!({ "key": "launcher_open" })).is_ok());
        for bad in [
            json!({}),
            json!({ "key": 123 }),
            json!({ "key": "launcher_open", "extra": true }),
            json!(["launcher_open"]),
        ] {
            assert_eq!(
                validate_command("ui.toggle", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }

        assert!(validate_reply("ui.toggle", &json!({ "value": true })).is_ok());
        assert_eq!(
            validate_reply("ui.toggle", &json!({ "value": "true" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        for value in [
            json!(null),
            json!(true),
            json!(42),
            json!("bar"),
            json!([1, 2]),
            json!({ "open": false }),
        ] {
            assert!(validate_event("ui.launcher_open", &value).is_ok());
        }

        assert_eq!(
            validate_event("ui.myKey", &json!(true)).unwrap_err().code,
            ErrorCode::UnknownChannel
        );
        assert_eq!(
            validate_event("ui.set", &json!(true)).unwrap_err().code,
            ErrorCode::UnknownChannel
        );
        assert_eq!(
            validate_event("ui.toggle", &json!(true)).unwrap_err().code,
            ErrorCode::UnknownChannel
        );
    }
}
