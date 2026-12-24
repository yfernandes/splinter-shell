//! Built-in `polkit.*` channel payload types (the polkit authentication agent).
//!
//! Every event here is **ephemeral**, including `polkit.request`:
//!
//! - `request`, `prompt`, `info`, `error` and `completed` each report one step of one
//!   authorization request. A cached `request` would outlive its request, since `completed` is a
//!   different channel and does not replace it, so a late subscriber would be shown a dialog for
//!   something already settled.
//! - `request_id` is the polkit cookie, which is what authorises answering the request. It is
//!   not kept around for whoever subscribes later.
//!
//! The cost is that a page that reloads while a dialog is open loses it. So the service publishes the
//! open requests and the open prompt again when the channels are watched after a moment without a
//! subscriber, and cancels a request that nobody reacts to.
//!
//! `polkit.respond` carries the user's secret, so it is handled like `auth.respond`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, ephemeral, secret_command};
use crate::secret::wipe_string;

pub(super) const EVENTS: &[EventSpec] = &[
    ephemeral::<PolkitRequest>("polkit.request"),
    ephemeral::<PolkitPrompt>("polkit.prompt"),
    ephemeral::<PolkitMessage>("polkit.info"),
    ephemeral::<PolkitMessage>("polkit.error"),
    ephemeral::<PolkitCompleted>("polkit.completed"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    secret_command::<PolkitRespondArgs, PolkitRespondReply>("polkit.respond"),
    command::<PolkitCancelArgs, OkReply>("polkit.cancel"),
];

/// A program asked for an authorization, published on `polkit.request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PolkitRequest {
    /// Identifier of this request, also called the cookie. Use it in every later call.
    pub request_id: String,
    /// polkit action (for example `org.freedesktop.systemd1.manage-units`).
    pub action_id: String,
    /// Text polkit wants shown to the user.
    pub message: String,
    /// Icon name for the action, if it has one.
    #[serde(default)]
    pub icon_name: Option<String>,
    /// Users who could approve, as polkit identity strings (for example `unix-user:root`).
    pub identities: Vec<String>,
    /// Extra details about the action, by key. Keys are chosen by the program that asked.
    pub details: BTreeMap<String, String>,
}

/// A question for the user, published on `polkit.prompt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PolkitPrompt {
    /// The request this prompt belongs to.
    pub request_id: String,
    /// Identifier to pass back to `polkit.respond`.
    pub prompt_id: u32,
    /// Whether to show what the user types. `false` for a password.
    pub echo: bool,
    /// Text of the prompt.
    pub message: String,
}

/// A message about a request, published on `polkit.info` and `polkit.error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PolkitMessage {
    /// The request this message belongs to.
    pub request_id: String,
    /// The text to show. No answer is expected.
    pub message: String,
}

/// A request is over, published on `polkit.completed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PolkitCompleted {
    /// The request that ended. Close its dialog.
    pub request_id: String,
    /// Whether authorization was granted.
    pub ok: bool,
}

/// Arguments for `polkit.respond`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PolkitRespondArgs {
    /// The request being answered.
    pub request_id: String,
    /// The `prompt_id` of the prompt being answered.
    pub prompt_id: u32,
    /// The answer, which may be a password. Empty when absent.
    #[serde(default)]
    pub response: Option<String>,
}

// Written by hand so a stray `{:?}` in a log line cannot print the password.
impl fmt::Debug for PolkitRespondArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PolkitRespondArgs")
            .field("request_id", &"<redacted>")
            .field("prompt_id", &self.prompt_id)
            .field("response", &self.response.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

// Every decoded copy is wiped, wherever it was made.
impl Drop for PolkitRespondArgs {
    fn drop(&mut self) {
        if let Some(response) = &mut self.response {
            wipe_string(response);
        }
    }
}

/// Reply for `polkit.respond`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PolkitRespondReply {
    /// Whether the answer was passed on. The outcome arrives as another prompt, info, error or
    /// `polkit.completed`.
    pub ok: bool,
    /// Why the answer was refused (unknown request, no prompt waiting, wrong prompt).
    #[serde(default)]
    pub error: Option<String>,
}

