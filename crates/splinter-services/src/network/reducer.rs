//! Pure NetworkManager device and Wi-Fi access point reducers.

use std::collections::HashMap;

use splinter_ipc::schema::network::{
    NetworkAccessPoint, NetworkDevice, NetworkDeviceList, NetworkState, NetworkWifiApList,
};
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant};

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

/// The properties of one D-Bus interface, as the bus sends them.
pub type Props = HashMap<String, OwnedVariant>;

/// The object that holds NetworkManager's global state.
pub const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
/// Interface of [`MANAGER_PATH`]: `State` and `Connectivity`.
pub const IFACE_MANAGER: &str = "org.freedesktop.NetworkManager";
/// Interface of every device: `DeviceType`, `Interface` and `State`.
pub const IFACE_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
/// Interface of Wi-Fi devices: `ActiveAccessPoint` and `AccessPoints`.
pub const IFACE_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
/// Interface of access points.
pub const IFACE_ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";

/// How much a change matters to what is published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// Nothing the payloads carry: `LastSeen`, `Frequency`, a duplicate.
    None,
    /// Only the signal strength of an access point. These come in bursts and for ever at idle, so
    /// the service gives them a longer window.
    Strength,
    /// Anything else, such as a device that came, a state or a different active access point.
    Structural,
}

/// A Wi-Fi device's view of the access points.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct WirelessProps {
    active_ap: Option<String>,
    access_points: Vec<String>,
}

/// Global NetworkManager state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ManagerProps {
    state: Option<u32>,
    connectivity: Option<u32>,
}

/// What the service knows of NetworkManager, built from its ObjectManager and its property
/// signals. Only the properties the payloads carry are kept, so the rest never causes a publish.
#[derive(Debug, Default)]
pub struct Model {
    manager: ManagerProps,
    devices: HashMap<String, DeviceProps>,
    wireless: HashMap<String, WirelessProps>,
    access_points: HashMap<String, ApProps>,
}

impl Model {
    /// Takes in the properties of one interface of one object, from the initial dump, from
    /// `InterfacesAdded` or from `PropertiesChanged`. An interface seen for the first time counts
    /// as a structural change.
    pub fn apply(&mut self, path: &str, interface: &str, props: &Props) -> Change {
        match interface {
            IFACE_MANAGER if path == MANAGER_PATH => {
                let before = self.manager;
                if let Some(state) = get_u32(props, "State") {
                    self.manager.state = Some(state);
                }
                if let Some(connectivity) = get_u32(props, "Connectivity") {
                    self.manager.connectivity = Some(connectivity);
                }
                structural_if(before != self.manager)
            }
            IFACE_DEVICE => {
                let update = DevicePropsUpdate {
                    device_type: get_u32(props, "DeviceType"),
                    interface: get_text(props, "Interface").filter(|name| !name.is_empty()),
                    state: get_u32(props, "State"),
                };
                let (device, created) = entry(&mut self.devices, path);
                structural_if(device.apply_update(update) || created)
            }
            IFACE_WIRELESS => {
                let (wireless, created) = entry(&mut self.wireless, path);
                let before = wireless.clone();
                if let Some(active) = get_path(props, "ActiveAccessPoint") {
                    wireless.active_ap = Some(active).filter(|p| p != "/");
                }
                if let Some(list) = get_paths(props, "AccessPoints") {
                    wireless.access_points = list;
                }
                structural_if(*wireless != before || created)
            }
            IFACE_ACCESS_POINT => {
                let update = ApPropsUpdate {
                    ssid: get_bytes(props, "Ssid"),
                    strength: get_u8(props, "Strength"),
                    flags: get_u32(props, "Flags"),
                    wpa_flags: get_u32(props, "WpaFlags"),
                    rsn_flags: get_u32(props, "RsnFlags"),
                    bssid: get_text(props, "HwAddress").filter(|mac| !mac.is_empty()),
                };
                let (ap, created) = entry(&mut self.access_points, path);
                let before = ap.clone();
                if !ap.apply_update(update) {
                    return structural_if(created);
                }
                // Anything but the strength is a real change.
                let mut same_but_strength = before;
                same_but_strength.strength = ap.strength;
                if same_but_strength == *ap && !created {
                    Change::Strength
                } else {
                    Change::Structural
                }
            }
            _ => Change::None,
        }
    }

