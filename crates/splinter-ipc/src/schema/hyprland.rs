//! Built-in `hyprland.*` channel payload types.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<HyprlandWorkspaceList>("hyprland.workspaces"),
    event::<HyprlandActiveWorkspace>("hyprland.active_workspace"),
    event::<HyprlandClientList>("hyprland.clients"),
    event::<HyprlandMonitorList>("hyprland.monitors"),
    event::<HyprlandActiveWindow>("hyprland.active_window"),
    event::<HyprlandKeyboardList>("hyprland.keyboards"),
    event::<HyprlandOptions>("hyprland.options"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<HyprlandDispatchArgs, OkReply>("hyprland.dispatch"),
];

/// State of a single Hyprland workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandWorkspace {
    /// Hyprland workspace identifier. Negative for a named or special workspace: Hyprland 0.57
    /// gives those no number, so Splinter makes one from the name. Use `name:<name>` to switch to it.
    pub id: i64,
    /// Workspace display name.
    pub name: String,
    /// Name of the monitor hosting the workspace.
    pub monitor: String,
    /// Number of windows currently on the workspace.
    pub windows: u32,
    /// Whether this is the active workspace of the focused monitor.
    pub active: bool,
}

/// Snapshot of all Hyprland workspaces published on `hyprland.workspaces`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandWorkspaceList {
    /// Known workspaces.
    pub workspaces: Vec<HyprlandWorkspace>,
}

/// Active workspace snapshot published on `hyprland.active_workspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandActiveWorkspace {
    /// Hyprland workspace identifier.
    pub id: i64,
    /// Workspace display name.
    pub name: String,
    /// Name of the monitor hosting the active workspace.
    pub monitor: String,
}

/// State of a single Hyprland client window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandClient {
    /// Hyprland window address (hexadecimal string).
    pub address: String,
    /// Window class identifier.
    pub class: String,
    /// Window title text.
    pub title: String,
    /// Identifier of the workspace containing the window.
    pub workspace_id: i64,
    /// Name of the workspace containing the window.
    pub workspace_name: String,
}

/// Snapshot of all Hyprland client windows published on `hyprland.clients`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandClientList {
    /// Open client windows.
    pub clients: Vec<HyprlandClient>,
}

/// State of a single Hyprland monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandMonitor {
    /// Hyprland monitor identifier.
    pub id: i64,
    /// Connector name of the monitor.
    pub name: String,
    /// Identifier of the workspace active on this monitor.
    pub active_workspace_id: i64,
    /// Name of the workspace active on this monitor.
    pub active_workspace_name: String,
    /// Whether this monitor currently has focus.
    pub focused: bool,
}

/// Snapshot of all Hyprland monitors published on `hyprland.monitors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandMonitorList {
    /// Connected monitors.
    pub monitors: Vec<HyprlandMonitor>,
}

/// Active window snapshot published on `hyprland.active_window`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandActiveWindow {
    /// Active window class identifier.
    pub class: String,
    /// Active window title text.
    pub title: String,
}

/// A keyboard as Hyprland reports it, including virtual ones (for example from a remote
/// desktop or a key-remapping daemon). Hyprland marks one as `main`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandKeyboard {
    /// Device name. This is what `switchxkblayout` takes, and it identifies the keyboard in
    /// Hyprland's `activelayout` event.
    pub name: String,
    /// Whether Hyprland treats this as the main keyboard.
    pub main: bool,
    /// Configured XKB layouts, comma separated (for example `"us,de"`).
    pub layout: String,
    /// Configured XKB variants, comma separated and matching `layout`. Empty when none.
    pub variant: String,
    /// Configured XKB options, comma separated. Empty when none.
    pub options: String,
    /// Index into `layout` of the layout in use.
    pub active_layout_index: u32,
    /// Display name of the layout in use, as XKB names it (for example `"English (US)"`).
    pub active_keymap: String,
    /// Caps lock state of this keyboard. Shells normally show the `main` keyboard's. Hyprland
    /// has no lock-key event of its own, so the service reads it again when it learns that a
    /// lock key was used, on a layout change and on config reload. A change made another way
    /// can be missed until the next refresh.
    pub caps_lock: bool,
    /// Num lock state of this keyboard, with the same refresh behaviour as `caps_lock`.
    pub num_lock: bool,
}

