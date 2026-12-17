//! Built-in `tray.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<TrayItemList>("tray.items"),
    event::<TrayMenu>("tray.menu"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<TrayActivateArgs, TrayCommandReply>("tray.activate"),
    command::<TrayMenuOpenArgs, TrayCommandReply>("tray.menu.open"),
    command::<TrayMenuClickArgs, TrayCommandReply>("tray.menu.click"),
];

/// Icon metadata for a StatusNotifierItem tray entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct TrayIcon {
    /// Icon source kind (for example `"named_icon"` or `"pixmap"`).
    pub kind: String,
    /// Icon name, path, or encoded data.
    pub value: String,
    /// Icon width in pixels, if known.
    #[serde(default)]
    pub width: Option<i64>,
    /// Icon height in pixels, if known.
    #[serde(default)]
    pub height: Option<i64>,
}

/// StatusNotifierItem entry in the system tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct TrayItem {
    /// Stable tray item identifier.
    pub id: String,
    /// D-Bus connection name owning the item.
    pub bus_name: String,
    /// D-Bus object path of the StatusNotifierItem.
    pub object_path: String,
    /// Optional human-readable item title.
    #[serde(default)]
    pub title: Option<String>,
    /// Optional item status reported by the application.
    #[serde(default)]
    pub status: Option<String>,
    /// Optional item icon.
    #[serde(default)]
    pub icon: Option<TrayIcon>,
    /// Optional tooltip text.
    #[serde(default)]
    pub tooltip: Option<String>,
}

/// Snapshot of registered tray items published on `tray.items`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrayItemList {
    /// Currently registered tray items.
    pub items: Vec<TrayItem>,
}

/// Entry in a tray item's DBusMenu tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct TrayMenuItem {
    /// DBusMenu item identifier.
    pub id: i64,
    /// Parent menu item identifier, or `null` for top-level entries.
    #[serde(default)]
    pub parent_id: Option<i64>,
    /// Menu item label text.
    pub label: String,
    /// Whether the menu item can be activated.
    pub enabled: bool,
    /// Whether the menu item is visible.
    pub visible: bool,
}

/// Menu snapshot for a tray item published on `tray.menu`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrayMenu {
    /// Identifier of the tray item owning this menu.
    pub id: String,
    /// Flattened list of menu entries.
    pub items: Vec<TrayMenuItem>,
}

/// Arguments for `tray.activate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrayActivateArgs {
    /// Target tray item identifier.
    pub id: String,
    /// Pointer X coordinate in logical pixels.
    pub x: i64,
    /// Pointer Y coordinate in logical pixels.
    pub y: i64,
    /// Whether this is a secondary (context) activation.
    pub secondary: bool,
}

/// Arguments for `tray.menu.open`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrayMenuOpenArgs {
    /// Target tray item identifier.
    pub id: String,
}

/// Arguments for `tray.menu.click`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrayMenuClickArgs {
    /// Target tray item identifier.
    pub id: String,
    /// DBusMenu item identifier to activate.
    pub item_id: i64,
}

/// Reply for `tray.activate`, `tray.menu.open`, and `tray.menu.click`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct TrayCommandReply {
    /// Whether the tray command succeeded.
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
    fn tray_items_validates_and_rejects_invalid() {
        let minimal = json!({
            "items": [
                {
                    "id": "nm-applet",
                    "bus_name": ":1.42",
                    "object_path": "/org/ayatana/NotificationItem/nm_applet"
                }
            ]
        });
        assert!(validate_event("tray.items", &minimal).is_ok());

        let full = json!({
            "items": [
                {
                    "id": "nm-applet",
                    "bus_name": ":1.42",
                    "object_path": "/org/ayatana/NotificationItem/nm_applet",
                    "title": "NetworkManager",
                    "status": "Active",
                    "icon": {
                        "kind": "named_icon",
                        "value": "network-wireless",
                        "width": 24,
                        "height": null
                    },
                    "tooltip": null
                }
            ]
        });
        assert!(validate_event("tray.items", &full).is_ok());

        let camel_case = json!({
            "items": [
                {
                    "id": "nm-applet",
                    "busName": ":1.42",
                    "objectPath": "/org/ayatana/NotificationItem/nm_applet"
                }
            ]
        });
        assert_eq!(
            validate_event("tray.items", &camel_case).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn tray_menu_validates_and_rejects_invalid() {
        let valid = json!({
            "id": "nm-applet",
            "items": [
                {
                    "id": 1,
                    "parent_id": null,
                    "label": "Wi-Fi",
                    "enabled": true,
                    "visible": true
                },
                {
                    "id": 2,
                    "label": "Disconnect",
                    "enabled": false,
                    "visible": true
                }
            ]
        });
        assert!(validate_event("tray.menu", &valid).is_ok());

        let missing_label = json!({
            "id": "nm-applet",
            "items": [
                {
                    "id": 1,
                    "enabled": true,
                    "visible": true
                }
            ]
        });
        assert_eq!(
            validate_event("tray.menu", &missing_label)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn tray_commands_validate_args_and_replies() {
        assert!(
            validate_command(
                "tray.activate",
                &json!({ "id": "nm-applet", "x": 100, "y": 20, "secondary": false })
            )
            .is_ok()
        );
        assert_eq!(
            validate_command(
                "tray.activate",
                &json!({ "id": "nm-applet", "x": "100", "y": 20, "secondary": false })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        assert!(validate_command("tray.menu.open", &json!({ "id": "nm-applet" })).is_ok());
        assert_eq!(
            validate_command(
                "tray.menu.open",
                &json!({ "id": "nm-applet", "extra": 1 })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );

        assert!(
            validate_command("tray.menu.click", &json!({ "id": "nm-applet", "item_id": 2 }))
                .is_ok()
        );
        assert_eq!(
            validate_command("tray.menu.click", &json!({ "id": "nm-applet", "itemId": 2 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        for cmd in ["tray.activate", "tray.menu.open", "tray.menu.click"] {
            for reply in [
                json!({ "ok": true }),
                json!({ "ok": true, "error": null }),
                json!({ "ok": false, "error": "item not found" }),
            ] {
                assert!(validate_reply(cmd, &reply).is_ok());
            }
            assert_eq!(
                validate_reply(cmd, &json!({ "ok": 1 }))
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidPayload
            );
        }
    }
}
