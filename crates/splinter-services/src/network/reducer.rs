//! Pure NetworkManager device and Wi-Fi access point reducers.

use splinter_ipc::schema::network::{
    NetworkAccessPoint, NetworkDevice, NetworkDeviceList, NetworkWifiApList,
};

/// NetworkManager device type code for Ethernet.
pub const DEVICE_TYPE_ETHERNET: u32 = 1;

/// NetworkManager device type code for Wi-Fi.
pub const DEVICE_TYPE_WIFI: u32 = 2;

/// NetworkManager 802.11 access point privacy flag.
pub const NM_802_11_AP_FLAGS_PRIVACY: u32 = 0x1;

/// Access point security mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApSecurity {
    /// No encryption.
    Open,
    /// WEP encryption.
    Wep,
    /// WPA or RSN encryption.
    Wpa,
}

impl ApSecurity {
    /// Returns the wire string representation of the security mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Wep => "wep",
            Self::Wpa => "wpa",
        }
    }
}

/// Decoded NetworkManager device properties.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceProps {
    /// NetworkManager device type code.
    pub device_type: u32,
    /// Kernel network interface name, if assigned.
    pub interface: Option<String>,
    /// NetworkManager device state code, if known.
    pub state: Option<u32>,
}

/// Partial property update for a NetworkManager device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DevicePropsUpdate {
    /// Updated device type code.
    pub device_type: Option<u32>,
    /// Updated kernel network interface name.
    pub interface: Option<String>,
    /// Updated device state code.
    pub state: Option<u32>,
}

impl DeviceProps {
    /// Applies a partial property update and returns whether any field changed.
    pub fn apply_update(&mut self, update: DevicePropsUpdate) -> bool {
        let mut changed = false;
        changed |= update_field(&mut self.device_type, update.device_type);
        changed |= update_opt_field(&mut self.interface, update.interface);
        changed |= update_opt_field(&mut self.state, update.state);
        changed
    }
}

/// Input record for a NetworkManager device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInput {
    /// NetworkManager D-Bus object path.
    pub path: String,
    /// Decoded device properties.
    pub props: DeviceProps,
}

/// Decoded NetworkManager access point properties.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApProps {
    /// Raw SSID bytes.
    pub ssid: Vec<u8>,
    /// Raw signal strength (`0..=100`).
    pub strength: u8,
    /// NetworkManager 802.11 access point flags.
    pub flags: u32,
    /// NetworkManager WPA security flags.
    pub wpa_flags: u32,
    /// NetworkManager RSN security flags.
    pub rsn_flags: u32,
    /// Access point BSSID MAC address, if available.
    pub bssid: Option<String>,
}

/// Partial property update for a NetworkManager access point.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApPropsUpdate {
    /// Updated raw SSID bytes.
    pub ssid: Option<Vec<u8>>,
    /// Updated signal strength.
    pub strength: Option<u8>,
    /// Updated 802.11 access point flags.
    pub flags: Option<u32>,
    /// Updated WPA security flags.
    pub wpa_flags: Option<u32>,
    /// Updated RSN security flags.
    pub rsn_flags: Option<u32>,
    /// Updated BSSID MAC address.
    pub bssid: Option<String>,
}

impl ApProps {
    /// Applies a partial property update and returns whether any field changed.
    pub fn apply_update(&mut self, update: ApPropsUpdate) -> bool {
        let mut changed = false;
        changed |= update_field(&mut self.ssid, update.ssid);
        changed |= update_field(&mut self.strength, update.strength);
        changed |= update_field(&mut self.flags, update.flags);
        changed |= update_field(&mut self.wpa_flags, update.wpa_flags);
        changed |= update_field(&mut self.rsn_flags, update.rsn_flags);
        changed |= update_opt_field(&mut self.bssid, update.bssid);
        changed
    }
}

