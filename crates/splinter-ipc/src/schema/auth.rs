//! Built-in `auth.*` channel payload types (PAM conversations, used by the lock screen).
//!
//! `auth.prompt` and `auth.result` are **ephemeral**. They report one step of one conversation:
//! a cached prompt would show a late subscriber a question that nobody is waiting on, and a
//! cached `ok: true` result could be mistaken for a fresh success. A page that reloads in the
//! middle of a conversation loses it and starts again with `auth.begin`.
//!
//! `auth.respond` carries the user's secret. Its argument type has a `Debug` that hides it, and
//! the registry withholds the details of a failed validation (see `secret_command`).

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, ephemeral, secret_command};
use crate::secret::wipe_string;

pub(super) const EVENTS: &[EventSpec] = &[
    ephemeral::<AuthPrompt>("auth.prompt"),
    ephemeral::<AuthResult>("auth.result"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<AuthBeginArgs, AuthBeginReply>("auth.begin"),
    secret_command::<AuthRespondArgs, AuthRespondReply>("auth.respond"),
    command::<AuthCancelArgs, OkReply>("auth.cancel"),
];

/// How a PAM prompt is to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AuthPromptStyle {
    /// Ask for input and hide what is typed (a password).
    EchoOff,
    /// Ask for input and show what is typed (a user name).
    EchoOn,
    /// Show an error message; no answer is expected.
    ErrorMsg,
    /// Show an informational message; no answer is expected.
    TextInfo,
}

/// A PAM prompt or message, published on `auth.prompt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AuthPrompt {
    /// Conversation this belongs to, from the `auth.begin` reply.
    pub conversation_id: String,
    /// Identifier to pass back to `auth.respond`. Only the `echo_off` and `echo_on` styles need
    /// an answer.
    pub prompt_id: u32,
    /// How to show it.
    pub style: AuthPromptStyle,
    /// Text PAM asked to show.
    pub message: String,
}

/// How a conversation ended, published on `auth.result`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AuthResult {
    /// Conversation that ended.
    pub conversation_id: String,
    /// Whether PAM accepted the user.
    pub ok: bool,
    /// Why it did not succeed (wrong password, cancelled, PAM error).
    #[serde(default)]
    pub reason: Option<String>,
}

/// Arguments for `auth.begin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AuthBeginArgs {
    /// PAM service (stack) to use. The service picks its default when absent.
    #[serde(default)]
    pub service: Option<String>,
    /// User to authenticate. The current user when absent.
    #[serde(default)]
    pub user: Option<String>,
}

/// Reply for `auth.begin`. Prompts follow on `auth.prompt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AuthBeginReply {
    /// Whether a conversation started.
    pub ok: bool,
    /// Identifier of the new conversation. Present when `ok` is `true`.
    #[serde(default)]
    pub conversation_id: Option<String>,
    /// Why no conversation started.
    #[serde(default)]
    pub error: Option<String>,
}

/// Arguments for `auth.respond`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AuthRespondArgs {
    /// Conversation the prompt belongs to.
    pub conversation_id: String,
    /// The `prompt_id` of the prompt being answered.
    pub prompt_id: u32,
    /// The answer, which may be a password. Empty when absent.
    #[serde(default)]
    pub response: Option<String>,
}

// Written by hand so a stray `{:?}` in a log line cannot print the password.
impl fmt::Debug for AuthRespondArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthRespondArgs")
            .field("conversation_id", &self.conversation_id)
            .field("prompt_id", &self.prompt_id)
            .field("response", &self.response.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

// Every decoded copy is wiped, wherever it was made.
impl Drop for AuthRespondArgs {
    fn drop(&mut self) {
        if let Some(response) = &mut self.response {
            wipe_string(response);
        }
    }
}

/// Reply for `auth.respond`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AuthRespondReply {
    /// Whether the answer was passed on. The outcome arrives on `auth.prompt` or `auth.result`.
    pub ok: bool,
    /// Why the answer was not accepted (unknown conversation, no prompt waiting).
    #[serde(default)]
    pub error: Option<String>,
}

