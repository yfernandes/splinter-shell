//! Overwriting secrets that pass through the bus.
//!
//! A password arrives as JSON (`auth.respond` and its siblings), so for a moment it sits in the
//! same buffers as every other message. These helpers wipe such a buffer once it was used. They
//! only reach the buffer they are given: a copy made by a reallocation or by serde's scratch
//! space is out of reach.

use std::sync::atomic::{Ordering, compiler_fence};

use serde_json::Value;

use crate::schema;

/// Zeroes `bytes` with writes the compiler may not drop, unlike a plain `fill(0)` right before a
/// free.
pub fn wipe_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: `byte` is a valid, exclusive reference.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Zeroes and empties `text`.
pub fn wipe_string(text: &mut String) {
    let mut bytes = std::mem::take(text).into_bytes();
    wipe_bytes(&mut bytes);
}

/// Wipes every string in `value`, nested ones included, and leaves `null`. Object keys stay as
/// they are.
pub fn wipe_value(value: &mut Value) {
    match value {
        Value::String(text) => wipe_string(text),
        Value::Array(items) => items.iter_mut().for_each(wipe_value),
        Value::Object(fields) => fields.values_mut().for_each(wipe_value),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    *value = Value::Null;
}

/// An envelope's payload, wiped when dropped unless it is known to hold no secret.
pub(crate) struct Payload {
    value: Value,
    secret: bool,
}

impl Payload {
    /// `channel` is where it was sent. A missing or misspelt one may have been meant for a
    /// command with a secret.
    pub fn new(value: Value, channel: Option<&str>) -> Self {
        let harmless =
            |channel| schema::is_known_channel(channel) && !schema::is_secret_command(channel);
        Self {
            value,
            secret: !channel.is_some_and(harmless),
        }
    }

    pub fn get(&self) -> &Value {
        &self.value
    }

    /// Hands the value over. The caller is responsible for it from then on.
    pub fn take(mut self) -> Value {
        self.value.take()
    }
}

impl Drop for Payload {
    fn drop(&mut self) {
        if self.secret {
            wipe_value(&mut self.value);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn bytes_are_zeroed() {
        let mut bytes = *b"hunter2";
        wipe_bytes(&mut bytes);
        assert_eq!(bytes, [0; 7]);
    }

    #[test]
    fn only_a_harmless_channel_keeps_its_payload() {
        let secret = |channel| Payload::new(json!(1), channel).secret;
        assert!(secret(Some("auth.respond")));
        assert!(secret(Some("auth.respnod")));
        assert!(secret(None));
        assert!(!secret(Some("auth.cancel")));
    }

    #[test]
    fn values_are_wiped_whatever_their_shape() {
        for mut value in [
            json!("hunter2"),
            json!({ "response": "hunter2", "nested": [{ "x": "hunter2" }], "n": 1 }),
            json!(null),
        ] {
            wipe_value(&mut value);
            assert_eq!(value, Value::Null);
        }
    }
}
