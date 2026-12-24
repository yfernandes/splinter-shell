//! Built-in `toplevels.*` channel payload types.
//!
//! `toplevels.list` is a **state** channel: whole list, replaced on every change, so a shell that
//! subscribes late (or reloads its page) gets the windows open now.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[event::<ToplevelList>("toplevels.list")];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<ToplevelIdArgs, ToplevelsReply>("toplevels.activate"),
    command::<ToplevelIdArgs, ToplevelsReply>("toplevels.close"),
    command::<ToplevelSetMaximizedArgs, ToplevelsReply>("toplevels.set_maximized"),
];

/// Every window the compositor reports, published on `toplevels.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ToplevelList {
    /// Open windows, in the order the compositor announced them.
    pub toplevels: Vec<Toplevel>,
}

/// One window known through the foreign-toplevel protocol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct Toplevel {
    /// Handle identifier. Only valid while the window is open and for this compositor session.
    pub id: u32,
    /// Window title, empty if the client set none.
    pub title: String,
    /// Application identifier (Wayland `app_id`), empty if the client set none.
    pub app_id: String,
    /// Whether the window is minimized.
    pub minimized: bool,
    /// Whether the window is maximized.
    pub maximized: bool,
    /// Whether the window has keyboard focus.
    pub activated: bool,
    /// Whether the window is fullscreen.
    pub fullscreen: bool,
    /// `id` of the parent window (for dialogs), or `0` when the window has no parent.
    pub parent_id: u32,
}

/// Arguments for `toplevels.activate` and `toplevels.close`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ToplevelIdArgs {
    /// `id` of the window from `toplevels.list`.
    pub id: u32,
}

/// Arguments for `toplevels.set_maximized`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ToplevelSetMaximizedArgs {
    /// `id` of the window from `toplevels.list`.
    pub id: u32,
    /// `true` to maximize, `false` to restore.
    pub maximized: bool,
}

/// Reply for the `toplevels.*` commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct ToplevelsReply {
    /// Whether the request was sent to the compositor. The window may still ignore it.
    pub ok: bool,
    /// Why it failed, for example that no window has that `id`.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    fn window() -> serde_json::Value {
        json!({
            "id": 7, "title": "Terminal", "app_id": "foot", "minimized": false,
            "maximized": false, "activated": true, "fullscreen": false, "parent_id": 0
        })
    }

    #[test]
    fn list_is_a_state_and_validates() {
        assert!(!is_ephemeral("toplevels.list"));
        assert!(validate_event("toplevels.list", &json!({ "toplevels": [window()] })).is_ok());
        assert!(validate_event("toplevels.list", &json!({ "toplevels": [] })).is_ok());

        let mut missing = window();
        missing.as_object_mut().unwrap().remove("parent_id");
        for bad in [
            json!({ "toplevels": [missing] }),
            json!({ "toplevels": [{ "id": -1 }] }),
            json!([window()]),
            json!({ "toplevels": [], "extra": 1 }),
        ] {
            assert_eq!(
                validate_event("toplevels.list", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn commands_take_an_id_and_reply_ok_or_error() {
        for channel in ["toplevels.activate", "toplevels.close"] {
            assert!(validate_command(channel, &json!({ "id": 3 })).is_ok());
            assert_eq!(
                validate_command(channel, &json!({ "id": "3" }))
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
        }
        assert!(
            validate_command(
                "toplevels.set_maximized",
                &json!({ "id": 3, "maximized": true })
            )
            .is_ok()
        );
        assert!(validate_command("toplevels.set_maximized", &json!({ "id": 3 })).is_err());
        for channel in ["toplevels.activate", "toplevels.close", "toplevels.set_maximized"] {
            assert!(validate_reply(channel, &json!({ "ok": true })).is_ok());
            assert!(
                validate_reply(channel, &json!({ "ok": false, "error": "no such window" })).is_ok()
            );
            assert!(validate_reply(channel, &json!({ "ok": 1 })).is_err());
        }
    }
}
