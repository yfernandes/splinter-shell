//! SPP wire codec: one JSON object per line (`{v, type, id?, key?, payload?}`), Draft 1.2.
//!
//! Strict about the value model: a missing `payload` is *absent* and `payload: null` is a JSON
//! null, and `{}` and `[]` stay different values. Nothing here ever puts a payload or key into
//! an error string, so a diagnostic cannot leak a sensitive value.

use std::fmt;

use serde::Serialize;
use serde_json::{Map, Value};
use ts_rs::TS;

/// The only protocol version (`v`).
pub const SPP_VERSION: u64 = 1;
/// Draft 1.2 line limit: 16 MiB of UTF-8, newline excluded.
pub const DEFAULT_MAX_LINE: usize = 16 * 1024 * 1024;

macro_rules! kinds {
    ($($variant:ident => $wire:literal),* $(,)?) => {
        /// SPP message type (`type` on the wire).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Kind { $($variant),* }

        impl Kind {
            /// The wire spelling.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),* }
            }

            /// Parses a wire spelling.
            pub fn parse(s: &str) -> Option<Self> {
                match s { $($wire => Some(Self::$variant),)* _ => None }
            }
        }
    };
}

kinds! {
    Hello => "hello", Welcome => "welcome", Reject => "reject", Ready => "ready",
    Stop => "stop", Suspend => "suspend", Resume => "resume",
    Set => "set", Unset => "unset", Get => "get", Watch => "watch", Unwatch => "unwatch",
    Value => "value",
    Handle => "handle", Unhandle => "unhandle", Call => "call", Cancel => "cancel",
    Result => "result", Error => "error",
    Emit => "emit", On => "on", Off => "off", Event => "event",
}

/// One SPP message. `payload: None` is absent; `Some(Value::Null)` is JSON null.
#[derive(Clone, PartialEq)]
pub struct Message {
    /// Message type.
    pub kind: Kind,
    /// Correlation id, scoped to one connection.
    pub id: Option<String>,
    /// Absolute dotted key.
    pub key: Option<String>,
    /// Payload, with absent distinct from null.
    pub payload: Option<Value>,
    /// Per-call deadline in milliseconds (`call` only). Unknown envelope fields are ignored by
    /// other implementations, so this is a compatible extension of the envelope.
    pub timeout_ms: Option<u64>,
}

impl fmt::Debug for Message {
    // Keys and payloads can be sensitive: Debug shows the shape only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Message")
            .field("kind", &self.kind)
            .field("id", &self.id)
            .field("has_key", &self.key.is_some())
            .field("has_payload", &self.payload.is_some())
            .finish()
    }
}

impl Message {
    /// A message with only a type.
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            id: None,
            key: None,
            payload: None,
            timeout_ms: None,
        }
    }

    /// Sets the correlation id.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the key.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Sets the payload (use `None` for absent).
    pub fn with_payload(mut self, payload: Option<Value>) -> Self {
        self.payload = payload;
        self
    }

    /// Roughly the bytes this takes as a line, for queue limits.
    pub(crate) fn size(&self) -> usize {
        fn of(value: &Value) -> usize {
            match value {
                Value::Null | Value::Bool(_) | Value::Number(_) => 8,
                Value::String(s) => s.len() + 8,
                Value::Array(items) => 8 + items.iter().map(of).sum::<usize>(),
                Value::Object(map) => 8 + map.iter().map(|(k, v)| k.len() + of(v)).sum::<usize>(),
            }
        }
        32 + self.id.as_ref().map_or(0, String::len)
            + self.key.as_ref().map_or(0, String::len)
            + self.payload.as_ref().map_or(0, of)
    }

    /// Encodes as one line including the trailing newline.
    pub fn encode_line(&self) -> Vec<u8> {
        let mut map = Map::new();
        map.insert("v".into(), Value::from(SPP_VERSION));
        map.insert("type".into(), Value::from(self.kind.as_str()));
        if let Some(id) = &self.id {
            map.insert("id".into(), Value::from(id.as_str()));
        }
        if let Some(key) = &self.key {
            map.insert("key".into(), Value::from(key.as_str()));
        }
        if let Some(payload) = &self.payload {
            map.insert("payload".into(), payload.clone());
        }
        if let Some(ms) = self.timeout_ms {
            map.insert("timeout_ms".into(), Value::from(ms));
        }
        let mut line = serde_json::to_vec(&Value::Object(map)).unwrap_or_default();
        line.push(b'\n');
        line
    }
}

/// Why a line could not be decoded. No variant carries message content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    /// Longer than the configured line limit.
    TooLong,
    /// Not valid UTF-8.
    NotUtf8,
    /// Not valid JSON.
    NotJson,
    /// Valid JSON but not an object.
    NotObject,
    /// `v` missing or not 1.
    BadVersion,
    /// `type` missing or not a string.
    MissingType,
    /// `type` names no known message.
    UnknownType,
    /// A known field has the wrong JSON type.
    BadField(&'static str),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => f.write_str("line too long"),
            Self::NotUtf8 => f.write_str("line is not UTF-8"),
            Self::NotJson => f.write_str("line is not JSON"),
            Self::NotObject => f.write_str("message is not an object"),
            Self::BadVersion => f.write_str("unsupported protocol version"),
            Self::MissingType => f.write_str("missing message type"),
            Self::UnknownType => f.write_str("unknown message type"),
            Self::BadField(name) => write!(f, "invalid field '{name}'"),
        }
    }
}

impl std::error::Error for CodecError {}

/// A decode failure plus the correlation id, when one could still be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeFailure {
    /// What went wrong.
    pub error: CodecError,
    /// The `id` string, if the line was an object that carried one.
    pub id: Option<String>,
}