    /// Takes in a `PropertiesChanged`, for an interface already known. One for an object that is
    /// gone, which a queued signal can be, must not bring it back half empty.
    pub fn apply_changed(&mut self, path: &str, interface: &str, props: &Props) -> Change {
        let known = match interface {
            IFACE_MANAGER => path == MANAGER_PATH,
            IFACE_DEVICE => self.devices.contains_key(path),
            IFACE_WIRELESS => self.wireless.contains_key(path),
            IFACE_ACCESS_POINT => self.access_points.contains_key(path),
            _ => false,
        };
        if known {
            self.apply(path, interface, props)
        } else {
            Change::None
        }
    }

    /// Forgets interfaces an object lost, for `InterfacesRemoved`.
    pub fn remove(&mut self, path: &str, interfaces: &[String]) -> Change {
        let mut removed = false;
        for interface in interfaces {
            removed |= match interface.as_str() {
                IFACE_MANAGER if path == MANAGER_PATH => {
                    std::mem::take(&mut self.manager) != ManagerProps::default()
                }
                IFACE_DEVICE => self.devices.remove(path).is_some(),
                IFACE_WIRELESS => self.wireless.remove(path).is_some(),
                IFACE_ACCESS_POINT => self.access_points.remove(path).is_some(),
                _ => false,
            };
        }
        structural_if(removed)
    }

    /// The `network.state` payload while NetworkManager is running.
    pub fn state(&self) -> NetworkState {
        NetworkState {
            available: true,
            state: self.manager.state.map(i64::from),
            connectivity: self.manager.connectivity.map(i64::from),
        }
    }

    /// Devices in a stable order: by the number in their path, so that `Devices/2` comes before
    /// `Devices/10`.
    fn sorted_devices(&self) -> Vec<DeviceInput> {
        let mut inputs: Vec<DeviceInput> = self
            .devices
            .iter()
            .map(|(path, props)| DeviceInput {
                path: path.clone(),
                props: props.clone(),
            })
            .collect();
        inputs.sort_by(|a, b| (a.path.len(), &a.path).cmp(&(b.path.len(), &b.path)));
        inputs
    }

    /// The `network.devices` payload.
    pub fn device_list(&self) -> NetworkDeviceList {
        build_device_list(&self.sorted_devices())
    }

    /// The `network.wifi.aps` payload: the access points each Wi-Fi device lists, in the order it
    /// lists them. One the device lists before its object arrives is left out until it does.
    pub fn access_point_list(&self) -> NetworkWifiApList {
        let mut inputs = Vec::new();
        for device in self.sorted_devices() {
            if device.props.device_type != DEVICE_TYPE_WIFI {
                continue;
            }
            let Some(wireless) = self.wireless.get(&device.path) else {
                continue;
            };
            for path in &wireless.access_points {
                if let Some(props) = self.access_points.get(path) {
                    inputs.push(AccessPointInput {
                        path: path.clone(),
                        device: device.path.clone(),
                        active_ap: wireless.active_ap.clone(),
                        props: props.clone(),
                    });
                }
            }
        }
        build_wifi_ap_list(&inputs)
    }

    /// Paths of the Wi-Fi devices, which `network.scan` may use.
    pub fn wifi_devices(&self) -> Vec<String> {
        self.sorted_devices()
            .into_iter()
            .filter(|device| device.props.device_type == DEVICE_TYPE_WIFI)
            .map(|device| device.path)
            .collect()
    }
}

/// What `network.state` says while NetworkManager is not on the bus.
pub fn unavailable_state() -> NetworkState {
    NetworkState {
        available: false,
        state: None,
        connectivity: None,
    }
}

/// The devices a `network.scan` goes to: the one asked for, which must be a known Wi-Fi device,
/// or all of them.
pub fn scan_targets(wifi: &[String], device: Option<&str>) -> Result<Vec<String>, String> {
    match device {
        Some(path) if wifi.iter().any(|known| known == path) => Ok(vec![path.to_owned()]),
        Some(path) => Err(format!("{path} is not a Wi-Fi device")),
        None if wifi.is_empty() => Err("there is no Wi-Fi device".to_owned()),
        None => Ok(wifi.to_vec()),
    }
}

/// The outcome of scanning several devices: it worked if any device took the scan, so that an
/// adapter that is down or scanned a moment ago doesn't fail the others.
pub fn scan_outcome(results: Vec<Result<(), String>>) -> Result<(), String> {
    if results.iter().any(Result::is_ok) {
        return Ok(());
    }
    match results.into_iter().next() {
        Some(Err(first)) => Err(first),
        _ => Err("there is no Wi-Fi device".to_owned()),
    }
}

fn structural_if(changed: bool) -> Change {
    if changed {
        Change::Structural
    } else {
        Change::None
    }
}

/// The value at `path`, made if missing; the flag says it was made.
fn entry<'a, T: Default>(map: &'a mut HashMap<String, T>, path: &str) -> (&'a mut T, bool) {
    let created = !map.contains_key(path);
    (map.entry(path.to_owned()).or_default(), created)
}

