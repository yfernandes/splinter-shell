//! Built-in `idle.*` and `idle_inhibitor.*` channel payload types.
//!
//! Both events are **state** channels. `idle.state` holds the latest idle edge so a shell that
//! subscribes late knows whether the user is idle now. `idle_inhibitor.state` holds whether
//! inhibition is on, which a toggle button in a reloaded page needs at once.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<IdleState>("idle.state"),
    event::<IdleInhibitorState>("idle_inhibitor.state"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<IdleInhibitorArgs, IdleInhibitorReply>("idle_inhibitor.enable"),
    command::<IdleInhibitorArgs, IdleInhibitorReply>("idle_inhibitor.disable"),
    command::<IdleInhibitorArgs, IdleInhibitorReply>("idle_inhibitor.toggle"),
];

/// Idle state published on `idle.state`.
///
/// The service watches several timeouts at once. Each report names the timeout that fired or
/// resumed, so the latest report only describes that one timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct IdleState {
    /// `true` once the user has been idle for `timeout_ms`, `false` when they came back.
    pub idle: bool,
    /// The idle timeout in milliseconds that this report is about.
    pub timeout_ms: u32,
}

/// Inhibitor state published on `idle_inhibitor.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct IdleInhibitorState {
    /// Whether the compositor is being told not to go idle (no dim, lock or screen off).
    pub enabled: bool,
    /// When inhibition was turned on, in milliseconds since the Unix epoch. Absent while off.
    #[serde(default)]
    pub enabled_since: Option<i64>,
}

/// Arguments for `idle_inhibitor.enable`, `.disable` and `.toggle`: none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct IdleInhibitorArgs {}

/// Reply for `idle_inhibitor.enable`, `.disable` and `.toggle`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct IdleInhibitorReply {
    /// Whether the request was carried out. The new state arrives on `idle_inhibitor.state`.
    pub ok: bool,
    /// Why it failed, for example that the compositor has no idle-inhibit support.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    #[test]
    fn idle_state_validates() {
        assert!(!is_ephemeral("idle.state"));
        assert!(validate_event("idle.state", &json!({ "idle": true, "timeout_ms": 60000 })).is_ok());
        for bad in [
            json!({ "idle": true }),
            json!({ "idle": true, "timeout_ms": -1 }),
            json!({ "idle": true, "timeoutMs": 1 }),
            json!({ "idle": "yes", "timeout_ms": 1 }),
        ] {
            assert_eq!(
                validate_event("idle.state", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn inhibitor_state_validates() {
        assert!(!is_ephemeral("idle_inhibitor.state"));
        for good in [
            json!({ "enabled": false }),
            json!({ "enabled": false, "enabled_since": null }),
            json!({ "enabled": true, "enabled_since": 1_766_000_000_000_i64 }),
        ] {
            assert!(validate_event("idle_inhibitor.state", &good).is_ok());
        }
        for bad in [
            json!({}),
            json!({ "enabled": true, "enabled_since": "now" }),
            json!({ "enabled": true, "isEnabled": true }),
        ] {
            assert_eq!(
                validate_event("idle_inhibitor.state", &bad)
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn inhibitor_commands_take_no_arguments() {
        for channel in [
            "idle_inhibitor.enable",
            "idle_inhibitor.disable",
            "idle_inhibitor.toggle",
        ] {
            assert!(validate_command(channel, &json!({})).is_ok());
            assert_eq!(
                validate_command(channel, &json!({ "enabled": true }))
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
            assert!(validate_reply(channel, &json!({ "ok": true })).is_ok());
            assert!(validate_reply(channel, &json!({ "ok": false, "error": "no" })).is_ok());
            assert!(validate_reply(channel, &json!({ "ok": "yes" })).is_err());
            assert!(validate_reply(channel, &json!(null)).is_err());
        }
    }
}