impl From<CodecError> for DecodeFailure {
    fn from(error: CodecError) -> Self {
        Self { error, id: None }
    }
}

/// Decodes one line (a trailing `\n` or `\r\n` is tolerated) of at most `max_line` bytes.
pub fn decode_line(line: &[u8], max_line: usize) -> Result<Message, DecodeFailure> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.len() > max_line {
        return Err(CodecError::TooLong.into());
    }
    let text = std::str::from_utf8(line).map_err(|_| CodecError::NotUtf8)?;
    let value: Value = serde_json::from_str(text).map_err(|_| CodecError::NotJson)?;
    let Value::Object(mut map) = value else {
        return Err(CodecError::NotObject.into());
    };
    let id = match map.get("id") {
        None => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            return Err(DecodeFailure {
                error: CodecError::BadField("id"),
                id: None,
            });
        }
    };
    let fail = |error| DecodeFailure {
        error,
        id: id.clone(),
    };
    if map.get("v").and_then(Value::as_u64) != Some(SPP_VERSION) {
        return Err(fail(CodecError::BadVersion));
    }
    let kind = match map.get("type") {
        Some(Value::String(s)) => Kind::parse(s).ok_or_else(|| fail(CodecError::UnknownType))?,
        _ => return Err(fail(CodecError::MissingType)),
    };
    let key = match map.get("key") {
        None => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err(fail(CodecError::BadField("key"))),
    };
    let timeout_ms = match map.get("timeout_ms") {
        None => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| fail(CodecError::BadField("timeout_ms")))?,
        ),
    };
    let payload = map.remove("payload");
    Ok(Message {
        kind,
        id,
        key,
        payload,
        timeout_ms,
    })
}

/// SPP core error codes. On the typed bus they are the prefix of an error's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "PluginErrorCode")]
pub enum Code {
    /// No such key or handler.
    NotFound,
    /// Access refused.
    Denied,
    /// Malformed or invalid request.
    Invalid,
    /// The handler or capability is not available now.
    Unavailable,
    /// The deadline passed.
    Timeout,
    /// The caller cancelled.
    Cancelled,
    /// A handler is already registered.
    Conflict,
    /// Anything else.
    Internal,
}

impl Code {
    /// The wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Denied => "denied",
            Self::Invalid => "invalid",
            Self::Unavailable => "unavailable",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::Conflict => "conflict",
            Self::Internal => "internal",
        }
    }

    /// Parses a wire spelling.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "not_found" => Self::NotFound,
            "denied" => Self::Denied,
            "invalid" => Self::Invalid,
            "unavailable" => Self::Unavailable,
            "timeout" => Self::Timeout,
            "cancelled" => Self::Cancelled,
            "conflict" => Self::Conflict,
            "internal" => Self::Internal,
            _ => return None,
        })
    }
}

/// `{code, message, data?}`.
#[derive(Clone, PartialEq)]
pub struct SppError {
    /// Core code.
    pub code: Code,
    /// Human-readable text. The host never puts keys or payloads in it.
    pub message: String,
    /// Optional structured detail from a handler.
    pub data: Option<Value>,
}

impl fmt::Debug for SppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SppError")
            .field("code", &self.code)
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}

impl SppError {
    /// An error with no data.
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The wire payload.
    pub fn to_payload(&self) -> Value {
        let mut map = Map::new();
        map.insert("code".into(), Value::from(self.code.as_str()));
        map.insert("message".into(), Value::from(self.message.as_str()));
        if let Some(data) = &self.data {
            map.insert("data".into(), data.clone());
        }
        Value::Object(map)
    }

    /// Reads a handler's `error` payload; an unreadable one becomes `internal`.
    pub fn from_payload(payload: Option<&Value>) -> Self {
        let parsed = payload.and_then(Value::as_object).and_then(|map| {
            let code = Code::parse(map.get("code")?.as_str()?)?;
            let message = map.get("message")?.as_str()?.to_owned();
            Some(Self {
                code,
                message,
                data: map.get("data").cloned(),
            })
        });
        parsed.unwrap_or_else(|| Self::new(Code::Internal, "handler returned an invalid error"))
    }
}

/// One framed line, or a report that a line exceeded the limit and was skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A complete non-empty line, newline removed.
    Complete(Vec<u8>),
    /// A line longer than the limit. Its bytes were discarded without buffering.
    Oversize,
}

/// Splits a byte stream into lines with bounded memory. No I/O: feed it what you read.
#[derive(Debug)]
pub struct LineSplitter {
    buf: Vec<u8>,
    max: usize,
    discarding: bool,
}

impl LineSplitter {
    /// A splitter that rejects lines over `max` bytes.
    pub fn new(max: usize) -> Self {
        Self {
            buf: Vec::new(),
            max,
            discarding: false,
        }
    }

    /// Bytes currently buffered for the unfinished line.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Consumes a chunk and returns every line it completed.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Line> {
        let mut out = Vec::new();
        let mut rest = chunk;
        while !rest.is_empty() {
            let (piece, ended) = match rest.iter().position(|&b| b == b'\n') {
                Some(at) => (&rest[..at], true),
                None => (rest, false),
            };
            rest = if ended { &rest[piece.len() + 1..] } else { &[] };
            if !self.discarding {
                if self.buf.len() + piece.len() > self.max {
                    self.buf.clear();
                    self.discarding = true;
                } else {
                    self.buf.extend_from_slice(piece);
                }
            }
            if ended {
                if self.discarding {
                    out.push(Line::Oversize);
                    self.discarding = false;
                } else if !self.buf.is_empty() {
                    out.push(Line::Complete(std::mem::take(&mut self.buf)));
                }
            }
        }
        out
    }
}
