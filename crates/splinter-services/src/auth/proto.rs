//! Parent and child pipe frames for the PAM helper, and the type that holds a password.
//!
//! Wire format (all integers little-endian):
//!
//! ```text
//! child -> parent
//!   u8 kind               0 = prompt, 1 = result
//!   prompt:  u8 style     0 echo_off, 1 echo_on, 2 error_msg, 3 text_info
//!            u32 id, u32 msg_len, msg_len bytes of message
//!   result:  u8 ok        0 = failed, 1 = success (nothing else is valid)
//!            i32 pam_status, u32 msg_len (0 = no message), msg_len bytes of message
//!
//! parent -> child
//!   u32 id, u32 text_len (0 = no response, for error_msg and text_info), text_len bytes
//! ```
//!
//! The bytes come from a process that talks to PAM modules and, on the response side, from the
//! user's password, so the codec treats them as untrusted: every length is checked against a cap
//! before anything is allocated, a frame that is not exactly what the format allows is refused,
//! and no input can make it panic. A stream that has been refused once is out of step with the
//! sender, so the decoders stay failed instead of guessing where the next frame starts.
//!
//! # Secrets
//!
//! A response is a password. [`Secret`] owns every byte that holds one: it is sized once and never
//! grows, so there is no reallocation that leaves a copy behind, it is wiped when dropped, it
//! cannot be cloned and its `Debug` shows nothing. The decoders accumulate input in a [`Secret`]
//! too, and wipe a frame's bytes as soon as it has been consumed. Error values carry no payload.

use std::fmt;
use std::sync::atomic::{Ordering, compiler_fence};

use splinter_ipc::schema::auth::AuthPromptStyle;

/// Longest prompt message the parent accepts.
pub const MAX_PROMPT_MESSAGE: usize = 4096;
/// Longest result message the parent accepts.
pub const MAX_RESULT_MESSAGE: usize = 512;
/// Longest response text.
pub const MAX_RESPONSE_TEXT: usize = 4096;

const CHILD_HEADER: usize = 10;
const RESPONSE_HEADER: usize = 8;
const KIND_PROMPT: u8 = 0;
const KIND_RESULT: u8 = 1;

/// Why a frame was refused. Carries no bytes of the frame, so it is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtoError {
    /// Not enough bytes yet. The incremental decoders turn this into "wait for more".
    TooShort,
    /// The kind byte is neither prompt nor result.
    UnknownKind,
    /// The prompt style byte is not one of the four styles.
    UnknownStyle,
    /// The `ok` byte of a result is neither 0 nor 1.
    BadFlag,
    /// A length field is over its cap.
    MessageTooLong,
    /// A response contains a NUL byte, which PAM could not take as a C string.
    EmbeddedNul,
    /// A success result with a PAM status other than success.
    Inconsistent,
}

impl ProtoError {
    /// Fixed description, never derived from the input.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooShort => "frame is incomplete",
            Self::UnknownKind => "unknown frame kind",
            Self::UnknownStyle => "unknown prompt style",
            Self::BadFlag => "invalid result flag",
            Self::MessageTooLong => "frame length over the limit",
            Self::EmbeddedNul => "text contains a NUL byte",
            Self::Inconsistent => "success result with a failing PAM status",
        }
    }
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for ProtoError {}

/// Bytes that must not outlive their use: a password, or a frame that carries one.
///
/// The buffer is allocated once at its final size and refuses to grow, so no reallocation can
/// leave an unwiped copy in freed memory. Dropping it overwrites the whole allocation with
/// volatile writes followed by a compiler fence, which the optimiser may not remove as a dead
/// store the way it can a plain `fill(0)` before a free.
///
/// It is not `Clone`, `Display` or comparable, and `Debug` prints `<redacted>`.
pub struct Secret {
    buf: Vec<u8>,
}

