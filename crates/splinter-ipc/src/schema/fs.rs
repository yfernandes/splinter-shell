//! Built-in `fs.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, ephemeral};

pub(super) const EVENTS: &[EventSpec] = &[ephemeral::<FsChangedEvent>("fs.changed")];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<FsListArgs, FsListReply>("fs.list"),
    command::<FsWatchArgs, OkReply>("fs.watch"),
    command::<FsWatchArgs, OkReply>("fs.unwatch"),
];

/// Filesystem change notification published on `fs.changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FsChangedEvent {
    /// Path of the watched file or directory that changed.
    pub path: String,
}

/// Arguments for `fs.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct FsListArgs {
    /// Directory path to list.
    pub path: String,
    /// Whether to walk subdirectories recursively.
    #[serde(default)]
    pub recursive: Option<bool>,
    /// Optional filename or pattern filter.
    #[serde(default)]
    pub filter: Option<String>,
}

/// Single directory entry returned by `fs.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct FsEntry {
    /// Full filesystem path of the entry.
    pub path: String,
    /// Base file or directory name.
    pub name: String,
    /// Whether the entry is a directory.
    pub is_dir: bool,
    /// Whether the entry is a recognized image file.
    pub is_image: bool,
    /// File size in bytes.
    pub size: i64,
    /// Path relative to the listed root directory.
    pub relative_path: String,
    /// Optional detected MIME type.
    #[serde(default)]
    pub mime_type: Option<String>,
}

/// Reply for `fs.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FsListReply {
    /// Matching entries in the listed directory.
    pub entries: Vec<FsEntry>,
}

/// Arguments for `fs.watch` and `fs.unwatch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FsWatchArgs {
    /// Filesystem path to watch or unwatch.
    pub path: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn fs_changed_event_validates_and_rejects_bad_shapes() {
        assert!(validate_event("fs.changed", &json!({ "path": "/tmp/wallpapers" })).is_ok());

        // Missing required field (`path`).
        assert_eq!(
            validate_event("fs.changed", &json!({})).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn fs_list_command_and_reply_validate() {
        for payload in [
            json!({ "path": "/home/user/Pictures" }),
            json!({ "path": "/home/user/Pictures", "recursive": null, "filter": null }),
            json!({ "path": "/home/user/Pictures", "recursive": true, "filter": "images" }),
        ] {
            assert!(validate_command("fs.list", &payload).is_ok());
        }

        // Wrong type for `recursive`.
        assert_eq!(
            validate_command("fs.list", &json!({ "path": "/tmp", "recursive": "yes" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        let valid_reply = json!({
            "entries": [
                {
                    "path": "/tmp/a.png",
                    "name": "a.png",
                    "is_dir": false,
                    "is_image": true,
                    "size": 1024,
                    "relative_path": "a.png",
                    "mime_type": "image/png"
                },
                {
                    "path": "/tmp/sub",
                    "name": "sub",
                    "is_dir": true,
                    "is_image": false,
                    "size": 0,
                    "relative_path": "sub",
                    "mime_type": null
                },
                {
                    "path": "/tmp/notes.txt",
                    "name": "notes.txt",
                    "is_dir": false,
                    "is_image": false,
                    "size": 12,
                    "relative_path": "notes.txt"
                }
            ]
        });
        assert!(validate_reply("fs.list", &valid_reply).is_ok());

        // camelCase field name (`isDir`) is rejected.
        let camel_reply = json!({
            "entries": [{
                "path": "/tmp/a.png",
                "name": "a.png",
                "isDir": false,
                "is_image": true,
                "size": 1024,
                "relative_path": "a.png"
            }]
        });
        assert_eq!(
            validate_reply("fs.list", &camel_reply).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn fs_watch_and_unwatch_validate() {
        assert!(validate_command("fs.watch", &json!({ "path": "/tmp/dir" })).is_ok());
        // Unknown field.
        assert_eq!(
            validate_command("fs.watch", &json!({ "path": "/tmp/dir", "recursive": true }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("fs.watch", &json!({ "ok": true })).is_ok());

        assert!(validate_command("fs.unwatch", &json!({ "path": "/tmp/dir" })).is_ok());
        // Missing required field (`path`).
        assert_eq!(
            validate_command("fs.unwatch", &json!({})).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("fs.unwatch", &json!({ "ok": false })).is_ok());
    }
}
