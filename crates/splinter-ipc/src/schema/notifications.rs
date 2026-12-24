//! Built-in `notifications.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, ephemeral, event};

pub(super) const EVENTS: &[EventSpec] = &[
    ephemeral::<NotificationPosted>("notifications.posted"),
    ephemeral::<NotificationClosed>("notifications.closed"),
    event::<NotificationDnd>("notifications.dnd"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<NotificationInvokeArgs, NotificationCommandReply>("notifications.invoke"),
    command::<NotificationCloseArgs, NotificationCommandReply>("notifications.close"),
    command::<NotificationSetDndArgs, NotificationCommandReply>("notifications.set_dnd"),
    command::<NotificationClearArgs, NotificationCommandReply>("notifications.clear"),
];

/// Interactive action button on a desktop notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationAction {
    /// Action identifier returned to the sender on invocation.
    pub key: String,
    /// Human-readable button label.
    pub label: String,
}

/// Image attachment metadata for a desktop notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NotificationImage {
    /// Image source kind (for example `"path"` or `"named_icon"`).
    pub kind: String,
    /// Image path or encoded value.
    pub value: String,
    /// Image width in pixels, if known.
    #[serde(default)]
    pub width: Option<i64>,
    /// Image height in pixels, if known.
    #[serde(default)]
    pub height: Option<i64>,
    /// Byte stride between image rows, if known.
    #[serde(default)]
    pub rowstride: Option<i64>,
    /// Whether the image data includes an alpha channel, if known.
    #[serde(default)]
    pub has_alpha: Option<bool>,
}

/// Desktop notification published on `notifications.posted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NotificationPosted {
    /// Server-assigned notification identifier.
    pub id: u32,
    /// Name of the sending application.
    pub app_name: String,
    /// Icon name or path for the sending application.
    pub app_icon: String,
    /// Short notification summary.
    pub summary: String,
    /// Notification body text.
    pub body: String,
    /// Available action buttons.
    pub actions: Vec<NotificationAction>,
    /// Optional attached image.
    #[serde(default)]
    pub image: Option<NotificationImage>,
    /// Expiration timeout in milliseconds (`-1` for server default, `0` for never).
    pub expire_timeout_ms: i64,
}

/// Notification dismissal event published on `notifications.closed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationClosed {
    /// Identifier of the closed notification.
    pub id: u32,
    /// Close reason: `"expired"`, `"dismissed"`, `"closed"` or `"undefined"`.
    pub reason: String,
}

/// Arguments for `notifications.invoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationInvokeArgs {
    /// Target notification identifier.
    pub id: u32,
    /// Action key to invoke.
    pub action: String,
}

/// Arguments for `notifications.close`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationCloseArgs {
    /// Target notification identifier.
    pub id: u32,
}

/// Do-not-disturb flag published on `notifications.dnd`.
///
/// The service only keeps the flag. It does not hold back `notifications.posted`; the shell
/// decides what to show while it is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationDnd {
    /// Whether do not disturb is on.
    pub enabled: bool,
}

/// Arguments for `notifications.set_dnd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationSetDndArgs {
    /// The new value of the flag.
    pub enabled: bool,
}

/// Arguments for `notifications.clear`: none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NotificationClearArgs {}

/// Reply for `notifications.invoke`, `.close`, `.set_dnd` and `.clear`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NotificationCommandReply {
    /// Whether the notification command succeeded.
    pub ok: bool,
    /// Error message when `ok` is `false`.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn notifications_posted_validates_and_rejects_invalid() {
        let minimal = json!({
            "id": 1,
            "app_name": "notify-send",
            "app_icon": "dialog-information",
            "summary": "Hello",
            "body": "World",
            "actions": [],
            "expire_timeout_ms": -1
        });
        assert!(validate_event("notifications.posted", &minimal).is_ok());

        let with_image_and_actions = json!({
            "id": 2,
            "app_name": "chat",
            "app_icon": "/usr/share/icons/chat.png",
            "summary": "New message",
            "body": "Hi there",
            "actions": [{ "key": "reply", "label": "Reply" }],
            "image": {
                "kind": "path",
                "value": "/tmp/avatar.png",
                "width": 64,
                "height": 64,
                "rowstride": null,
                "has_alpha": true
            },
            "expire_timeout_ms": 5000
        });
        assert!(validate_event("notifications.posted", &with_image_and_actions).is_ok());

        let camel_case = json!({
            "id": 1,
            "appName": "notify-send",
            "appIcon": "dialog-information",
            "summary": "Hello",
            "body": "World",
            "actions": [],
            "expireTimeoutMs": -1
        });
        assert_eq!(
            validate_event("notifications.posted", &camel_case)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn notifications_closed_validates_and_rejects_invalid() {
        assert!(validate_event("notifications.closed", &json!({ "id": 1, "reason": "expired" })).is_ok());

        assert_eq!(
            validate_event("notifications.closed", &json!({ "id": 1 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn notifications_commands_validate_args_and_replies() {
        assert!(
            validate_command(
                "notifications.invoke",
                &json!({ "id": 1, "action": "reply" })
            )
            .is_ok()
        );
        assert_eq!(
            validate_command(
                "notifications.invoke",
                &json!({ "id": 1, "action": "reply", "extra": false })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        assert!(validate_command("notifications.close", &json!({ "id": 1 })).is_ok());
        assert_eq!(
            validate_command("notifications.close", &json!({ "id": "one" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        for cmd in [
            "notifications.invoke",
            "notifications.close",
            "notifications.set_dnd",
            "notifications.clear",
        ] {
            for reply in [
                json!({ "ok": true }),
                json!({ "ok": true, "error": null }),
                json!({ "ok": false, "error": "not found" }),
            ] {
                assert!(validate_reply(cmd, &reply).is_ok());
            }
            assert_eq!(
                validate_reply(cmd, &json!({ "ok": "true" }))
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn notifications_dnd_validates_and_rejects_invalid() {
        assert!(validate_event("notifications.dnd", &json!({ "enabled": true })).is_ok());
        for bad in [
            json!({}),
            json!({ "enabled": "yes" }),
            json!({ "enabled": true, "extra": 1 }),
        ] {
            assert_eq!(
                validate_event("notifications.dnd", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
        assert!(!crate::schema::is_ephemeral("notifications.dnd"));
    }

    #[test]
    fn dnd_and_clear_commands_validate_args() {
        assert!(validate_command("notifications.set_dnd", &json!({ "enabled": false })).is_ok());
        for bad in [json!({}), json!({ "enabled": 1 }), json!({ "enabled": true, "x": 0 })] {
            assert_eq!(
                validate_command("notifications.set_dnd", &bad)
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
        }
        assert!(validate_command("notifications.clear", &json!({})).is_ok());
        assert_eq!(
            validate_command("notifications.clear", &json!({ "id": 1 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
