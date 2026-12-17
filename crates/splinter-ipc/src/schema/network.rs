//! Built-in `network.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<NetworkDeviceList>("network.devices"),
    event::<NetworkWifiApList>("network.wifi.aps"),
    event::<NetworkState>("network.state"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<NetworkScanArgs, NetworkCommandReply>("network.scan"),
];

/// State of a NetworkManager device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NetworkDevice {
    /// NetworkManager D-Bus object path.
    pub path: String,
    /// Device kind (for example `"wifi"` or `"ethernet"`).
    pub kind: String,
    /// Kernel network interface name, if assigned.
    #[serde(default)]
    pub interface: Option<String>,
    /// NetworkManager device state code, if known.
    #[serde(default)]
    pub state: Option<i64>,
}

/// Snapshot of network devices published on `network.devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NetworkDeviceList {
    /// Known network devices.
    pub devices: Vec<NetworkDevice>,
}

/// State of a visible Wi-Fi access point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NetworkAccessPoint {
    /// NetworkManager access point D-Bus object path.
    pub path: String,
    /// D-Bus object path of the parent Wi-Fi device.
    pub device: String,
    /// Network SSID.
    pub ssid: String,
    /// Signal strength percentage (`0..=100`).
    pub strength: u8,
    /// Security mode: `"open"`, `"wep"` or `"wpa"`.
    pub security: String,
    /// Access point BSSID MAC address, if available.
    #[serde(default)]
    pub bssid: Option<String>,
    /// Whether this access point is currently active.
    pub active: bool,
}

/// Snapshot of visible Wi-Fi access points published on `network.wifi.aps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NetworkWifiApList {
    /// Visible Wi-Fi access points.
    pub access_points: Vec<NetworkAccessPoint>,
}

/// Overall NetworkManager state snapshot published on `network.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NetworkState {
    /// Whether NetworkManager is available on the system bus.
    pub available: bool,
    /// NetworkManager global state code, if available.
    #[serde(default)]
    pub state: Option<i64>,
    /// NetworkManager connectivity code, if available.
    #[serde(default)]
    pub connectivity: Option<i64>,
}

/// Arguments for `network.scan`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NetworkScanArgs {
    /// D-Bus object path of the Wi-Fi device to scan; all of them when missing.
    #[serde(default)]
    pub device: Option<String>,
}

/// Reply for network commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct NetworkCommandReply {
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
    fn network_devices_validates_optional_fields_and_rejects_missing_kind() {
        let full = json!({
            "devices": [
                {
                    "path": "/org/freedesktop/NetworkManager/Devices/1",
                    "kind": "wifi",
                    "interface": "wlan0",
                    "state": 100
                }
            ]
        });
        assert!(validate_event("network.devices", &full).is_ok());

        let minimal = json!({
            "devices": [
                {
                    "path": "/org/freedesktop/NetworkManager/Devices/1",
                    "kind": "wifi"
                },
                {
                    "path": "/org/freedesktop/NetworkManager/Devices/2",
                    "kind": "ethernet",
                    "interface": null,
                    "state": null
                }
            ]
        });
        assert!(validate_event("network.devices", &minimal).is_ok());

        let missing = json!({
            "devices": [
                {
                    "path": "/org/freedesktop/NetworkManager/Devices/1"
                }
            ]
        });
        assert_eq!(
            validate_event("network.devices", &missing)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn network_wifi_aps_validates_and_rejects_camel_case() {
        let valid = json!({
            "access_points": [
                {
                    "path": "/org/freedesktop/NetworkManager/AccessPoint/1",
                    "device": "/org/freedesktop/NetworkManager/Devices/1",
                    "ssid": "HomeNet",
                    "strength": 82,
                    "security": "wpa2",
                    "bssid": "aa:bb:cc:dd:ee:ff",
                    "active": true
                },
                {
                    "path": "/org/freedesktop/NetworkManager/AccessPoint/2",
                    "device": "/org/freedesktop/NetworkManager/Devices/1",
                    "ssid": "Guest",
                    "strength": 40,
                    "security": "open",
                    "active": false
                }
            ]
        });
        assert!(validate_event("network.wifi.aps", &valid).is_ok());

        let camel = json!({
            "accessPoints": []
        });
        assert_eq!(
            validate_event("network.wifi.aps", &camel).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn network_state_validates_and_rejects_wrong_type() {
        for payload in [
            json!({ "available": true, "state": 70, "connectivity": 4 }),
            json!({ "available": false }),
            json!({ "available": false, "state": null, "connectivity": null }),
        ] {
            assert!(validate_event("network.state", &payload).is_ok());
        }

        let wrong_type = json!({ "available": "yes" });
        assert_eq!(
            validate_event("network.state", &wrong_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn network_scan_validates_args_and_reply() {
        for args in [
            json!({}),
            json!({ "device": null }),
            json!({ "device": "wlan0" }),
        ] {
            assert!(validate_command("network.scan", &args).is_ok());
        }
        assert_eq!(
            validate_command("network.scan", &json!({ "unknown": 1 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        for reply in [
            json!({ "ok": true }),
            json!({ "ok": true, "error": null }),
            json!({ "ok": false, "error": "scan failed" }),
        ] {
            assert!(validate_reply("network.scan", &reply).is_ok());
        }
        assert_eq!(
            validate_reply("network.scan", &json!({}))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
