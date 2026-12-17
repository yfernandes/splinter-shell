//! Built-in `bt.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<BluetoothAdapterList>("bt.adapters"),
    event::<BluetoothDeviceList>("bt.devices"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<BluetoothSetPoweredArgs, BluetoothCommandReply>("bt.set_powered"),
    command::<BluetoothScanArgs, BluetoothCommandReply>("bt.scan"),
    command::<BluetoothDeviceArgs, BluetoothCommandReply>("bt.connect"),
    command::<BluetoothDeviceArgs, BluetoothCommandReply>("bt.disconnect"),
    command::<BluetoothDeviceArgs, BluetoothCommandReply>("bt.pair"),
    command::<BluetoothRemoveArgs, BluetoothCommandReply>("bt.remove"),
];

/// State of a BlueZ Bluetooth adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct BluetoothAdapter {
    /// BlueZ D-Bus object path.
    pub path: String,
    /// Adapter MAC address, if available.
    #[serde(default)]
    pub address: Option<String>,
    /// Human-readable adapter alias, if set.
    #[serde(default)]
    pub alias: Option<String>,
    /// Whether the adapter radio is powered on.
    pub powered: bool,
    /// Whether device discovery is active.
    pub discovering: bool,
    /// Whether the adapter is discoverable by nearby devices.
    pub discoverable: bool,
}

/// Snapshot of BlueZ adapters published on `bt.adapters`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BluetoothAdapterList {
    /// Known Bluetooth adapters.
    pub adapters: Vec<BluetoothAdapter>,
}

/// State of a BlueZ Bluetooth device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct BluetoothDevice {
    /// BlueZ D-Bus object path.
    pub path: String,
    /// D-Bus object path of the parent adapter, if known.
    #[serde(default)]
    pub adapter: Option<String>,
    /// Device MAC address, if known.
    #[serde(default)]
    pub address: Option<String>,
    /// Human-readable device alias, if set.
    #[serde(default)]
    pub alias: Option<String>,
    /// Freedesktop icon name, if advertised.
    #[serde(default)]
    pub icon: Option<String>,
    /// Whether the device is currently connected.
    pub connected: bool,
    /// Whether the device is paired.
    pub paired: bool,
    /// Battery charge level from 0 to 1, if reported.
    #[serde(default)]
    pub battery: Option<f64>,
}

/// Snapshot of BlueZ devices published on `bt.devices`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BluetoothDeviceList {
    /// Known Bluetooth devices.
    pub devices: Vec<BluetoothDevice>,
}

/// Arguments for `bt.set_powered`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BluetoothSetPoweredArgs {
    /// BlueZ adapter D-Bus object path.
    pub adapter: String,
    /// Target powered state.
    pub powered: bool,
}

/// Arguments for `bt.scan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BluetoothScanArgs {
    /// BlueZ adapter D-Bus object path.
    pub adapter: String,
    /// Whether to start (`true`) or stop (`false`) discovery.
    pub enabled: bool,
}

/// Arguments for `bt.connect`, `bt.disconnect`, and `bt.pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BluetoothDeviceArgs {
    /// BlueZ device D-Bus object path.
    pub device: String,
}

/// Arguments for `bt.remove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct BluetoothRemoveArgs {
    /// BlueZ device D-Bus object path.
    pub device: String,
    /// Optional BlueZ adapter D-Bus object path.
    #[serde(default)]
    pub adapter: Option<String>,
}

