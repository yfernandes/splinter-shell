//! Built-in `image.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, ephemeral};

pub(super) const EVENTS: &[EventSpec] = &[ephemeral::<ImageReadyEvent>("image.ready")];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<ImageCacheArgs, ImageCacheReply>("image.cache"),
    command::<ImageCacheArgs, ImageCachePathForReply>("image.cache_path_for"),
];

/// Notification published on `image.ready` when a cached image is ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ImageReadyEvent {
    /// Source image path.
    pub path: String,
    /// Path to the generated cached image file.
    pub cache_path: String,
    /// Target width in pixels.
    pub width: i64,
    /// Target height in pixels.
    pub height: i64,
}

/// Arguments for `image.cache` and `image.cache_path_for`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ImageCacheArgs {
    /// Source image path.
    pub path: String,
    /// Target width in pixels.
    pub width: i64,
    /// Target height in pixels.
    pub height: i64,
    /// Resize fill mode (for example `"cover"` or `"contain"`).
    pub fill_mode: String,
}

/// Reply for `image.cache`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ImageCacheReply {
    /// Whether the image resize job was queued.
    pub queued: bool,
}

/// Reply for `image.cache_path_for`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct ImageCachePathForReply {
    /// Cached file path if already present.
    #[serde(default)]
    pub cache_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn image_ready_event_validates_and_rejects_bad_shapes() {
        assert!(
            validate_event(
                "image.ready",
                &json!({
                    "path": "/home/user/pic.png",
                    "cache_path": "/home/user/.cache/pic.png",
                    "width": 256,
                    "height": 256
                })
            )
            .is_ok()
        );

        // camelCase field name (`cachePath`) is rejected.
        assert_eq!(
            validate_event(
                "image.ready",
                &json!({
                    "path": "/home/user/pic.png",
                    "cachePath": "/home/user/.cache/pic.png",
                    "width": 256,
                    "height": 256
                })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn image_cache_command_and_reply_validate() {
        assert!(
            validate_command(
                "image.cache",
                &json!({
                    "path": "/home/user/pic.png",
                    "width": 128,
                    "height": 128,
                    "fill_mode": "cover"
                })
            )
            .is_ok()
        );

        // Missing required field (`fill_mode`).
        assert_eq!(
            validate_command(
                "image.cache",
                &json!({
                    "path": "/home/user/pic.png",
                    "width": 128,
                    "height": 128
                })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        assert!(validate_reply("image.cache", &json!({ "queued": true })).is_ok());
        assert_eq!(
            validate_reply("image.cache", &json!({ "queued": 1 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn image_cache_path_for_command_and_reply_validate_and_reject_camel_case_channel() {
        assert!(
            validate_command(
                "image.cache_path_for",
                &json!({
                    "path": "/home/user/pic.png",
                    "width": 64,
                    "height": 64,
                    "fill_mode": "contain"
                })
            )
            .is_ok()
        );

        // Unknown field.
        assert_eq!(
            validate_command(
                "image.cache_path_for",
                &json!({
                    "path": "/home/user/pic.png",
                    "width": 64,
                    "height": 64,
                    "fill_mode": "contain",
                    "extra": true
                })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        for reply in [
            json!({}),
            json!({ "cache_path": null }),
            json!({ "cache_path": "/home/user/.cache/pic.png" }),
        ] {
            assert!(validate_reply("image.cache_path_for", &reply).is_ok());
        }

        // Wrong type for `cache_path`.
        assert_eq!(
            validate_reply("image.cache_path_for", &json!({ "cache_path": 123 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        // Old camelCase channel name is unknown.
        assert_eq!(
            validate_command(
                "image.cachePathFor",
                &json!({
                    "path": "/home/user/pic.png",
                    "width": 64,
                    "height": 64,
                    "fill_mode": "contain"
                })
            )
            .unwrap_err()
            .code,
            ErrorCode::UnknownCommand
        );
    }
}