/// Arguments for `polkit.cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PolkitCancelArgs {
    /// The request to cancel.
    pub request_id: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::PolkitRespondArgs;
    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    #[test]
    fn every_polkit_event_is_ephemeral() {
        for channel in [
            "polkit.request",
            "polkit.prompt",
            "polkit.info",
            "polkit.error",
            "polkit.completed",
        ] {
            assert!(is_ephemeral(channel), "{channel}");
        }
    }

    #[test]
    fn request_validates() {
        let good = json!({
            "request_id": "cookie-1", "action_id": "org.example.do", "message": "Authentication is required",
            "icon_name": null, "identities": ["unix-user:root"], "details": { "program": "/usr/bin/x" }
        });
        assert!(validate_event("polkit.request", &good).is_ok());
        let mut without_icon = good.clone();
        without_icon.as_object_mut().unwrap().remove("icon_name");
        assert!(validate_event("polkit.request", &without_icon).is_ok());

        for bad in [
            json!({ "request_id": "c", "action_id": "a", "message": "m", "identities": [] }),
            json!({ "request_id": "c", "action_id": "a", "message": "m", "identities": [], "details": { "k": 1 } }),
            json!({ "requestId": "c", "action_id": "a", "message": "m", "identities": [], "details": {} }),
        ] {
            assert_eq!(
                validate_event("polkit.request", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn prompt_info_error_and_completed_validate() {
        assert!(
            validate_event(
                "polkit.prompt",
                &json!({ "request_id": "c", "prompt_id": 0, "echo": false, "message": "Password:" })
            )
            .is_ok()
        );
        assert!(validate_event("polkit.prompt", &json!({ "request_id": "c", "prompt_id": 0 })).is_err());
        for channel in ["polkit.info", "polkit.error"] {
            assert!(validate_event(channel, &json!({ "request_id": "c", "message": "m" })).is_ok());
            assert!(validate_event(channel, &json!({ "request_id": "c" })).is_err());
        }
        assert!(validate_event("polkit.completed", &json!({ "request_id": "c", "ok": true })).is_ok());
        assert!(validate_event("polkit.completed", &json!({ "request_id": "c", "ok": "y" })).is_err());
    }

    #[test]
    fn commands_validate() {
        for good in [
            json!({ "request_id": "c", "prompt_id": 0, "response": "pw" }),
            json!({ "request_id": "c", "prompt_id": 0 }),
        ] {
            assert!(validate_command("polkit.respond", &good).is_ok());
        }
        assert!(validate_command("polkit.respond", &json!({ "request_id": "c" })).is_err());
        assert!(validate_reply("polkit.respond", &json!({ "ok": false, "error": "wrong promptId" })).is_ok());
        assert!(validate_reply("polkit.respond", &json!({ "error": "x" })).is_err());

        assert!(validate_command("polkit.cancel", &json!({ "request_id": "c" })).is_ok());
        assert!(validate_command("polkit.cancel", &json!({})).is_err());
        assert!(validate_reply("polkit.cancel", &json!({ "ok": false })).is_ok());
    }

    #[test]
    fn respond_debug_hides_the_secret() {
        let args = PolkitRespondArgs {
            request_id: "cookie-1".into(),
            prompt_id: 1,
            response: Some("hunter2".into()),
        };
        let shown = format!("{args:?} {args:#?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(!shown.contains("cookie-1"), "{shown}");
    }

    #[test]
    fn respond_validation_errors_never_echo_the_payload() {
        for bad in [
            json!({ "request_id": "c", "prompt_id": "hunter2" }),
            json!({ "request_id": "c", "prompt_id": 1, "response": 123456 }),
            json!({ "request_id": "c", "prompt_id": 1, "hunter2": 1 }),
        ] {
            let err = validate_command("polkit.respond", &bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidPayload);
            assert!(!err.message.contains("hunter2"), "{}", err.message);
            assert!(!err.message.contains("123456"), "{}", err.message);
        }
    }
}
