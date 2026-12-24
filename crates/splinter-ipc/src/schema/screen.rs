//! Built-in `screen.*` channel payload types.
//!
//! `screen.captured` and `.capture_failed` are **ephemeral**: they report the end of one capture
//! and carry the `request_id` that `screen.capture` returned. A cached copy would hand a late
//! subscriber somebody else's finished capture, and ids start over when the service restarts, so
//! a stale id could be mistaken for a fresh one.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, ephemeral};

pub(super) const EVENTS: &[EventSpec] = &[
    ephemeral::<ScreenCaptured>("screen.captured"),
    ephemeral::<ScreenCaptureFailed>("screen.capture_failed"),
];

pub(super) const COMMANDS: &[CommandSpec] =
    &[command::<ScreenCaptureArgs, ScreenCaptureReply>("screen.capture")];

/// A capture finished, published on `screen.captured`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ScreenCaptured {
    /// The `request_id` from the `screen.capture` reply.
    pub request_id: u32,
    /// Where the PNG was written.
    pub path: String,
}

/// A capture failed after it started, published on `screen.capture_failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ScreenCaptureFailed {
    /// The `request_id` from the `screen.capture` reply.
    pub request_id: u32,
    /// Why it failed, for people to read.
    pub reason: String,
}

/// Part of an output, in logical pixels from the output's top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ScreenRegion {
    /// Distance from the left edge of the output.
    pub x: u32,
    /// Distance from the top edge of the output.
    pub y: u32,
    /// Width of the region.
    pub width: u32,
    /// Height of the region.
    pub height: u32,
}

/// Arguments for `screen.capture`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct ScreenCaptureArgs {
    /// Output to capture, by `id` from `shell.monitors`. The service picks the first when absent.
    #[serde(default)]
    pub monitor_id: Option<u32>,
    /// Part of the output to capture. The whole output when absent.
    #[serde(default)]
    pub region: Option<ScreenRegion>,
    /// Whether to draw the pointer into the image. Off when absent.
    #[serde(default)]
    pub cursor: Option<bool>,
    /// File to write. The service picks a location when absent.
    #[serde(default)]
    pub path: Option<String>,
}

/// Reply for `screen.capture`. The image is not ready yet: wait for `screen.captured` or
/// `screen.capture_failed` with the same `request_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct ScreenCaptureReply {
    /// Whether the capture started.
    pub ok: bool,
    /// Identifier to match the later event with. Present when `ok` is `true`.
    #[serde(default)]
    pub request_id: Option<u32>,
    /// Why the capture did not start.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{is_ephemeral, validate_command, validate_event, validate_reply};

    #[test]
    fn capture_results_are_ephemeral_and_validate() {
        assert!(is_ephemeral("screen.captured"));
        assert!(is_ephemeral("screen.capture_failed"));
        assert!(
            validate_event(
                "screen.captured",
                &json!({ "request_id": 1, "path": "/tmp/a.png" })
            )
            .is_ok()
        );
        assert!(
            validate_event(
                "screen.capture_failed",
                &json!({ "request_id": 1, "reason": "the output is gone" })
            )
            .is_ok()
        );
        for (channel, bad) in [
            ("screen.captured", json!({ "request_id": 1 })),
            ("screen.captured", json!({ "request_id": "1", "path": "/x" })),
            ("screen.capture_failed", json!({})),
            ("screen.capture_failed", json!({ "request_id": 1 })),
        ] {
            assert_eq!(
                validate_event(channel, &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn capture_command_validates() {
        for good in [
            json!({}),
            json!({ "monitor_id": 1, "cursor": true, "path": "/tmp/a.png" }),
            json!({ "region": { "x": 0, "y": 40, "width": 300, "height": 200 } }),
            json!({ "monitor_id": null, "cursor": null, "path": null }),
        ] {
            assert!(validate_command("screen.capture", &good).is_ok());
        }
        for bad in [json!({ "monitor_id": "eDP-1" }), json!({ "cursor": 1 }), json!({ "x": 1 }), json!({ "region": { "x": -1, "y": 0, "width": 1, "height": 1 } })] {
            assert_eq!(
                validate_command("screen.capture", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
        assert!(validate_reply("screen.capture", &json!({ "ok": true, "request_id": 4 })).is_ok());
        assert!(validate_reply("screen.capture", &json!({ "ok": false, "error": "x" })).is_ok());
        assert!(validate_reply("screen.capture", &json!({ "ok": true, "request_id": -1 })).is_err());
    }
}