/// Reply for Bluetooth commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct BluetoothCommandReply {
    /// Whether the command succeeded.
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
    fn bt_adapters_validates_and_rejects_missing_field() {
        let full = json!({
            "adapters": [
                {
                    "path": "/org/bluez/hci0",
                    "address": "11:22:33:44:55:66",
                    "alias": "laptop",
                    "powered": true,
                    "discovering": false,
                    "discoverable": false
                }
            ]
        });
        assert!(validate_event("bt.adapters", &full).is_ok());

        let minimal = json!({
            "adapters": [
                {
                    "path": "/org/bluez/hci0",
                    "address": null,
                    "alias": null,
                    "powered": false,
                    "discovering": false,
                    "discoverable": false
                },
                {
                    "path": "/org/bluez/hci1",
                    "powered": true,
                    "discovering": true,
                    "discoverable": false
                }
            ]
        });
        assert!(validate_event("bt.adapters", &minimal).is_ok());

        let missing = json!({
            "adapters": [
                {
                    "path": "/org/bluez/hci0",
                    "powered": true,
                    "discovering": false
                }
            ]
        });
        assert_eq!(
            validate_event("bt.adapters", &missing).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn bt_devices_validates_and_rejects_unknown_field() {
        let valid = json!({
            "devices": [
                {
                    "path": "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                    "adapter": "/org/bluez/hci0",
                    "address": "AA:BB:CC:DD:EE:FF",
                    "alias": "Headphones",
                    "icon": "audio-headphones",
                    "connected": true,
                    "paired": true,
                    "battery": 85.0
                },
                {
                    "path": "/org/bluez/hci0/dev_00_11_22_33_44_55",
                    "connected": false,
                    "paired": false
                }
            ]
        });
        assert!(validate_event("bt.devices", &valid).is_ok());

        let extra = json!({
            "devices": [
                {
                    "path": "/org/bluez/hci0/dev_00_11_22_33_44_55",
                    "connected": false,
                    "paired": false,
                    "rssi": -60
                }
            ]
        });
        assert_eq!(
            validate_event("bt.devices", &extra).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn bt_set_powered_validates_and_rejects_old_camel_case_channel() {
        let valid = json!({ "adapter": "/org/bluez/hci0", "powered": true });
        assert!(validate_command("bt.set_powered", &valid).is_ok());
        assert!(validate_reply("bt.set_powered", &json!({ "ok": true })).is_ok());

        assert_eq!(
            validate_command("bt.setPowered", &valid).unwrap_err().code,
            ErrorCode::UnknownCommand
        );

        let wrong_type = json!({ "adapter": "/org/bluez/hci0", "powered": "yes" });
        assert_eq!(
            validate_command("bt.set_powered", &wrong_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn bt_scan_validates_args_and_reply() {
        assert!(
            validate_command(
                "bt.scan",
                &json!({ "adapter": "/org/bluez/hci0", "enabled": true })
            )
            .is_ok()
        );
        assert!(
            validate_reply(
                "bt.scan",
                &json!({ "ok": false, "error": "adapter busy" })
            )
            .is_ok()
        );

        let missing = json!({ "adapter": "/org/bluez/hci0" });
        assert_eq!(
            validate_command("bt.scan", &missing).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn bt_device_commands_validate_args_and_replies() {
        let valid = json!({ "device": "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF" });
        for cmd in ["bt.connect", "bt.disconnect", "bt.pair"] {
            assert!(validate_command(cmd, &valid).is_ok());
            assert!(validate_reply(cmd, &json!({ "ok": true, "error": null })).is_ok());
        }

        assert_eq!(
            validate_command("bt.connect", &json!({}))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            validate_command("bt.disconnect", &json!({ "device": 42 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            validate_command(
                "bt.pair",
                &json!({ "device": "/org/bluez/hci0/dev_1", "extra": true })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn bt_remove_validates_optional_adapter_and_reply() {
        for args in [
            json!({ "device": "/org/bluez/hci0/dev_1" }),
            json!({ "device": "/org/bluez/hci0/dev_1", "adapter": null }),
            json!({ "device": "/org/bluez/hci0/dev_1", "adapter": "/org/bluez/hci0" }),
        ] {
            assert!(validate_command("bt.remove", &args).is_ok());
        }
        assert!(validate_reply("bt.remove", &json!({ "ok": true })).is_ok());

        let wrong_type = json!({ "device": "/org/bluez/hci0/dev_1", "adapter": 123 });
        assert_eq!(
            validate_command("bt.remove", &wrong_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