/// Input record for a NetworkManager Wi-Fi access point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPointInput {
    /// NetworkManager access point D-Bus object path.
    pub path: String,
    /// D-Bus object path of the parent Wi-Fi device.
    pub device: String,
    /// Active access point D-Bus object path on the parent device, if any.
    pub active_ap: Option<String>,
    /// Decoded access point properties.
    pub props: ApProps,
}

/// Classifies access point security from NetworkManager flag fields.
pub fn classify_ap_security(flags: u32, wpa_flags: u32, rsn_flags: u32) -> ApSecurity {
    if wpa_flags != 0 || rsn_flags != 0 {
        ApSecurity::Wpa
    } else if (flags & NM_802_11_AP_FLAGS_PRIVACY) != 0 {
        ApSecurity::Wep
    } else {
        ApSecurity::Open
    }
}

/// Clamps Wi-Fi signal strength to `0..=100`.
pub fn normalize_strength(strength: u8) -> u8 {
    strength.min(100)
}

/// Maps a NetworkManager device type code to `"ethernet"` or `"wifi"`.
pub fn device_kind(device_type: u32) -> Option<&'static str> {
    match device_type {
        DEVICE_TYPE_ETHERNET => Some("ethernet"),
        DEVICE_TYPE_WIFI => Some("wifi"),
        _ => None,
    }
}

