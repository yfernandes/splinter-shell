//! Built-in `session.*` channel payload types.
//!
//! `session.sleep` is a **state** channel, not an ephemeral event. A shell can miss the moment it
//! reports: its JavaScript may be frozen while the machine sleeps, and a shell that subscribes
//! late has seen nothing. A cached state is right for both: a late subscriber gets what is true
//! now, and a thawed shell gets the latest value. Because only the latest value is kept, `sleeps`
//! counts the sleeps so a shell that missed the edge can still tell that the machine slept.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[event::<SessionSleep>("session.sleep")];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<SessionActionArgs, SessionActionReply>("session.poweroff"),
    command::<SessionActionArgs, SessionActionReply>("session.reboot"),
    command::<SessionActionArgs, SessionActionReply>("session.suspend"),
    command::<SessionActionArgs, SessionActionReply>("session.hibernate"),
    command::<SessionActionArgs, SessionActionReply>("session.logout"),
];

/// Sleep state published on `session.sleep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SessionSleep {
    /// `true` from the moment the system is about to sleep until it has resumed.
    ///
    /// The shell has a short, bounded time after this turns `true` to react (lock the screen, stop
    /// a stream) before the system goes down.
    pub sleeping: bool,
    /// How many times the system has started to sleep since the service started.
    ///
    /// Compare it with the last value seen to learn that a sleep happened while the shell was not
    /// looking. It starts over at 0 if the service restarts.
    pub sleeps: u32,
}

/// Arguments for `session.poweroff`, `.reboot`, `.suspend`, `.hibernate` and `.logout`: none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SessionActionArgs {}

/// Reply for `session.poweroff`, `.reboot`, `.suspend`, `.hibernate` and `.logout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SessionActionReply {
    /// Whether logind accepted the request. The action itself may still take a moment.
    pub ok: bool,
    /// logind's error (name and message) when `ok` is `false`: denied, not supported, no session.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    const ACTIONS: [&str; 5] = [
        "session.poweroff",
        "session.reboot",
        "session.suspend",
        "session.hibernate",
        "session.logout",
    ];

    #[test]
    fn sleep_is_a_state_and_validates() {
        assert!(!is_ephemeral("session.sleep"));
        assert!(validate_event("session.sleep", &json!({ "sleeping": true, "sleeps": 2 })).is_ok());
        for bad in [
            json!({ "sleeping": true }),
            json!({ "sleeping": "yes", "sleeps": 0 }),
            json!({ "sleeping": false, "sleeps": -1 }),
            json!({ "sleeping": false, "sleeps": 0, "extra": 1 }),
        ] {
            assert_eq!(
                validate_event("session.sleep", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn actions_take_no_arguments_and_reply_ok_or_error() {
        for channel in ACTIONS {
            assert!(validate_command(channel, &json!({})).is_ok());
            assert_eq!(
                validate_command(channel, &json!({ "now": true }))
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
            for reply in [
                json!({ "ok": true }),
                json!({ "ok": true, "error": null }),
                json!({ "ok": false, "error": "org.freedesktop.DBus.Error.AccessDenied: no" }),
            ] {
                assert!(validate_reply(channel, &reply).is_ok());
            }
            assert_eq!(
                validate_reply(channel, &json!({ "ok": 1 })).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }
}
