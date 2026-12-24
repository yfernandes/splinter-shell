//! Wire envelope v1, message types, and error payloads.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::channel;
use crate::schema::is_secret_command;
use crate::schema::plugins::RESOLVE;

/// Current wire protocol version.
pub const VERSION: u32 = 1;

const fn default_version() -> u32 {
    VERSION
}

/// Errors returned when decoding, validating, or encoding an [`Envelope`].
#[derive(Debug)]
pub enum Error {
    /// JSON serialization or deserialization failed.
    Json(serde_json::Error),
    /// Envelope version is not [`VERSION`].
    UnsupportedVersion(u32),
    /// Channel name or subscription pattern is invalid.
    InvalidChannel,
    /// Message type requires a channel, but none was provided.
    MissingChannel,
    /// Message type requires a correlation `id`, but none was provided.
    MissingCorrelationId,
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "json error: {err}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported envelope version: {v}"),
            Self::InvalidChannel => f.write_str("invalid channel name"),
            Self::MissingChannel => f.write_str("missing required channel"),
            Self::MissingCorrelationId => f.write_str("missing required correlation id"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            _ => None,
        }
    }
}

/// Wire message kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageType {
    /// Subscribe to a channel or `.*` pattern.
    Subscribe,
    /// Unsubscribe from a channel or `.*` pattern.
    Unsubscribe,
    /// Broadcast event on an exact channel.
    Event,
    /// Request command on an exact channel.
    Command,
    /// Successful reply correlated by `id`.
    Reply,
    /// Error reply correlated by `id`.
    Error,
    /// Client identification carrying a manifest payload.
    Identify,
}

/// Machine-readable error codes carried in [`ErrorPayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed or invalid request envelope.
    BadRequest,
    /// Unsupported protocol version.
    UnsupportedVersion,
    /// Channel does not exist.
    UnknownChannel,
    /// Command is not recognized on the target channel.
    UnknownCommand,
    /// No handler is registered for the command.
    HandlerNotRegistered,
    /// Payload failed schema validation.
    InvalidPayload,
    /// Unexpected internal error.
    Internal,
}

/// Standard payload for [`MessageType::Error`] envelopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorPayload {
    /// Machine-readable error classification.
    pub code: ErrorCode,
    /// Human-readable error description.
    pub message: String,
}

/// Versioned IPC message envelope.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    /// Wire protocol version; defaults to [`VERSION`] when omitted.
    #[serde(default = "default_version")]
    pub v: u32,
    /// Message kind (`"type"` on the wire).
    #[serde(rename = "type")]
    pub kind: MessageType,
    /// Optional correlation identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Optional target channel or subscription pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Opaque JSON payload; defaults to `null` when omitted.
    #[serde(default)]
    pub payload: Value,
}

impl fmt::Debug for Envelope {
    // What plugins send can be sensitive, their key names included, and some commands carry a
    // password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let channel = self.channel.as_deref();
        let mut out = f.debug_struct("Envelope");
        out.field("v", &self.v)
            .field("kind", &self.kind)
            .field("id", &self.id)
            .field("channel", &channel.map(channel::for_diagnostics));
        if channel
            .is_some_and(|c| channel::is_plugin_channel(c) || c == RESOLVE || is_secret_command(c))
        {
            out.finish_non_exhaustive()
        } else {
            out.field("payload", &self.payload).finish()
        }
    }
}

/// Where and how `err` failed, without the text it quotes from the input.
pub fn describe_json_error(err: &serde_json::Error) -> String {
    let kind = match err.classify() {
        serde_json::error::Category::Io => "read error",
        serde_json::error::Category::Syntax => "not valid JSON",
        serde_json::error::Category::Data => "not an envelope",
        serde_json::error::Category::Eof => "incomplete JSON",
    };
    format!("{kind} at line {} column {}", err.line(), err.column())
}

impl Envelope {
    /// Creates a new v1 envelope with no `id`, no `channel`, and a `null` payload.
    pub fn new(kind: MessageType) -> Self {
        Self {
            v: VERSION,
            kind,
            id: None,
            channel: None,
            payload: Value::Null,
        }
    }