/// Snapshot of all keyboards published on `hyprland.keyboards`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandKeyboardList {
    /// Keyboards known to Hyprland. Empty when Hyprland is not running.
    pub keyboards: Vec<HyprlandKeyboard>,
}

/// Value of a Hyprland config option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum HyprlandOptionValue {
    /// Boolean option.
    Bool(bool),
    /// Integer option.
    Int(i64),
    /// Floating point option.
    Float(f64),
    /// Any other option, as text (see [`HyprlandOptions::options`]).
    Text(String),
}

/// Every option Hyprland reports, published on `hyprland.options`. Read on connect and after
/// each config reload; a runtime change made without a reload may not appear until the next
/// refresh.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandOptions {
    /// Option values keyed by Hyprland's name for the option (for example `"general:gaps_in"`).
    /// A value is a boolean, an integer or float number, or a string. Colours, gradients and
    /// custom values arrive as text. Vectors are space-separated text (`"0 0"`): Hyprland's
    /// JSON gives an array, which the service converts. `general:gaps_in` is a string too
    /// (`"5 5 5 5"`), because it holds one value per side.
    #[ts(type = "{ [key: string]: boolean | number | string }")]
    pub options: BTreeMap<String, HyprlandOptionValue>,
}

/// Arguments for `hyprland.dispatch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandDispatchArgs {
    /// Hyprland dispatch command expression.
    pub cmd: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn hyprland_workspaces_validates_and_rejects_missing_or_unknown_channel() {
        let valid = json!({
            "workspaces": [
                {
                    "id": 1,
                    "name": "1",
                    "monitor": "DP-1",
                    "windows": 2,
                    "active": true
                }
            ]
        });
        assert!(validate_event("hyprland.workspaces", &valid).is_ok());

        let err = validate_event("hyprland.workspaces", &json!({})).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidPayload);

        let err = validate_event("hyprland.unknown", &valid).unwrap_err();
        assert_eq!(err.code, ErrorCode::UnknownChannel);
    }

    #[test]
    fn hyprland_active_workspace_validates_and_rejects_old_name_and_bad_payload() {
        let valid = json!({
            "id": 3,
            "name": "3",
            "monitor": "DP-1"
        });
        assert!(validate_event("hyprland.active_workspace", &valid).is_ok());

        assert_eq!(
            validate_event("hyprland.activeworkspace", &valid)
                .unwrap_err()
                .code,
            ErrorCode::UnknownChannel
        );

        let bad_type = json!({
            "id": "3",
            "name": "3",
            "monitor": "DP-1"
        });
        assert_eq!(
            validate_event("hyprland.active_workspace", &bad_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn hyprland_clients_validates_and_rejects_camel_case_fields() {
        let valid = json!({
            "clients": [
                {
                    "address": "0xdeadbeef",
                    "class": "kitty",
                    "title": "tmux",
                    "workspace_id": 1,
                    "workspace_name": "1"
                }
            ]
        });
        assert!(validate_event("hyprland.clients", &valid).is_ok());

        let camel = json!({
            "clients": [
                {
                    "address": "0xdeadbeef",
                    "class": "kitty",
                    "title": "tmux",
                    "workspaceId": 1,
                    "workspaceName": "1"
                }
            ]
        });
        assert_eq!(
            validate_event("hyprland.clients", &camel).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn hyprland_monitors_validates_and_rejects_unknown_field() {
        let valid = json!({
            "monitors": [
                {
                    "id": 0,
                    "name": "DP-1",
                    "active_workspace_id": 1,
                    "active_workspace_name": "1",
                    "focused": true
                }
            ]
        });
        assert!(validate_event("hyprland.monitors", &valid).is_ok());

        let extra = json!({
            "monitors": [
                {
                    "id": 0,
                    "name": "DP-1",
                    "active_workspace_id": 1,
                    "active_workspace_name": "1",
                    "focused": true,
                    "extra": 1
                }
            ]
        });
        assert_eq!(
            validate_event("hyprland.monitors", &extra)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn hyprland_active_window_validates_and_rejects_old_name_and_missing_field() {
        let valid = json!({
            "class": "firefox",
            "title": "GitHub"
        });
        assert!(validate_event("hyprland.active_window", &valid).is_ok());

        assert_eq!(
            validate_event("hyprland.activewindow", &valid)
                .unwrap_err()
                .code,
            ErrorCode::UnknownChannel
        );

        let missing = json!({ "class": "firefox" });
        assert_eq!(
            validate_event("hyprland.active_window", &missing)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn hyprland_keyboards_validates_and_rejects_invalid() {
        let valid = json!({
            "keyboards": [{
                "name": "example-keyboard",
                "main": true,
                "layout": "us,de",
                "variant": "",
                "options": "",
                "active_layout_index": 1,
                "active_keymap": "German",
                "caps_lock": false,
                "num_lock": true
            }]
        });
        assert!(validate_event("hyprland.keyboards", &valid).is_ok());
        assert!(validate_event("hyprland.keyboards", &json!({ "keyboards": [] })).is_ok());

        let mut camel = valid.clone();
        camel["keyboards"][0]["capsLock"] = json!(true);
        let mut negative = valid.clone();
        negative["keyboards"][0]["active_layout_index"] = json!(-1);
        let mut missing = valid.clone();
        missing["keyboards"][0].as_object_mut().unwrap().remove("num_lock");
        for bad in [camel, negative, missing] {
            assert_eq!(
                validate_event("hyprland.keyboards", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn hyprland_options_validates_each_value_type_and_rejects_invalid() {
        let valid = json!({
            "options": {
                "animations:enabled": true,
                "general:border_size": 2,
                "decoration:active_opacity": 0.95,
                "general:layout": "dwindle",
                "general:col.active_border": "ee33ccff ee00ff99 45deg"
            }
        });
        assert!(validate_event("hyprland.options", &valid).is_ok());
        assert!(validate_event("hyprland.options", &json!({ "options": {} })).is_ok());

        for bad in [
            json!({ "options": [] }),
            json!({ "options": "general:gaps_in" }),
            json!({ "options": { "general:gaps_in": null } }),
            json!({ "options": { "general:gaps_in": [5, 5] } }),
            json!({ "options": { "general:gaps_in": { "css": "5" } } }),
            json!({ "options": {}, "extra": 1 }),
            json!({}),
        ] {
            assert_eq!(
                validate_event("hyprland.options", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn hyprland_focus_is_unknown_command() {
        let err = validate_command("hyprland.focus", &json!({ "target": "term" })).unwrap_err();
        assert_eq!(err.code, ErrorCode::UnknownCommand);

        let reply_err = validate_reply("hyprland.focus", &json!({ "focused": true })).unwrap_err();
        assert_eq!(reply_err.code, ErrorCode::UnknownCommand);
    }

    #[test]
    fn hyprland_dispatch_validates_args_and_reply() {
        assert!(
            validate_command(
                "hyprland.dispatch",
                &json!({ "cmd": "hl.dsp.focus({ workspace = \"2\" })" })
            )
            .is_ok()
        );
        assert!(validate_reply("hyprland.dispatch", &json!({ "ok": true })).is_ok());

        let missing = json!({ "dispatcher": "workspace" });
        assert_eq!(
            validate_command("hyprland.dispatch", &missing)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            validate_reply("hyprland.dispatch", &json!({ "ok": "yes" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
