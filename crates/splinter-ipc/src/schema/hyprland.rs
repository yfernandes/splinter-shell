//! Built-in `hyprland.*` channel payload types.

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
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<HyprlandDispatchArgs, OkReply>("hyprland.dispatch"),
];

/// State of a single Hyprland workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HyprlandWorkspace {
    /// Hyprland workspace identifier.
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