/// Arguments for `auth.cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AuthCancelArgs {
    /// Conversation to stop.
    pub conversation_id: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::AuthRespondArgs;
    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    #[test]
    fn prompt_and_result_are_ephemeral_and_validate() {
        assert!(is_ephemeral("auth.prompt"));
        assert!(is_ephemeral("auth.result"));
        for style in ["echo_off", "echo_on", "error_msg", "text_info"] {
            let prompt =
                json!({ "conversation_id": "c1", "prompt_id": 0, "style": style, "message": "Password:" });
            assert!(validate_event("auth.prompt", &prompt).is_ok());
        }
        for bad in [
            json!({ "conversation_id": "c1", "prompt_id": 0, "style": "echoOff", "message": "x" }),
            json!({ "conversation_id": "c1", "prompt_id": 0, "style": "echo_off" }),
            json!({ "conversationId": "c1", "prompt_id": 0, "style": "echo_off", "message": "x" }),
        ] {
            assert_eq!(
                validate_event("auth.prompt", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
        assert!(validate_event("auth.result", &json!({ "conversation_id": "c1", "ok": true })).is_ok());
        assert!(
            validate_event(
                "auth.result",
                &json!({ "conversation_id": "c1", "ok": false, "reason": "wrong password" })
            )
            .is_ok()
        );
        assert!(validate_event("auth.result", &json!({ "conversation_id": "c1" })).is_err());
    }

    #[test]
    fn begin_and_cancel_validate() {
        for good in [json!({}), json!({ "service": "login", "user": null })] {
            assert!(validate_command("auth.begin", &good).is_ok());
        }
        assert!(validate_command("auth.begin", &json!({ "user": 1 })).is_err());
        assert!(validate_reply("auth.begin", &json!({ "ok": true, "conversation_id": "c1" })).is_ok());
        assert!(validate_reply("auth.begin", &json!({ "ok": false, "error": "no pam" })).is_ok());
        assert!(validate_reply("auth.begin", &json!({ "conversation_id": "c1" })).is_err());

        assert!(validate_command("auth.cancel", &json!({ "conversation_id": "c1" })).is_ok());
        assert!(validate_command("auth.cancel", &json!({})).is_err());
        assert!(validate_reply("auth.cancel", &json!({ "ok": true })).is_ok());
    }

    #[test]
    fn respond_validates() {
        for good in [
            json!({ "conversation_id": "c1", "prompt_id": 0, "response": "pw" }),
            json!({ "conversation_id": "c1", "prompt_id": 0 }),
            json!({ "conversation_id": "c1", "prompt_id": 0, "response": null }),
        ] {
            assert!(validate_command("auth.respond", &good).is_ok());
        }
        assert!(validate_command("auth.respond", &json!({ "prompt_id": 0 })).is_err());
        assert!(validate_reply("auth.respond", &json!({ "ok": true })).is_ok());
        assert!(validate_reply("auth.respond", &json!({ "ok": "yes" })).is_err());
    }

    #[test]
    fn respond_debug_hides_the_secret() {
        let args = AuthRespondArgs {
            conversation_id: "c1".into(),
            prompt_id: 1,
            response: Some("hunter2".into()),
        };
        let shown = format!("{args:?} {args:#?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("c1"));
    }

    #[test]
    fn respond_validation_errors_never_echo_the_payload() {
        // serde would print the offending value ("invalid type: string \"hunter2\"") and field
        // names, so the registry must withhold the detail for this command.
        for bad in [
            json!({ "conversation_id": "c1", "prompt_id": "hunter2" }),
            json!({ "conversation_id": "hunter2", "prompt_id": 1, "response": 123456 }),
            json!({ "conversation_id": "c1", "prompt_id": 1, "hunter2": "hunter2" }),
            json!({ "conversation_id": 1, "prompt_id": 1, "response": ["hunter2"] }),
        ] {
            let err = validate_command("auth.respond", &bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidPayload);
            assert!(!err.message.contains("hunter2"), "{}", err.message);
            assert!(!err.message.contains("123456"), "{}", err.message);
            assert!(err.message.contains("auth.respond"));
        }
    }
}