    /// Deserializes and validates an [`Envelope`] from JSON bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let envelope: Self = serde_json::from_slice(bytes)?;
        envelope.validate()?;
        Ok(envelope)
    }

    /// Deserializes and validates an [`Envelope`] from a JSON string.
    pub fn parse_str(s: &str) -> Result<Self, Error> {
        Self::parse(s.as_bytes())
    }

    /// Validates and serializes this [`Envelope`] to JSON bytes.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        Ok(serde_json::to_vec(self)?)
    }

    /// Validates and serializes this [`Envelope`] to a JSON string.
    pub fn encode_string(&self) -> Result<String, Error> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    /// Validates version, required fields, and channel format for this message kind.
    pub fn validate(&self) -> Result<(), Error> {
        if self.v != VERSION {
            return Err(Error::UnsupportedVersion(self.v));
        }

        match self.kind {
            MessageType::Subscribe | MessageType::Unsubscribe => {
                let channel = self.channel.as_deref().ok_or(Error::MissingChannel)?;
                if !channel::is_valid_subscription(channel) {
                    return Err(Error::InvalidChannel);
                }
            }
            MessageType::Event | MessageType::Command => {
                let channel = self.channel.as_deref().ok_or(Error::MissingChannel)?;
                if !channel::is_valid_channel(channel) {
                    return Err(Error::InvalidChannel);
                }
            }
            MessageType::Reply | MessageType::Error => {
                if self.id.is_none() {
                    return Err(Error::MissingCorrelationId);
                }
                if let Some(channel) = self.channel.as_deref()
                    && !channel::is_valid_channel(channel)
                {
                    return Err(Error::InvalidChannel);
                }
            }
            MessageType::Identify => {}
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Envelope, Error, ErrorCode, ErrorPayload, MessageType, VERSION};

    #[test]
    fn debug_hides_the_payload_of_a_secret_command() {
        let mut envelope = Envelope::new(MessageType::Command);
        envelope.payload = json!({ "response": "hunter2" });
        for channel in ["auth.respond", "polkit.respond", "greetd.respond"] {
            envelope.channel = Some(channel.to_owned());
            assert!(!format!("{envelope:?}").contains("hunter2"), "{channel}");
        }
        envelope.channel = Some("auth.cancel".to_owned());
        assert!(format!("{envelope:?}").contains("hunter2"));
    }

    #[test]
    fn event_envelope_parses_validates_and_encodes_with_opaque_payload() {
        let input =
            r#"{"v":1,"type":"event","channel":"hyprland.workspaces","payload":{"active":2}}"#;

        let parsed = Envelope::parse_str(input).unwrap();
        assert_eq!(parsed.v, VERSION);
        assert_eq!(parsed.kind, MessageType::Event);
        assert_eq!(parsed.channel.as_deref(), Some("hyprland.workspaces"));
        assert_eq!(parsed.payload["active"], json!(2));

        let encoded = parsed.encode().unwrap();
        let reparsed = Envelope::parse(&encoded).unwrap();
        assert_eq!(reparsed.kind, MessageType::Event);
        assert_eq!(reparsed.payload["active"], json!(2));
    }

    #[test]
    fn error_envelopes_require_correlation_id_and_carry_error_payload() {
        let input = r#"{"v":1,"type":"error","id":"cmd-7","payload":{"code":"invalid_payload","message":"bad payload"}}"#;

        let parsed = Envelope::parse_str(input).unwrap();
        assert_eq!(parsed.kind, MessageType::Error);

        let payload: ErrorPayload = serde_json::from_value(parsed.payload).unwrap();
        assert_eq!(payload.code, ErrorCode::InvalidPayload);
        assert_eq!(payload.message, "bad payload");
    }

    #[test]
    fn version_and_channel_validation_rejects_unsupported_wire_shapes() {
        assert!(matches!(
            Envelope::parse_str(r#"{"v":2,"type":"event","channel":"hyprland.workspaces"}"#),
            Err(Error::UnsupportedVersion(2))
        ));

        assert!(matches!(
            Envelope::parse_str(r#"{"v":1,"type":"subscribe","channel":"Hyprland.*"}"#),
            Err(Error::InvalidChannel)
        ));

        assert!(matches!(
            Envelope::parse_str(r#"{"v":1,"type":"reply","payload":{}}"#),
            Err(Error::MissingCorrelationId)
        ));

        assert!(matches!(
            Envelope::parse_str(r#"{"v":1,"type":"command"}"#),
            Err(Error::MissingChannel)
        ));
    }

    #[test]
    fn wildcards_rejected_outside_subscriptions() {
        assert!(
            Envelope::parse_str(r#"{"v":1,"type":"subscribe","channel":"hyprland.*"}"#).is_ok()
        );
        assert!(
            Envelope::parse_str(r#"{"v":1,"type":"unsubscribe","channel":"hyprland.*"}"#).is_ok()
        );

        for kind in ["event", "command"] {
            let input = format!(r#"{{"v":1,"type":"{kind}","channel":"hyprland.*"}}"#);
            assert!(matches!(
                Envelope::parse_str(&input),
                Err(Error::InvalidChannel)
            ));
        }

        for kind in ["reply", "error"] {
            let input = format!(r#"{{"v":1,"type":"{kind}","id":"1","channel":"hyprland.*"}}"#);
            assert!(matches!(
                Envelope::parse_str(&input),
                Err(Error::InvalidChannel)
            ));
        }

        let invalid = Envelope {
            v: VERSION,
            kind: MessageType::Event,
            id: None,
            channel: Some("hyprland.*".to_owned()),
            payload: Value::Null,
        };
        assert!(matches!(invalid.encode(), Err(Error::InvalidChannel)));
    }

    #[test]
    fn error_codes_round_trip() {
        let cases = [
            (ErrorCode::BadRequest, r#""bad_request""#),
            (ErrorCode::UnsupportedVersion, r#""unsupported_version""#),
            (ErrorCode::UnknownChannel, r#""unknown_channel""#),
            (ErrorCode::UnknownCommand, r#""unknown_command""#),
            (
                ErrorCode::HandlerNotRegistered,
                r#""handler_not_registered""#,
            ),
            (ErrorCode::InvalidPayload, r#""invalid_payload""#),
            (ErrorCode::Internal, r#""internal""#),
        ];

        for (code, wire) in cases {
            let encoded = serde_json::to_string(&code).unwrap();
            assert_eq!(encoded, wire);
            let decoded: ErrorCode = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, code);
        }
    }

    #[test]
    fn unknown_fields_are_rejected() {
        assert!(matches!(
            Envelope::parse_str(r#"{"v":1,"type":"identify","extra":true}"#),
            Err(Error::Json(_))
        ));

        assert!(
            serde_json::from_str::<ErrorPayload>(
                r#"{"code":"internal","message":"oops","extra":1}"#
            )
            .is_err()
        );
    }

    #[test]
    fn defaults_and_omitted_optional_fields() {
        let parsed = Envelope::parse_str(r#"{"type":"identify"}"#).unwrap();
        assert_eq!(parsed.v, VERSION);
        assert_eq!(parsed.id, None);
        assert_eq!(parsed.channel, None);
        assert_eq!(parsed.payload, Value::Null);

        let encoded = parsed.encode_string().unwrap();
        let value: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(value, json!({"v": 1, "type": "identify", "payload": null}));
    }
}