/// Decodes raw SSID bytes into a UTF-8 string, replacing invalid sequences with U+FFFD and control characters with `?` when invalid.
pub fn decode_ssid(bytes: &[u8]) -> String {
    if let Ok(valid) = std::str::from_utf8(bytes) {
        return valid.to_owned();
    }
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| {
            if (c as u32) < 0x20 || c == '\x7f' {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// Parses a NetworkManager device into a `network.devices` entry, returning `None` for unsupported device types.
pub fn parse_device(path: &str, props: &DeviceProps) -> Option<NetworkDevice> {
    let kind = device_kind(props.device_type)?;
    Some(NetworkDevice {
        path: path.to_owned(),
        kind: kind.to_owned(),
        interface: props.interface.clone(),
        state: props.state.map(i64::from),
    })
}

/// Parses a NetworkManager access point into a `network.wifi.aps` entry.
pub fn parse_access_point(
    path: &str,
    device_path: &str,
    active_ap: Option<&str>,
    props: &ApProps,
) -> NetworkAccessPoint {
    let security = classify_ap_security(props.flags, props.wpa_flags, props.rsn_flags);
    let active = active_ap.filter(|&ap_path| ap_path != "/") == Some(path);

    NetworkAccessPoint {
        path: path.to_owned(),
        device: device_path.to_owned(),
        ssid: decode_ssid(&props.ssid),
        strength: normalize_strength(props.strength),
        security: security.as_str().to_owned(),
        bssid: props.bssid.clone(),
        active,
    }
}

/// Builds a `network.devices` payload from device inputs in input order.
pub fn build_device_list(inputs: &[DeviceInput]) -> NetworkDeviceList {
    let devices = inputs
        .iter()
        .filter_map(|input| parse_device(&input.path, &input.props))
        .collect();
    NetworkDeviceList { devices }
}

/// Builds a `network.wifi.aps` payload from access point inputs in input order.
pub fn build_wifi_ap_list(inputs: &[AccessPointInput]) -> NetworkWifiApList {
    let access_points = inputs
        .iter()
        .map(|input| {
            parse_access_point(
                &input.path,
                &input.device,
                input.active_ap.as_deref(),
                &input.props,
            )
        })
        .collect();
    NetworkWifiApList { access_points }
}

/// Updates a cached `network.devices` payload and reports whether it changed.
pub fn update_device_list(current: &mut NetworkDeviceList, inputs: &[DeviceInput]) -> bool {
    let next = build_device_list(inputs);
    if *current == next {
        return false;
    }
    *current = next;
    true
}

/// Updates a cached `network.wifi.aps` payload and reports whether it changed.
pub fn update_wifi_ap_list(current: &mut NetworkWifiApList, inputs: &[AccessPointInput]) -> bool {
    let next = build_wifi_ap_list(inputs);
    if *current == next {
        return false;
    }
    *current = next;
    true
}

fn update_field<T: PartialEq>(target: &mut T, next: Option<T>) -> bool {
    let Some(value) = next else {
        return false;
    };
    if *target == value {
        return false;
    }
    *target = value;
    true
}

fn update_opt_field<T: PartialEq>(target: &mut Option<T>, next: Option<T>) -> bool {
    let Some(value) = next else {
        return false;
    };
    if target.as_ref() == Some(&value) {
        return false;
    }
    *target = Some(value);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_network_manager_ap_security_flags() {
        assert_eq!(classify_ap_security(0, 0, 0), ApSecurity::Open);
        assert_eq!(
            classify_ap_security(NM_802_11_AP_FLAGS_PRIVACY, 0, 0),
            ApSecurity::Wep
        );
        assert_eq!(classify_ap_security(0, 1, 0), ApSecurity::Wpa);
        assert_eq!(
            classify_ap_security(NM_802_11_AP_FLAGS_PRIVACY, 0, 1),
            ApSecurity::Wpa
        );
    }

    #[test]
    fn normalizes_wifi_signal_strength() {
        assert_eq!(normalize_strength(0), 0);
        assert_eq!(normalize_strength(42), 42);
        assert_eq!(normalize_strength(100), 100);
        assert_eq!(normalize_strength(150), 100);
    }

    #[test]
    fn decodes_utf8_invalid_and_empty_ssids() {
        assert_eq!(decode_ssid(b""), "");
        assert_eq!(decode_ssid("Café-WiFi".as_bytes()), "Café-WiFi");
        assert_eq!(decode_ssid(b"Valid\x01Ctrl"), "Valid\x01Ctrl");
        assert_eq!(decode_ssid(b"Bad\x01\xff\x7fSsid"), "Bad?\u{FFFD}?Ssid");
    }

    #[test]
    fn marks_active_access_point_and_treats_root_path_as_none() {
        let props = ApProps {
            ssid: b"HomeNet".to_vec(),
            strength: 82,
            flags: NM_802_11_AP_FLAGS_PRIVACY,
            wpa_flags: 0,
            rsn_flags: 1,
            bssid: Some("aa:bb:cc:dd:ee:ff".to_owned()),
        };

        let active = parse_access_point(
            "/org/freedesktop/NetworkManager/AccessPoint/1",
            "/org/freedesktop/NetworkManager/Devices/1",
            Some("/org/freedesktop/NetworkManager/AccessPoint/1"),
            &props,
        );
        assert!(active.active);
        assert_eq!(active.security, "wpa");
        assert_eq!(active.strength, 82);

        let inactive = parse_access_point(
            "/org/freedesktop/NetworkManager/AccessPoint/2",
            "/org/freedesktop/NetworkManager/Devices/1",
            Some("/org/freedesktop/NetworkManager/AccessPoint/1"),
            &props,
        );
        assert!(!inactive.active);

        let root_none = parse_access_point(
            "/",
            "/org/freedesktop/NetworkManager/Devices/1",
            Some("/"),
            &props,
        );
        assert!(!root_none.active);
    }

    #[test]
    fn filters_unknown_device_types_and_preserves_order() {
        let inputs = vec![
            DeviceInput {
                path: "/dev/eth0".to_owned(),
                props: DeviceProps {
                    device_type: DEVICE_TYPE_ETHERNET,
                    interface: Some("eth0".to_owned()),
                    state: Some(100),
                },
            },
            DeviceInput {
                path: "/dev/loopback".to_owned(),
                props: DeviceProps {
                    device_type: 32,
                    interface: Some("lo".to_owned()),
                    state: Some(100),
                },
            },
            DeviceInput {
                path: "/dev/wlan0".to_owned(),
                props: DeviceProps {
                    device_type: DEVICE_TYPE_WIFI,
                    interface: Some("wlan0".to_owned()),
                    state: Some(30),
                },
            },
        ];

        let list = build_device_list(&inputs);
        assert_eq!(
            list,
            NetworkDeviceList {
                devices: vec![
                    NetworkDevice {
                        path: "/dev/eth0".to_owned(),
                        kind: "ethernet".to_owned(),
                        interface: Some("eth0".to_owned()),
                        state: Some(100),
                    },
                    NetworkDevice {
                        path: "/dev/wlan0".to_owned(),
                        kind: "wifi".to_owned(),
                        interface: Some("wlan0".to_owned()),
                        state: Some(30),
                    },
                ],
            }
        );
    }

    #[test]
    fn handles_missing_properties_and_partial_updates() {
        let mut device = DeviceProps {
            device_type: DEVICE_TYPE_WIFI,
            ..DeviceProps::default()
        };
        let parsed_minimal = parse_device("/dev/wlan0", &device);
        assert_eq!(
            parsed_minimal,
            Some(NetworkDevice {
                path: "/dev/wlan0".to_owned(),
                kind: "wifi".to_owned(),
                interface: None,
                state: None,
            })
        );

        assert!(!device.apply_update(DevicePropsUpdate::default()));
        assert!(device.apply_update(DevicePropsUpdate {
            device_type: None,
            interface: Some("wlan0".to_owned()),
            state: Some(100),
        }));
        assert!(!device.apply_update(DevicePropsUpdate {
            device_type: None,
            interface: Some("wlan0".to_owned()),
            state: None,
        }));
        assert_eq!(device.interface.as_deref(), Some("wlan0"));
        assert_eq!(device.state, Some(100));

        let mut ap = ApProps::default();
        let parsed_ap = parse_access_point("/ap/1", "/dev/wlan0", None, &ap);
        assert_eq!(parsed_ap.ssid, "");
        assert_eq!(parsed_ap.strength, 0);
        assert_eq!(parsed_ap.security, "open");
        assert_eq!(parsed_ap.bssid, None);
        assert!(!parsed_ap.active);

        assert!(ap.apply_update(ApPropsUpdate {
            ssid: Some(b"Guest".to_vec()),
            strength: Some(120),
            ..ApPropsUpdate::default()
        }));
        assert!(!ap.apply_update(ApPropsUpdate {
            ssid: Some(b"Guest".to_vec()),
            ..ApPropsUpdate::default()
        }));
        assert_eq!(ap.ssid, b"Guest");
        assert_eq!(ap.strength, 100 + 20);
        assert_eq!(
            parse_access_point("/ap/1", "/dev/wlan0", None, &ap).strength,
            100
        );
    }

    #[test]
    fn builds_and_updates_wifi_ap_list_with_change_detection() {
        let inputs = vec![
            AccessPointInput {
                path: "/ap/1".to_owned(),
                device: "/dev/wlan0".to_owned(),
                active_ap: Some("/ap/2".to_owned()),
                props: ApProps {
                    ssid: b"One".to_vec(),
                    strength: 50,
                    ..ApProps::default()
                },
            },
            AccessPointInput {
                path: "/ap/2".to_owned(),
                device: "/dev/wlan0".to_owned(),
                active_ap: Some("/ap/2".to_owned()),
                props: ApProps {
                    ssid: b"Two".to_vec(),
                    strength: 90,
                    wpa_flags: 1,
                    ..ApProps::default()
                },
            },
        ];

        let mut current = NetworkWifiApList {
            access_points: Vec::new(),
        };
        assert!(update_wifi_ap_list(&mut current, &inputs));
        assert!(!update_wifi_ap_list(&mut current, &inputs));
        assert_eq!(current.access_points.len(), 2);
        assert!(!current.access_points[0].active);
        assert!(current.access_points[1].active);
    }
}