impl Secret {
    /// An empty secret with room for exactly `capacity` bytes.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
        }
    }

    /// Takes over the bytes of `text` without copying them, so the only copy is the one that
    /// gets wiped. Refuses an embedded NUL.
    ///
    /// The `String` should not have been grown by pushes on its way here: earlier reallocations
    /// are outside this type's reach.
    pub fn from_string(text: String) -> Result<Self, ProtoError> {
        let secret = Self {
            buf: text.into_bytes(),
        };
        // Checked after the move so that a refusal wipes the bytes too.
        if secret.buf.contains(&0) {
            return Err(ProtoError::EmbeddedNul);
        }
        Ok(secret)
    }

    /// Copies `bytes` into a buffer of exactly their size. Refuses an embedded NUL.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ProtoError> {
        if bytes.contains(&0) {
            return Err(ProtoError::EmbeddedNul);
        }
        let mut secret = Self::with_capacity(bytes.len());
        secret.buf.extend_from_slice(bytes);
        Ok(secret)
    }

    /// The bytes. The caller must not copy them into anything that is not wiped.
    pub fn expose(&self) -> &[u8] {
        &self.buf
    }

    /// Number of bytes held.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Whether no bytes are held.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Appends as much of `bytes` as fits in the original capacity and returns how many bytes
    /// were taken. Never reallocates.
    fn push_within_capacity(&mut self, bytes: &[u8]) -> usize {
        let room = self.buf.capacity() - self.buf.len();
        let take = room.min(bytes.len());
        self.buf.extend_from_slice(&bytes[..take]);
        take
    }

    /// Drops the first `n` bytes, shifting the rest down and wiping what is left behind.
    fn consume_front(&mut self, n: usize) {
        let n = n.min(self.buf.len());
        let len = self.buf.len();
        self.buf.copy_within(n.., 0);
        let ptr = self.buf.as_mut_ptr();
        // SAFETY: `len - n..len` lies inside the initialised part of the allocation.
        unsafe { wipe_raw(ptr.add(len - n), n) };
        self.buf.truncate(len - n);
    }

    /// Overwrites the whole allocation, including spare capacity, and empties the buffer.
    fn wipe(&mut self) {
        let ptr = self.buf.as_mut_ptr();
        // SAFETY: the allocation is `capacity` bytes long; writing a `u8` into spare capacity is
        // allowed, and nothing reads it as initialised data afterwards.
        unsafe { wipe_raw(ptr, self.buf.capacity()) };
        self.buf.clear();
    }
}

/// Zeroes `n` bytes with writes the compiler may not drop or merge, then fences.
///
/// # Safety
///
/// `ptr` must be valid for writes of `n` bytes.
unsafe fn wipe_raw(ptr: *mut u8, n: usize) {
    for i in 0..n {
        // SAFETY: in range by the caller's contract.
        unsafe { ptr.add(i).write_volatile(0) };
    }
    compiler_fence(Ordering::SeqCst);
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// A PAM message or question from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptFrame {
    /// How it is to be shown.
    pub style: AuthPromptStyle,
    /// Identifier the answer must carry.
    pub id: u32,
    /// Text PAM asked to show.
    pub message: String,
}

/// The end of a conversation, as the helper reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultFrame {
    /// Whether PAM accepted the user. The only source of a successful conversation.
    pub ok: bool,
    /// PAM's own status code, `0` for success.
    pub pam_status: i32,
    /// Why it failed, when the helper says.
    pub message: Option<String>,
}

/// An answer to a prompt, parent to child.
#[derive(Debug)]
pub struct ResponseFrame {
    /// The prompt being answered.
    pub id: u32,
    /// The answer; `None` is "no response" (also what an empty text decodes to).
    pub text: Option<Secret>,
}

/// One frame from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildFrame {
    /// A prompt.
    Prompt(PromptFrame),
    /// The result.
    Result(ResultFrame),
}

fn style_to_byte(style: AuthPromptStyle) -> u8 {
    match style {
        AuthPromptStyle::EchoOff => 0,
        AuthPromptStyle::EchoOn => 1,
        AuthPromptStyle::ErrorMsg => 2,
        AuthPromptStyle::TextInfo => 3,
    }
}

fn style_from_byte(byte: u8) -> Result<AuthPromptStyle, ProtoError> {
    match byte {
        0 => Ok(AuthPromptStyle::EchoOff),
        1 => Ok(AuthPromptStyle::EchoOn),
        2 => Ok(AuthPromptStyle::ErrorMsg),
        3 => Ok(AuthPromptStyle::TextInfo),
        _ => Err(ProtoError::UnknownStyle),
    }
}

fn read_u32(buf: &[u8], at: usize) -> u32 {
    // Callers have checked `buf.len() >= at + 4`.
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&buf[at..at + 4]);
    u32::from_le_bytes(bytes)
}

