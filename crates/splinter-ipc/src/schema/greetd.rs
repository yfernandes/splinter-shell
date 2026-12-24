//! Built-in `greetd.*` channel payload types (login greeter).
//!
//! `greetd.state` is a **state** channel: it is the whole position of the login conversation
//! (phase, the user, the last message), so a greeter that reloads mid-login picks up where it
//! was. It never holds the secret that was typed. A prompt's text lives in `message` and is
//! replaced by the next state.
//!
//! `greetd.respond` carries the user's secret, so it is handled like `auth.respond`.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event, secret_command};

pub(super) const EVENTS: &[EventSpec] = &[event::<GreetdState>("greetd.state")];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<GreetdAuthenticateArgs, GreetdReply>("greetd.authenticate"),
    secret_command::<GreetdRespondArgs, GreetdReply>("greetd.respond"),
    command::<GreetdStartArgs, GreetdReply>("greetd.start"),
    command::<GreetdCancelArgs, GreetdReply>("greetd.cancel"),
];

/// Where the login conversation with greetd stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GreetdPhase {
    /// No session is being created.
    Idle,
    /// A session was requested and greetd has not answered yet.
    Creating,
    /// greetd is waiting for an answer to the message in `message`.
    Prompting,
    /// An answer was sent and greetd has not replied yet.
    Responding,
    /// Authentication succeeded. `greetd.start` can launch the session.
    Ready,
    /// The session was started.
    Done,
}

/// Login state published on `greetd.state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct GreetdState {
    /// Current phase.
    pub phase: GreetdPhase,
    /// User being logged in, once known.
    #[serde(default)]
    pub username: Option<String>,
    /// Latest text from greetd, for example a prompt or an error description.
    #[serde(default)]
    pub message: Option<String>,
    /// Kind of `message` as greetd names it (`visible`, `secret`, `info` or `error`).
    #[serde(default)]
    pub message_type: Option<String>,
    /// greetd's error kind when the last step failed (`auth_error` or `error`).
    #[serde(default)]
    pub error_type: Option<String>,
}

/// Arguments for `greetd.authenticate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GreetdAuthenticateArgs {
    /// User to log in.
    pub username: String,
}

/// Arguments for `greetd.respond`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct GreetdRespondArgs {
    /// The answer to the current prompt, which may be a password. Empty when absent.
    #[serde(default)]
    pub response: Option<String>,
}

// Written by hand so a stray `{:?}` in a log line cannot print the password.
impl fmt::Debug for GreetdRespondArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GreetdRespondArgs")
            .field("response", &self.response.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Arguments for `greetd.start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GreetdStartArgs {
    /// Command to run as the logged-in user, program first.
    pub cmd: Vec<String>,
    /// Extra environment for it, as `NAME=value` strings.
    pub env: Vec<String>,
}

/// Arguments for `greetd.cancel`: none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GreetdCancelArgs {}

/// Reply for the `greetd.*` commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct GreetdReply {
    /// Whether the request was sent to greetd. What greetd made of it arrives on `greetd.state`.
    pub ok: bool,
    /// Why it was not sent (no socket, wrong phase).
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::GreetdRespondArgs;
    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    #[test]
    fn state_validates() {
        assert!(!is_ephemeral("greetd.state"));
        for phase in ["idle", "creating", "prompting", "responding", "ready", "done"] {
            assert!(validate_event("greetd.state", &json!({ "phase": phase })).is_ok());
        }
        assert!(
            validate_event(
                "greetd.state",
                &json!({
                    "phase": "prompting", "username": "yago", "message": "Password:",
                    "message_type": "secret", "error_type": null
                })
            )
            .is_ok()
        );
        for bad in [
            json!({}),
            json!({ "phase": "logged_in" }),
            json!({ "phase": "idle", "messageType": "x" }),
            json!({ "phase": "idle", "username": 1 }),
        ] {
            assert_eq!(
                validate_event("greetd.state", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn commands_validate() {
        assert!(validate_command("greetd.authenticate", &json!({ "username": "yago" })).is_ok());
        assert!(validate_command("greetd.authenticate", &json!({})).is_err());
        assert!(validate_command("greetd.respond", &json!({ "response": "pw" })).is_ok());
        assert!(validate_command("greetd.respond", &json!({})).is_ok());
        assert!(validate_command("greetd.respond", &json!({ "response": 5 })).is_err());
        assert!(
            validate_command("greetd.start", &json!({ "cmd": ["sway"], "env": ["A=b"] })).is_ok()
        );
        assert!(validate_command("greetd.start", &json!({ "cmd": ["sway"] })).is_err());
        assert!(validate_command("greetd.cancel", &json!({})).is_ok());
        assert!(validate_command("greetd.cancel", &json!({ "x": 1 })).is_err());
        for channel in [
            "greetd.authenticate",
            "greetd.respond",
            "greetd.start",
            "greetd.cancel",
        ] {
            assert!(validate_reply(channel, &json!({ "ok": true })).is_ok());
            assert!(validate_reply(channel, &json!({ "ok": false, "error": "no socket" })).is_ok());
            assert!(validate_reply(channel, &json!({ "ok": "yes" })).is_err());
        }
    }

    #[test]
    fn respond_debug_hides_the_secret() {
        let args = GreetdRespondArgs {
            response: Some("hunter2".into()),
        };
        let shown = format!("{args:?} {args:#?}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn respond_validation_errors_never_echo_the_payload() {
        for bad in [
            json!({ "response": 123456 }),
            json!({ "response": ["hunter2"] }),
            json!({ "hunter2": "hunter2" }),
            json!(["hunter2"]),
            json!("hunter2"),
        ] {
            let err = validate_command("greetd.respond", &bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidPayload);
            assert!(!err.message.contains("hunter2"), "{}", err.message);
            assert!(!err.message.contains("123456"), "{}", err.message);
        }
    }
}