fn get_u32(props: &Props, key: &str) -> Option<u32> {
    props.get(key)?.downcast_ref::<u32>().ok()
}

fn get_u8(props: &Props, key: &str) -> Option<u8> {
    props.get(key)?.downcast_ref::<u8>().ok()
}

fn get_text(props: &Props, key: &str) -> Option<String> {
    props
        .get(key)?
        .downcast_ref::<&str>()
        .ok()
        .map(str::to_owned)
}

fn get_path(props: &Props, key: &str) -> Option<String> {
    let value = props.get(key)?;
    let path = value.downcast_ref::<ObjectPath>().ok()?;
    Some(path.as_str().to_owned())
}

fn get_paths(props: &Props, key: &str) -> Option<Vec<String>> {
    let value = props.get(key)?.try_clone().ok()?;
    let paths = Vec::<OwnedObjectPath>::try_from(value).ok()?;
    Some(paths.iter().map(|p| p.as_str().to_owned()).collect())
}

fn get_bytes(props: &Props, key: &str) -> Option<Vec<u8>> {
    let value = props.get(key)?.try_clone().ok()?;
    Vec::<u8>::try_from(value).ok()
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

    mod model {
        use zbus::Variant;

        use super::super::*;

        const WLAN: &str = "/org/freedesktop/NetworkManager/Devices/3";
        const USB: &str = "/org/freedesktop/NetworkManager/Devices/10";
        const AP1: &str = "/org/freedesktop/NetworkManager/AccessPoint/1";
        const AP2: &str = "/org/freedesktop/NetworkManager/AccessPoint/2";

        fn var<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
            OwnedVariant::try_from(value.into()).expect("plain value")
        }

        fn path(value: &str) -> OwnedVariant {
            var(ObjectPath::try_from(value).expect("object path"))
        }

        fn paths(values: &[&str]) -> OwnedVariant {
            let list: Vec<ObjectPath<'_>> = values
                .iter()
                .map(|v| ObjectPath::try_from(*v).expect("object path"))
                .collect();
            var(list)
        }

        fn props(pairs: Vec<(&str, OwnedVariant)>) -> Props {
            pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
        }

        fn device(model: &mut Model, at: &str, kind: u32, name: &str) -> Change {
            model.apply(
                at,
                IFACE_DEVICE,
                &props(vec![
                    ("DeviceType", var(kind)),
                    ("Interface", var(name)),
                    ("State", var(100_u32)),
                ]),
            )
        }

        fn access_point(model: &mut Model, at: &str, ssid: &str, strength: u8) -> Change {
            model.apply(
                at,
                IFACE_ACCESS_POINT,
                &props(vec![
                    ("Ssid", var(ssid.as_bytes().to_vec())),
                    ("Strength", var(strength)),
                    ("Flags", var(0_u32)),
                    ("WpaFlags", var(0_u32)),
                    ("RsnFlags", var(0x100_u32)),
                    ("HwAddress", var("02:00:00:00:00:01")),
                ]),
            )
        }

        fn wireless(model: &mut Model, at: &str, active: &str, list: &[&str]) -> Change {
            model.apply(
                at,
                IFACE_WIRELESS,
                &props(vec![
                    ("ActiveAccessPoint", path(active)),
                    ("AccessPoints", paths(list)),
                ]),
            )
        }

        fn one_wifi() -> Model {
            let mut model = Model::default();
            device(&mut model, WLAN, 2, "wlan0");
            access_point(&mut model, AP1, "Testnet", 60);
            access_point(&mut model, AP2, "Guest", 30);
            wireless(&mut model, WLAN, AP1, &[AP1, AP2]);
            model
        }

        #[test]
        fn builds_the_payloads_from_objects() {
            let mut model = one_wifi();
            model.apply(
                MANAGER_PATH,
                IFACE_MANAGER,
                &props(vec![("State", var(70_u32)), ("Connectivity", var(4_u32))]),
            );
            assert_eq!(
                model.state(),
                NetworkState {
                    available: true,
                    state: Some(70),
                    connectivity: Some(4)
                }
            );
            assert_eq!(model.device_list().devices.len(), 1);
            let aps = model.access_point_list().access_points;
            assert_eq!(aps.len(), 2);
            assert_eq!(aps[0].ssid, "Testnet");
            assert!(aps[0].active);
            assert_eq!(aps[0].security, "wpa");
            assert_eq!(aps[0].device, WLAN);
            assert!(!aps[1].active);
        }

        #[test]
        fn strength_alone_is_a_strength_change() {
            let mut model = one_wifi();
            let change = model.apply_changed(
                AP1,
                IFACE_ACCESS_POINT,
                &props(vec![("Strength", var(61_u8))]),
            );
            assert_eq!(change, Change::Strength);
            let same = model.apply_changed(
                AP1,
                IFACE_ACCESS_POINT,
                &props(vec![("Strength", var(61_u8))]),
            );
            assert_eq!(same, Change::None);
            let both = model.apply_changed(
                AP1,
                IFACE_ACCESS_POINT,
                &props(vec![
                    ("Strength", var(70_u8)),
                    ("Ssid", var(b"Other".to_vec())),
                ]),
            );
            assert_eq!(both, Change::Structural);
        }

        #[test]
        fn properties_the_payloads_do_not_carry_change_nothing() {
            let mut model = one_wifi();
            let change = model.apply_changed(
                AP1,
                IFACE_ACCESS_POINT,
                &props(vec![
                    ("LastSeen", var(12345_i32)),
                    ("Frequency", var(2412_u32)),
                ]),
            );
            assert_eq!(change, Change::None);
            let other = model.apply_changed(
                WLAN,
                "org.freedesktop.NetworkManager.Device.Statistics",
                &props(vec![("TxBytes", var(5_u64))]),
            );
            assert_eq!(other, Change::None);
        }

        #[test]
        fn a_device_that_appears_later_is_picked_up_and_can_go() {
            let mut model = one_wifi();
            assert_eq!(device(&mut model, USB, 2, "wlan1"), Change::Structural);
            let order: Vec<_> = model
                .device_list()
                .devices
                .into_iter()
                .map(|d| d.path)
                .collect();
            assert_eq!(order, [WLAN, USB]);
            assert_eq!(model.wifi_devices(), [WLAN, USB]);

            let gone = model.remove(USB, &[IFACE_DEVICE.to_owned()]);
            assert_eq!(gone, Change::Structural);
            assert_eq!(model.wifi_devices(), [WLAN]);
            assert_eq!(model.remove(USB, &[IFACE_DEVICE.to_owned()]), Change::None);
        }

        #[test]
        fn an_access_point_the_device_lists_early_waits_for_its_object() {
            let mut model = Model::default();
            device(&mut model, WLAN, 2, "wlan0");
            wireless(&mut model, WLAN, "/", &[AP1]);
            assert!(model.access_point_list().access_points.is_empty());
            access_point(&mut model, AP1, "Testnet", 50);
            let aps = model.access_point_list().access_points;
            assert_eq!(aps.len(), 1);
            assert!(!aps[0].active);
        }

        #[test]
        fn removing_an_access_point_drops_it_from_the_list() {
            let mut model = one_wifi();
            model.remove(AP2, &[IFACE_ACCESS_POINT.to_owned()]);
            assert_eq!(model.access_point_list().access_points.len(), 1);
        }

        #[test]
        fn a_changed_signal_for_a_gone_object_does_not_bring_it_back() {
            let mut model = one_wifi();
            model.remove(AP2, &[IFACE_ACCESS_POINT.to_owned()]);
            let change = model.apply_changed(
                AP2,
                IFACE_ACCESS_POINT,
                &props(vec![("Strength", var(31_u8))]),
            );
            assert_eq!(change, Change::None);
            assert_eq!(model.access_point_list().access_points.len(), 1);
        }

        #[test]
        fn devices_sort_by_their_number() {
            let mut model = Model::default();
            device(&mut model, USB, 1, "enp9s0");
            device(&mut model, WLAN, 2, "wlan0");
            let order: Vec<_> = model
                .device_list()
                .devices
                .into_iter()
                .map(|d| d.path)
                .collect();
            assert_eq!(order, [WLAN, USB]);
        }

        #[test]
        fn scan_targets_cover_all_wifi_devices_or_one_known() {
            let wifi = vec![WLAN.to_owned(), USB.to_owned()];
            assert_eq!(scan_targets(&wifi, None), Ok(wifi.clone()));
            assert_eq!(scan_targets(&wifi, Some(USB)), Ok(vec![USB.to_owned()]));
            assert!(scan_targets(&wifi, Some("/no/such")).is_err());
            assert!(scan_targets(&[], None).is_err());
        }

        #[test]
        fn a_scan_works_if_any_device_took_it() {
            assert_eq!(scan_outcome(vec![Err("too soon".into()), Ok(())]), Ok(()));
            assert_eq!(
                scan_outcome(vec![Err("too soon".into()), Err("down".into())]),
                Err("too soon".to_owned())
            );
            assert!(scan_outcome(Vec::new()).is_err());
        }
    }
}