/// A length field as `usize`, refused when over `cap`.
fn checked_len(raw: u32, cap: usize) -> Result<usize, ProtoError> {
    let len = usize::try_from(raw).map_err(|_| ProtoError::MessageTooLong)?;
    if len > cap {
        return Err(ProtoError::MessageTooLong);
    }
    Ok(len)
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

/// Encodes a prompt frame, as the helper does. Refuses a message over the cap.
pub fn encode_prompt(frame: &PromptFrame) -> Result<Vec<u8>, ProtoError> {
    let msg = frame.message.as_bytes();
    if msg.len() > MAX_PROMPT_MESSAGE {
        return Err(ProtoError::MessageTooLong);
    }
    let mut out = Vec::with_capacity(CHILD_HEADER + msg.len());
    out.push(KIND_PROMPT);
    out.push(style_to_byte(frame.style));
    out.extend_from_slice(&frame.id.to_le_bytes());
    out.extend_from_slice(&(msg.len() as u32).to_le_bytes());
    out.extend_from_slice(msg);
    Ok(out)
}

/// Encodes a result frame, as the helper does. Refuses a message over the cap, and a success
/// that carries a failing PAM status.
pub fn encode_result(frame: &ResultFrame) -> Result<Vec<u8>, ProtoError> {
    let msg = frame.message.as_deref().unwrap_or("").as_bytes();
    if msg.len() > MAX_RESULT_MESSAGE {
        return Err(ProtoError::MessageTooLong);
    }
    if frame.ok && frame.pam_status != 0 {
        return Err(ProtoError::Inconsistent);
    }
    let mut out = Vec::with_capacity(CHILD_HEADER + msg.len());
    out.push(KIND_RESULT);
    out.push(u8::from(frame.ok));
    out.extend_from_slice(&frame.pam_status.to_le_bytes());
    out.extend_from_slice(&(msg.len() as u32).to_le_bytes());
    out.extend_from_slice(msg);
    Ok(out)
}

/// Encodes a response frame into a buffer sized up front, so the password is never copied
/// by a growing `Vec`. The result is itself a secret.
pub fn encode_response(frame: &ResponseFrame) -> Result<Secret, ProtoError> {
    let text = frame.text.as_ref().map_or(&[][..], Secret::expose);
    if text.len() > MAX_RESPONSE_TEXT {
        return Err(ProtoError::MessageTooLong);
    }
    let mut out = Secret::with_capacity(RESPONSE_HEADER + text.len());
    out.push_within_capacity(&frame.id.to_le_bytes());
    out.push_within_capacity(&(text.len() as u32).to_le_bytes());
    out.push_within_capacity(text);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Decoding one frame from a slice
// ---------------------------------------------------------------------------

/// Decodes one child frame from the start of `buf` and returns it with the bytes it used.
/// `Err(TooShort)` means the frame is not complete yet; any other error means it is invalid.
pub fn decode_child_frame(buf: &[u8]) -> Result<(ChildFrame, usize), ProtoError> {
    let Some(&kind) = buf.first() else {
        return Err(ProtoError::TooShort);
    };
    // Reject what can already be seen to be wrong before waiting for the rest.
    match kind {
        KIND_PROMPT | KIND_RESULT => {}
        _ => return Err(ProtoError::UnknownKind),
    }
    if let Some(&second) = buf.get(1) {
        if kind == KIND_PROMPT {
            style_from_byte(second)?;
        } else if second > 1 {
            return Err(ProtoError::BadFlag);
        }
    }
    if buf.len() < CHILD_HEADER {
        return Err(ProtoError::TooShort);
    }
    let cap = if kind == KIND_PROMPT {
        MAX_PROMPT_MESSAGE
    } else {
        MAX_RESULT_MESSAGE
    };
    let msg_len = checked_len(read_u32(buf, 6), cap)?;
    let total = CHILD_HEADER + msg_len;
    if buf.len() < total {
        return Err(ProtoError::TooShort);
    }
    // A prompt message is shown to the user, not handed to C, so a bad UTF-8 sequence is
    // replaced instead of failing the whole conversation.
    let message = String::from_utf8_lossy(&buf[CHILD_HEADER..total]).into_owned();
    let frame = if kind == KIND_PROMPT {
        ChildFrame::Prompt(PromptFrame {
            style: style_from_byte(buf[1])?,
            id: read_u32(buf, 2),
            message,
        })
    } else {
        let ok = buf[1] == 1;
        let pam_status = i32::from_le_bytes([buf[2], buf[3], buf[4], buf[5]]);
        if ok && pam_status != 0 {
            return Err(ProtoError::Inconsistent);
        }
        ChildFrame::Result(ResultFrame {
            ok,
            pam_status,
            message: (msg_len > 0).then_some(message),
        })
    };
    Ok((frame, total))
}

/// Decodes one response frame from the start of `buf` and returns it with the bytes it used.
/// The text is copied once into a buffer of exactly its size. `Err(TooShort)` means incomplete.
pub fn decode_response(buf: &[u8]) -> Result<(ResponseFrame, usize), ProtoError> {
    if buf.len() < RESPONSE_HEADER {
        return Err(ProtoError::TooShort);
    }
    let id = read_u32(buf, 0);
    let text_len = checked_len(read_u32(buf, 4), MAX_RESPONSE_TEXT)?;
    let total = RESPONSE_HEADER + text_len;
    if buf.len() < total {
        return Err(ProtoError::TooShort);
    }
    let text = if text_len > 0 {
        Some(Secret::from_bytes(&buf[RESPONSE_HEADER..total])?)
    } else {
        None
    };
    Ok((ResponseFrame { id, text }, total))
}

// ---------------------------------------------------------------------------
// Incremental decoding
// ---------------------------------------------------------------------------

/// Which decoder function a stream uses; keeps the two decoders on one implementation.
trait Frame: Sized {
    const MAX_FRAME: usize;
    fn decode(buf: &[u8]) -> Result<(Self, usize), ProtoError>;
}

impl Frame for ChildFrame {
    const MAX_FRAME: usize = CHILD_HEADER + MAX_PROMPT_MESSAGE;
    fn decode(buf: &[u8]) -> Result<(Self, usize), ProtoError> {
        decode_child_frame(buf)
    }
}

impl Frame for ResponseFrame {
    const MAX_FRAME: usize = RESPONSE_HEADER + MAX_RESPONSE_TEXT;
    fn decode(buf: &[u8]) -> Result<(Self, usize), ProtoError> {
        decode_response(buf)
    }
}

/// Bytes read from a pipe so far, with the frames that can already be cut from them.
struct Stream<F: Frame> {
    buf: Secret,
    failed: Option<ProtoError>,
    _frame: std::marker::PhantomData<F>,
}

impl<F: Frame> Stream<F> {
    fn new() -> Self {
        Self {
            // The largest valid frame, once: the buffer never grows after this.
            buf: Secret::with_capacity(F::MAX_FRAME),
            failed: None,
            _frame: std::marker::PhantomData,
        }
    }

    fn feed(&mut self, bytes: &[u8]) -> usize {
        if self.failed.is_some() {
            return 0;
        }
        self.buf.push_within_capacity(bytes)
    }

    fn next(&mut self) -> Result<Option<F>, ProtoError> {
        if let Some(err) = self.failed {
            return Err(err);
        }
        match F::decode(self.buf.expose()) {
            Ok((frame, used)) => {
                self.buf.consume_front(used);
                Ok(Some(frame))
            }
            Err(ProtoError::TooShort) => Ok(None),
            Err(err) => {
                self.failed = Some(err);
                self.buf.wipe();
                Err(err)
            }
        }
    }
}

/// Reads the helper's frames from a byte stream that may arrive in any sized pieces.
///
/// Feed what a read returned, then call [`next_frame`](Self::next_frame) until it gives `None`.
/// After an error every later call gives the same error.
pub struct ChildDecoder(Stream<ChildFrame>);

impl ChildDecoder {
    /// A decoder with an empty buffer.
    pub fn new() -> Self {
        Self(Stream::new())
    }

    /// Adds bytes and returns how many were taken. Fewer than given means the buffer is full:
    /// drain frames and feed the rest. Takes nothing once the stream has failed.
    pub fn feed(&mut self, bytes: &[u8]) -> usize {
        self.0.feed(bytes)
    }

    /// The next complete frame, `None` when more bytes are needed.
    pub fn next_frame(&mut self) -> Result<Option<ChildFrame>, ProtoError> {
        self.0.next()
    }
}

impl Default for ChildDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// The same for the response stream the helper reads. Its buffer is a [`Secret`].
pub struct ResponseDecoder(Stream<ResponseFrame>);

impl ResponseDecoder {
    /// A decoder with an empty buffer.
    pub fn new() -> Self {
        Self(Stream::new())
    }

    /// Adds bytes and returns how many were taken; see [`ChildDecoder::feed`].
    pub fn feed(&mut self, bytes: &[u8]) -> usize {
        self.0.feed(bytes)
    }

    /// The next complete frame, `None` when more bytes are needed.
    pub fn next_frame(&mut self) -> Result<Option<ResponseFrame>, ProtoError> {
        self.0.next()
    }
}

impl Default for ResponseDecoder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(style: AuthPromptStyle, id: u32, message: &str) -> PromptFrame {
        PromptFrame {
            style,
            id,
            message: message.into(),
        }
    }

    fn response(id: u32, text: Option<&str>) -> ResponseFrame {
        ResponseFrame {
            id,
            text: text.map(|t| Secret::from_bytes(t.as_bytes()).unwrap()),
        }
    }

    fn text_of(frame: &ResponseFrame) -> Option<&[u8]> {
        frame.text.as_ref().map(Secret::expose)
    }

    // --- The 10 tests ported from proto.zig, in file order. ---

    #[test]
    fn zig_encode_prompt_decode_child_frame_round_trip() {
        let bytes = encode_prompt(&prompt(AuthPromptStyle::EchoOff, 42, "Password:")).unwrap();
        let (frame, used) = decode_child_frame(&bytes).unwrap();
        let ChildFrame::Prompt(p) = frame else {
            panic!("not a prompt");
        };
        assert_eq!(p.style, AuthPromptStyle::EchoOff);
        assert_eq!(p.id, 42);
        assert_eq!(p.message, "Password:");
        assert_eq!(used, bytes.len());
    }

    #[test]
    fn zig_encode_result_decode_child_frame_round_trip_success_no_message() {
        let bytes = encode_result(&ResultFrame {
            ok: true,
            pam_status: 0,
            message: None,
        })
        .unwrap();
        let (frame, _) = decode_child_frame(&bytes).unwrap();
        let ChildFrame::Result(r) = frame else {
            panic!("not a result");
        };
        assert!(r.ok);
        assert_eq!(r.pam_status, 0);
        assert_eq!(r.message, None);
    }

    #[test]
    fn zig_encode_result_decode_child_frame_round_trip_failure_with_message() {
        let bytes = encode_result(&ResultFrame {
            ok: false,
            pam_status: 7,
            message: Some("Auth failed".into()),
        })
        .unwrap();
        let (frame, _) = decode_child_frame(&bytes).unwrap();
        let ChildFrame::Result(r) = frame else {
            panic!("not a result");
        };
        assert!(!r.ok);
        assert_eq!(r.pam_status, 7);
        assert_eq!(r.message.as_deref(), Some("Auth failed"));
    }

    #[test]
    fn zig_encode_response_decode_response_round_trip_with_text() {
        let bytes = encode_response(&response(7, Some("hunter2"))).unwrap();
        let (resp, used) = decode_response(bytes.expose()).unwrap();
        assert_eq!(resp.id, 7);
        assert_eq!(text_of(&resp), Some(&b"hunter2"[..]));
        assert_eq!(used, bytes.len());
    }

    #[test]
    fn zig_encode_response_decode_response_round_trip_null_response() {
        let bytes = encode_response(&response(3, None)).unwrap();
        let (resp, _) = decode_response(bytes.expose()).unwrap();
        assert_eq!(resp.id, 3);
        assert!(resp.text.is_none());
    }

    #[test]
    fn zig_decode_child_frame_unknown_kind_is_protocol_error() {
        assert_eq!(
            decode_child_frame(&[0xFF]).unwrap_err(),
            ProtoError::UnknownKind
        );
    }

    #[test]
    fn zig_decode_child_frame_truncated_buffer_is_too_short() {
        assert_eq!(
            decode_child_frame(&[0, 0, 0, 0, 0]).unwrap_err(),
            ProtoError::TooShort
        );
    }

    #[test]
    fn zig_decode_prompt_with_echo_on_style() {
        let bytes = encode_prompt(&prompt(AuthPromptStyle::EchoOn, 1, "Username:")).unwrap();
        let (ChildFrame::Prompt(p), _) = decode_child_frame(&bytes).unwrap() else {
            panic!("not a prompt");
        };
        assert_eq!(p.style, AuthPromptStyle::EchoOn);
        assert_eq!(p.message, "Username:");
    }

    #[test]
    fn zig_decode_info_error_prompt_styles() {
        for style in [AuthPromptStyle::ErrorMsg, AuthPromptStyle::TextInfo] {
            let bytes = encode_prompt(&prompt(style, 0, "msg")).unwrap();
            let (ChildFrame::Prompt(p), _) = decode_child_frame(&bytes).unwrap() else {
                panic!("not a prompt");
            };
            assert_eq!(p.style, style);
        }
    }

    #[test]
    fn zig_consecutive_frames_in_buffer() {
        let mut bytes = encode_prompt(&prompt(AuthPromptStyle::EchoOff, 0, "pw:")).unwrap();
        bytes.extend(
            encode_result(&ResultFrame {
                ok: true,
                pam_status: 0,
                message: None,
            })
            .unwrap(),
        );
        let (first, used) = decode_child_frame(&bytes).unwrap();
        assert!(matches!(first, ChildFrame::Prompt(_)));
        let (second, _) = decode_child_frame(&bytes[used..]).unwrap();
        assert!(matches!(second, ChildFrame::Result(_)));
    }

    // --- Refusals beyond zig. ---

    #[test]
    fn wrong_type_or_length_is_refused() {
        // Unknown style, bad ok byte, lengths over the caps, success with a failing status.
        let mut bad_style = encode_prompt(&prompt(AuthPromptStyle::EchoOff, 1, "x")).unwrap();
        bad_style[1] = 4;
        assert_eq!(
            decode_child_frame(&bad_style).unwrap_err(),
            ProtoError::UnknownStyle
        );

        let mut bad_flag = encode_result(&ResultFrame {
            ok: false,
            pam_status: 1,
            message: None,
        })
        .unwrap();
        bad_flag[1] = 2;
        assert_eq!(
            decode_child_frame(&bad_flag).unwrap_err(),
            ProtoError::BadFlag
        );

        let mut long_prompt = vec![0u8; CHILD_HEADER];
        long_prompt[6..10].copy_from_slice(&(MAX_PROMPT_MESSAGE as u32 + 1).to_le_bytes());
        assert_eq!(
            decode_child_frame(&long_prompt).unwrap_err(),
            ProtoError::MessageTooLong
        );

        let mut long_result = vec![0u8; CHILD_HEADER];
        long_result[0] = KIND_RESULT;
        long_result[6..10].copy_from_slice(&(MAX_RESULT_MESSAGE as u32 + 1).to_le_bytes());
        assert_eq!(
            decode_child_frame(&long_result).unwrap_err(),
            ProtoError::MessageTooLong
        );

        let mut lie = vec![KIND_RESULT, 1, 5, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            decode_child_frame(&lie).unwrap_err(),
            ProtoError::Inconsistent
        );
        lie[2] = 0;
        assert!(decode_child_frame(&lie).is_ok());

        let mut long_response = vec![0u8; RESPONSE_HEADER];
        long_response[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            decode_response(&long_response).unwrap_err(),
            ProtoError::MessageTooLong
        );
    }

    #[test]
    fn a_length_over_the_cap_is_refused_without_waiting_for_the_bytes() {
        // Header only: a decoder that waited for `u32::MAX` bytes would stall and a naive one
        // would allocate them.
        let mut dec = ResponseDecoder::new();
        let mut header = vec![0u8; RESPONSE_HEADER];
        header[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        dec.feed(&header);
        assert_eq!(dec.next_frame().unwrap_err(), ProtoError::MessageTooLong);
    }

    #[test]
    fn encoders_refuse_over_cap_and_inconsistent_frames() {
        let long = "a".repeat(MAX_PROMPT_MESSAGE + 1);
        assert_eq!(
            encode_prompt(&prompt(AuthPromptStyle::TextInfo, 0, &long)).unwrap_err(),
            ProtoError::MessageTooLong
        );
        assert_eq!(
            encode_result(&ResultFrame {
                ok: false,
                pam_status: 1,
                message: Some("a".repeat(MAX_RESULT_MESSAGE + 1)),
            })
            .unwrap_err(),
            ProtoError::MessageTooLong
        );
        assert_eq!(
            encode_result(&ResultFrame {
                ok: true,
                pam_status: 9,
                message: None,
            })
            .unwrap_err(),
            ProtoError::Inconsistent
        );
        let secret = Secret::from_bytes(&vec![b'a'; MAX_RESPONSE_TEXT + 1]).unwrap();
        assert_eq!(
            encode_response(&ResponseFrame {
                id: 0,
                text: Some(secret)
            })
            .unwrap_err(),
            ProtoError::MessageTooLong
        );
    }

    #[test]
    fn embedded_nul_in_a_response_is_refused_on_both_sides() {
        assert_eq!(
            Secret::from_bytes(b"pass\0word").unwrap_err(),
            ProtoError::EmbeddedNul
        );
        assert_eq!(
            Secret::from_string("pass\0word".into()).unwrap_err(),
            ProtoError::EmbeddedNul
        );

        // A hand-made frame, as a hostile peer would send it.
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&3u32.to_le_bytes());
        raw.extend_from_slice(b"a\0b");
        assert_eq!(decode_response(&raw).unwrap_err(), ProtoError::EmbeddedNul);
        let mut dec = ResponseDecoder::new();
        dec.feed(&raw);
        assert_eq!(dec.next_frame().unwrap_err(), ProtoError::EmbeddedNul);
        assert_eq!(dec.next_frame().unwrap_err(), ProtoError::EmbeddedNul);
    }

    // --- Incremental decoding. ---

    #[test]
    fn child_frames_arrive_one_byte_at_a_time() {
        let mut stream = encode_prompt(&prompt(AuthPromptStyle::EchoOff, 5, "Password:")).unwrap();
        stream.extend(
            encode_result(&ResultFrame {
                ok: false,
                pam_status: 7,
                message: Some("nope".into()),
            })
            .unwrap(),
        );
        let mut dec = ChildDecoder::new();
        let mut got = Vec::new();
        for byte in &stream {
            assert_eq!(dec.feed(std::slice::from_ref(byte)), 1);
            while let Some(frame) = dec.next_frame().unwrap() {
                got.push(frame);
            }
        }
        assert_eq!(got.len(), 2);
        assert!(matches!(&got[0], ChildFrame::Prompt(p) if p.id == 5));
        assert!(matches!(&got[1], ChildFrame::Result(r) if !r.ok));
    }

    #[test]
    fn a_partial_frame_is_not_a_frame() {
        let bytes = encode_prompt(&prompt(AuthPromptStyle::EchoOn, 1, "Username:")).unwrap();
        for cut in 0..bytes.len() {
            let mut dec = ChildDecoder::new();
            dec.feed(&bytes[..cut]);
            assert_eq!(dec.next_frame().unwrap(), None, "cut at {cut}");
        }
    }

    #[test]
    fn a_full_buffer_is_drained_before_more_is_taken() {
        // Many small frames in one big read: feed takes what fits and the caller loops.
        let one = encode_prompt(&prompt(AuthPromptStyle::TextInfo, 0, "info")).unwrap();
        let count = 3 * ChildFrame::MAX_FRAME / one.len();
        let stream: Vec<u8> = one
            .iter()
            .copied()
            .cycle()
            .take(one.len() * count)
            .collect();
        let mut dec = ChildDecoder::new();
        let mut rest = &stream[..];
        let mut frames = 0;
        while !rest.is_empty() {
            let taken = dec.feed(rest);
            assert!(taken > 0, "stalled with a frame pending");
            rest = &rest[taken..];
            while dec.next_frame().unwrap().is_some() {
                frames += 1;
            }
        }
        assert_eq!(frames, count);
    }

    #[test]
    fn a_failed_stream_stays_failed() {
        let mut dec = ChildDecoder::new();
        dec.feed(&[0xEE]);
        assert_eq!(dec.next_frame().unwrap_err(), ProtoError::UnknownKind);
        // A good frame after the bad byte is not trusted: the stream is out of step.
        let good = encode_prompt(&prompt(AuthPromptStyle::EchoOff, 0, "pw:")).unwrap();
        assert_eq!(dec.feed(&good), 0);
        assert_eq!(dec.next_frame().unwrap_err(), ProtoError::UnknownKind);
    }

    #[test]
    fn response_decoder_handles_split_and_back_to_back_frames() {
        let mut stream = encode_response(&response(1, Some("one")))
            .unwrap()
            .expose()
            .to_vec();
        stream.extend_from_slice(encode_response(&response(2, None)).unwrap().expose());
        for split in 0..=stream.len() {
            let mut dec = ResponseDecoder::new();
            let mut got = Vec::new();
            for chunk in [&stream[..split], &stream[split..]] {
                assert_eq!(dec.feed(chunk), chunk.len());
                while let Some(f) = dec.next_frame().unwrap() {
                    got.push(f);
                }
            }
            assert_eq!(got.len(), 2, "split {split}");
            assert_eq!(got[0].id, 1);
            assert_eq!(text_of(&got[0]), Some(&b"one"[..]));
            assert_eq!(got[1].id, 2);
            assert!(got[1].text.is_none());
        }
    }

    // --- Never panic. ---

    /// xorshift64*: enough variety for a deterministic stress input, no dependency.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    fn drain_child(dec: &mut ChildDecoder) {
        while let Ok(Some(_)) = dec.next_frame() {}
    }

    fn drain_response(dec: &mut ResponseDecoder) {
        while let Ok(Some(_)) = dec.next_frame() {}
    }

    #[test]
    fn no_input_makes_the_codec_panic() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let valid_child = [
            encode_prompt(&prompt(AuthPromptStyle::EchoOff, 9, "Password:")).unwrap(),
            encode_result(&ResultFrame {
                ok: false,
                pam_status: -3,
                message: Some("failed".into()),
            })
            .unwrap(),
        ];
        let valid_response = [
            encode_response(&response(9, Some("hunter2"))).unwrap(),
            encode_response(&response(1, None)).unwrap(),
        ];

        // Pure noise, in random chunks, through the one-shot and the incremental decoders.
        for _ in 0..3000 {
            let len = rng.below(300);
            let noise: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            let _ = decode_child_frame(&noise);
            let _ = decode_response(&noise);
            let mut child = ChildDecoder::new();
            let mut resp = ResponseDecoder::new();
            let mut rest = &noise[..];
            while !rest.is_empty() {
                let chunk = 1 + rng.below(rest.len());
                child.feed(&rest[..chunk]);
                resp.feed(&rest[..chunk]);
                drain_child(&mut child);
                drain_response(&mut resp);
                rest = &rest[chunk..];
            }
        }

        // Noise that starts like a frame, so the length and cap checks are reached.
        for _ in 0..3000 {
            let mut bytes: Vec<u8> = (0..CHILD_HEADER + rng.below(40))
                .map(|_| rng.next() as u8)
                .collect();
            bytes[0] = (rng.below(3)) as u8;
            bytes[1] = rng.below(5) as u8;
            let _ = decode_child_frame(&bytes);
            let _ = decode_response(&bytes);
        }

        // Every prefix and single-byte corruption of valid frames.
        for frame in &valid_child {
            for cut in 0..=frame.len() {
                let _ = decode_child_frame(&frame[..cut]);
            }
            for _ in 0..500 {
                let mut copy = frame.clone();
                let at = rng.below(copy.len());
                copy[at] = rng.next() as u8;
                let _ = decode_child_frame(&copy);
                let mut dec = ChildDecoder::new();
                dec.feed(&copy);
                drain_child(&mut dec);
            }
        }
        for frame in &valid_response {
            let frame = frame.expose();
            for cut in 0..=frame.len() {
                let _ = decode_response(&frame[..cut]);
            }
            for _ in 0..500 {
                let mut copy = frame.to_vec();
                let at = rng.below(copy.len());
                copy[at] = rng.next() as u8;
                let _ = decode_response(&copy);
                let mut dec = ResponseDecoder::new();
                dec.feed(&copy);
                drain_response(&mut dec);
            }
        }

        // Empty input and a frame of every length from 0 to the cap.
        assert_eq!(decode_child_frame(&[]).unwrap_err(), ProtoError::TooShort);
        assert_eq!(decode_response(&[]).unwrap_err(), ProtoError::TooShort);
        for n in 0..=MAX_RESULT_MESSAGE + 2 {
            let text = "x".repeat(n);
            let _ = encode_result(&ResultFrame {
                ok: false,
                pam_status: 1,
                message: Some(text),
            })
            .map(|b| decode_child_frame(&b));
        }
    }

    // --- Secret handling. ---

    #[test]
    fn secret_debug_is_redacted_and_errors_carry_no_text() {
        let secret = Secret::from_bytes(b"hunter2").unwrap();
        let frame = ResponseFrame {
            id: 4,
            text: Some(Secret::from_bytes(b"hunter2").unwrap()),
        };
        let shown = format!("{secret:?} {secret:#?} {frame:?} {frame:#?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("<redacted>"));

        let mut raw = Vec::new();
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&7u32.to_le_bytes());
        raw.extend_from_slice(b"hunt\0r2");
        let err = decode_response(&raw).unwrap_err();
        let shown = format!("{err} {err:?}");
        assert!(!shown.contains("hunt"), "{shown}");
    }

    #[test]
    fn secret_wipes_the_whole_allocation() {
        // Exact sizing: the encoded frame owns no spare room for a copy to sit in.
        let frame = encode_response(&response(1, Some("hunter2"))).unwrap();
        assert_eq!(frame.buf.capacity(), RESPONSE_HEADER + 7);

        // Wipe through the same path Drop uses, then look at the memory that is still ours.
        let mut secret = Secret::from_bytes(b"hunter2 and more").unwrap();
        let ptr = secret.buf.as_ptr();
        let cap = secret.buf.capacity();
        secret.wipe();
        assert!(secret.is_empty());
        // SAFETY: the allocation is alive (the `Secret` is not dropped yet) and `wipe` wrote
        // every one of its `cap` bytes.
        let after = unsafe { std::slice::from_raw_parts(ptr, cap) };
        assert!(after.iter().all(|&b| b == 0), "{after:?}");

        assert!(std::mem::needs_drop::<Secret>());
    }

    #[test]
    fn consuming_a_frame_wipes_what_was_left_in_the_buffer() {
        let mut dec = ResponseDecoder::new();
        let bytes = encode_response(&response(1, Some("hunter2"))).unwrap();
        dec.feed(bytes.expose());
        let ptr = dec.0.buf.buf.as_ptr();
        let fed = bytes.len();
        assert!(dec.next_frame().unwrap().is_some());
        // SAFETY: the decoder's buffer is alive and its first `fed` bytes were written by `feed`.
        let after = unsafe { std::slice::from_raw_parts(ptr, fed) };
        assert!(
            !after.windows(7).any(|w| w == b"hunter2"),
            "password left in the buffer"
        );
    }

    #[test]
    fn secret_cannot_grow_past_its_size() {
        let mut secret = Secret::with_capacity(4);
        let before = secret.buf.as_ptr();
        assert_eq!(secret.push_within_capacity(b"abcdefgh"), 4);
        assert_eq!(secret.push_within_capacity(b"x"), 0);
        assert_eq!(secret.buf.as_ptr(), before, "buffer moved");
        assert_eq!(secret.expose(), b"abcd");
    }
}
