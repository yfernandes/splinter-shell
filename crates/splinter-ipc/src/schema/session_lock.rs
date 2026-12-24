//! Built-in `session.state`, `session.lock` and `session.unlock` payload types.
//!
//! The rest of `session.*` (sleep, power actions) lives in `session.rs`; this is the lock screen
//! side. `session.state` is a **state** channel: a shell that starts or reloads while the
//! session is locked must learn that it is locked.
//!
//! `session.unlock` is not a bypass. The service accepts it only after an `auth.result` with
//! `ok: true` for the conversation that belongs to the lock, so the arguments carry no proof of
//! their own and the UI cannot unlock on its own.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[event::<SessionLockState>("session.state")];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<SessionLockArgs, SessionLockReply>("session.lock"),
    command::<SessionLockArgs, SessionLockReply>("session.unlock"),
];

/// Lock state published on `session.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SessionLockState {
    /// Whether the compositor currently holds the session locked.
    pub locked: bool,
}

/// Arguments for `session.lock` and `session.unlock`: none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SessionLockArgs {}

/// Reply for `session.lock` and `session.unlock`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SessionLockReply {
    /// Whether the request was accepted. For `session.unlock`, `false` also means that no
    /// successful authentication is on record.
    pub ok: bool,
    /// Why the request was refused or failed.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    #[test]
    fn state_validates() {
        assert!(!is_ephemeral("session.state"));
        assert!(validate_event("session.state", &json!({ "locked": true })).is_ok());
        for bad in [json!({}), json!({ "locked": 1 }), json!({ "locked": true, "x": 1 })] {
            assert_eq!(
                validate_event("session.state", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn lock_and_unlock_take_no_arguments() {
        for channel in ["session.lock", "session.unlock"] {
            assert!(validate_command(channel, &json!({})).is_ok());
            // No way to pass a bypass flag or token.
            for bad in [json!({ "force": true }), json!({ "token": "x" })] {
                assert_eq!(
                    validate_command(channel, &bad).unwrap_err().code,
                    ErrorCode::InvalidPayload
                );
            }
            assert!(validate_reply(channel, &json!({ "ok": false, "error": "not authenticated" })).is_ok());
            assert!(validate_reply(channel, &json!({ "ok": "no" })).is_err());
        }
    }
}
