//! Pure BlueZ object-manager reducer for Bluetooth adapters, devices, and batteries.

use std::collections::BTreeMap;

use splinter_ipc::schema::bluetooth::{
    BluetoothAdapter, BluetoothAdapterList, BluetoothDevice, BluetoothDeviceList,
};

/// Normalizes a BlueZ battery percentage (`0..=100`) to `0.0..=1.0`.
pub fn normalize_battery(percent: u8) -> f64 {
    f64::from(percent.min(100)) / 100.0
}

/// Extracts the parent adapter object path from a BlueZ device object path.
pub fn parent_adapter_path(device_path: &str) -> Option<&str> {
    let (prefix, _) = device_path.rsplit_once("/dev_")?;
    if prefix.is_empty() {
        return None;
    }
    Some(prefix)
}

/// Known BlueZ D-Bus interface kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluetoothInterface {
    /// `org.bluez.Adapter1` interface.
    Adapter,
    /// `org.bluez.Device1` interface.
    Device,
    /// `org.bluez.Battery1` interface.
    Battery,
}

/// Decoded properties for `org.bluez.Adapter1`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdapterProperties {
    /// Adapter MAC address (`Address`).
    pub address: Option<String>,
    /// Human-readable adapter alias (`Alias`).
    pub alias: Option<String>,
    /// Whether the adapter radio is powered on (`Powered`).
    pub powered: Option<bool>,
    /// Whether device discovery is active (`Discovering`).
    pub discovering: Option<bool>,
    /// Whether the adapter is discoverable (`Discoverable`).
    pub discoverable: Option<bool>,
}

/// Decoded properties for `org.bluez.Device1`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceProperties {
    /// Device MAC address (`Address`).
    pub address: Option<String>,
    /// Human-readable device alias (`Alias`).
    pub alias: Option<String>,
    /// Freedesktop icon name (`Icon`).
    pub icon: Option<String>,
    /// Whether the device is currently connected (`Connected`).
    pub connected: Option<bool>,
    /// Whether the device is paired (`Paired`).
    pub paired: Option<bool>,
}

/// Decoded properties for `org.bluez.Battery1`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatteryProperties {
    /// Battery charge percentage from 0 to 100 (`Percentage`).
    pub percentage: Option<u8>,
}

/// Decoded properties for a single BlueZ interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterfaceProperties {
    /// Properties for `org.bluez.Adapter1`.
    Adapter(AdapterProperties),
    /// Properties for `org.bluez.Device1`.
    Device(DeviceProperties),
    /// Properties for `org.bluez.Battery1`.
    Battery(BatteryProperties),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct AdapterState {
    address: Option<String>,
    alias: Option<String>,
    powered: bool,
    discovering: bool,
    discoverable: bool,
}

impl AdapterState {
    fn from_properties(props: AdapterProperties) -> Self {
        Self {
            address: props.address,
            alias: props.alias,
            powered: props.powered.unwrap_or(false),
            discovering: props.discovering.unwrap_or(false),
            discoverable: props.discoverable.unwrap_or(false),
        }
    }

    fn apply_properties(&mut self, props: AdapterProperties) -> bool {
        let mut changed = false;
        changed |= set_some(&mut self.address, props.address);
        changed |= set_some(&mut self.alias, props.alias);
        changed |= set(&mut self.powered, props.powered);
        changed |= set(&mut self.discovering, props.discovering);
        changed |= set(&mut self.discoverable, props.discoverable);
        changed
    }

    fn invalidate(&mut self, property: &str) -> bool {
        match property {
            "Address" => self.address.take().is_some(),
            "Alias" => self.alias.take().is_some(),
            "Powered" => std::mem::take(&mut self.powered),
            "Discovering" => std::mem::take(&mut self.discovering),
            "Discoverable" => std::mem::take(&mut self.discoverable),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DeviceState {
    address: Option<String>,
    alias: Option<String>,
    icon: Option<String>,
    connected: bool,
    paired: bool,
}

impl DeviceState {
    fn from_properties(props: DeviceProperties) -> Self {
        Self {
            address: props.address,
            alias: props.alias,
            icon: props.icon,
            connected: props.connected.unwrap_or(false),
            paired: props.paired.unwrap_or(false),
        }
    }

    fn apply_properties(&mut self, props: DeviceProperties) -> bool {
        let mut changed = false;
        changed |= set_some(&mut self.address, props.address);
        changed |= set_some(&mut self.alias, props.alias);
        changed |= set_some(&mut self.icon, props.icon);
        changed |= set(&mut self.connected, props.connected);
        changed |= set(&mut self.paired, props.paired);
        changed
    }

    fn invalidate(&mut self, property: &str) -> bool {
        match property {
            "Address" => self.address.take().is_some(),
            "Alias" => self.alias.take().is_some(),
            "Icon" => self.icon.take().is_some(),
            "Connected" => std::mem::take(&mut self.connected),
            "Paired" => std::mem::take(&mut self.paired),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct BatteryState {
    level: Option<f64>,
}

impl BatteryState {
    fn from_properties(props: BatteryProperties) -> Self {
        Self {
            level: props.percentage.map(normalize_battery),
        }
    }

    fn apply_properties(&mut self, props: BatteryProperties) -> bool {
        let Some(percentage) = props.percentage else {
            return false;
        };
        let next = Some(normalize_battery(percentage));
        if self.level != next {
            self.level = next;
            return true;
        }
        false
    }

    fn invalidate(&mut self, property: &str) -> bool {
        property == "Percentage" && self.level.take().is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct ObjectState {
    adapter: Option<AdapterState>,
    device: Option<DeviceState>,
    battery: Option<BatteryState>,
}

impl ObjectState {
    fn is_empty(&self) -> bool {
        self.adapter.is_none() && self.device.is_none() && self.battery.is_none()
    }
}

/// Reduced BlueZ object-manager state keyed by D-Bus object path.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BluetoothState {
    objects: BTreeMap<String, ObjectState>,
}

impl BluetoothState {
    /// Creates an empty Bluetooth state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies an `InterfacesAdded` update for `path` and returns whether state changed.
    pub fn interfaces_added(
        &mut self,
        path: &str,
        interfaces: impl IntoIterator<Item = InterfaceProperties>,
    ) -> bool {
        let mut iter = interfaces.into_iter().peekable();
        if iter.peek().is_none() {
            return false;
        }

        let obj = self.objects.entry(path.to_owned()).or_default();
        let mut changed = false;

        for iface in iter {
            match iface {
                InterfaceProperties::Adapter(props) => {
                    let next = Some(AdapterState::from_properties(props));
                    if obj.adapter != next {
                        obj.adapter = next;
                        changed = true;
                    }
                }
                InterfaceProperties::Device(props) => {
                    let next = Some(DeviceState::from_properties(props));
                    if obj.device != next {
                        obj.device = next;
                        changed = true;
                    }
                }
                InterfaceProperties::Battery(props) => {
                    let next = Some(BatteryState::from_properties(props));
                    if obj.battery != next {
                        obj.battery = next;
                        changed = true;
                    }
                }
            }
        }

        if obj.is_empty() {
            self.objects.remove(path);
        }

        changed
    }

    /// Applies a partial `PropertiesChanged` update for `path` and returns whether state changed.
    pub fn properties_changed(&mut self, path: &str, properties: InterfaceProperties) -> bool {
        let Some(obj) = self.objects.get_mut(path) else {
            return false;
        };

        match properties {
            InterfaceProperties::Adapter(props) => obj
                .adapter
                .as_mut()
                .is_some_and(|adapter| adapter.apply_properties(props)),
            InterfaceProperties::Device(props) => obj
                .device
                .as_mut()
                .is_some_and(|device| device.apply_properties(props)),
            InterfaceProperties::Battery(props) => obj
                .battery
                .as_mut()
                .is_some_and(|battery| battery.apply_properties(props)),
        }
    }

    /// Forgets the properties `PropertiesChanged` lists as invalidated for `interface` at `path`,
    /// by their BlueZ names (`Icon`, `Alias`, ...), and returns whether state changed.
    ///
    /// Optional values become null and flags become false; unknown names are ignored.
    pub fn properties_invalidated<'a>(
        &mut self,
        path: &str,
        interface: BluetoothInterface,
        properties: impl IntoIterator<Item = &'a str>,
    ) -> bool {
        let Some(obj) = self.objects.get_mut(path) else {
            return false;
        };
        let mut changed = false;
        for property in properties {
            changed |= match interface {
                BluetoothInterface::Adapter => obj
                    .adapter
                    .as_mut()
                    .is_some_and(|adapter| adapter.invalidate(property)),
                BluetoothInterface::Device => obj
                    .device
                    .as_mut()
                    .is_some_and(|device| device.invalidate(property)),
                BluetoothInterface::Battery => obj
                    .battery
                    .as_mut()
                    .is_some_and(|battery| battery.invalidate(property)),
            };
        }
        changed
    }

    /// Applies an `InterfacesRemoved` update for `path` and returns whether state changed.
    pub fn interfaces_removed(
        &mut self,
        path: &str,
        interfaces: impl IntoIterator<Item = BluetoothInterface>,
    ) -> bool {
        let Some(obj) = self.objects.get_mut(path) else {
            return false;
        };

        let mut changed = false;
        for iface in interfaces {
            match iface {
                BluetoothInterface::Adapter => {
                    if obj.adapter.take().is_some() {
                        changed = true;
                    }
                }
                BluetoothInterface::Device => {
                    if obj.device.take().is_some() {
                        changed = true;
                    }
                }
                BluetoothInterface::Battery => {
                    if obj.battery.take().is_some() {
                        changed = true;
                    }
                }
            }
        }

        if obj.is_empty() {
            self.objects.remove(path);
        }

        changed
    }

    /// Builds the `bt.adapters` payload ordered by object path.
    pub fn adapters(&self) -> BluetoothAdapterList {
        let adapters = self
            .objects
            .iter()
            .filter_map(|(path, obj)| {
                let adapter = obj.adapter.as_ref()?;
                Some(BluetoothAdapter {
                    path: path.clone(),
                    address: adapter.address.clone(),
                    alias: adapter.alias.clone(),
                    powered: adapter.powered,
                    discovering: adapter.discovering,
                    discoverable: adapter.discoverable,
                })
            })
            .collect();
        BluetoothAdapterList { adapters }
    }

    /// Builds the `bt.devices` payload ordered by object path.
    pub fn devices(&self) -> BluetoothDeviceList {
        let devices = self
            .objects
            .iter()
            .filter_map(|(path, obj)| {
                let device = obj.device.as_ref()?;
                Some(BluetoothDevice {
                    path: path.clone(),
                    adapter: parent_adapter_path(path).map(str::to_owned),
                    address: device.address.clone(),
                    alias: device.alias.clone(),
                    icon: device.icon.clone(),
                    connected: device.connected,
                    paired: device.paired,
                    battery: obj.battery.as_ref().and_then(|battery| battery.level),
                })
            })
            .collect();
        BluetoothDeviceList { devices }
    }
}

/// Stores `next` if it was sent, and returns whether the value changed.
fn set<T: PartialEq>(target: &mut T, next: Option<T>) -> bool {
    match next {
        Some(value) if *target != value => {
            *target = value;
            true
        }
        _ => false,
    }
}

/// Like [`set`], for a value that can be missing. A missing property keeps the old value.
fn set_some<T: PartialEq>(target: &mut Option<T>, next: Option<T>) -> bool {
    next.is_some() && set(target, Some(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bluez_battery_percentage() {
        assert_eq!(normalize_battery(0), 0.0);
        assert_eq!(normalize_battery(57), 0.57);
        assert_eq!(normalize_battery(100), 1.0);
        assert_eq!(normalize_battery(150), 1.0);
    }

    #[test]
    fn finds_bluez_device_parent_adapter_path() {
        assert_eq!(
            parent_adapter_path("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF"),
            Some("/org/bluez/hci0")
        );
        assert_eq!(parent_adapter_path("/org/bluez/hci0"), None);
        assert_eq!(parent_adapter_path("/dev_AA_BB_CC_DD_EE_FF"), None);
    }

    #[test]
    fn adapter_added_changed_and_removed() {
        let mut state = BluetoothState::new();

        assert!(state.interfaces_added(
            "/org/bluez/hci1",
            [InterfaceProperties::Adapter(AdapterProperties {
                address: Some("22:33:44:55:66:77".into()),
                alias: Some("dongle".into()),
                powered: Some(false),
                discovering: Some(false),
                discoverable: Some(false),
            })],
        ));
        assert!(state.interfaces_added(
            "/org/bluez/hci0",
            [InterfaceProperties::Adapter(AdapterProperties {
                address: Some("11:22:33:44:55:66".into()),
                alias: Some("laptop".into()),
                powered: Some(true),
                discovering: Some(false),
                discoverable: Some(false),
            })],
        ));

        let adapters = state.adapters();
        assert_eq!(
            adapters
                .adapters
                .iter()
                .map(|a| a.path.as_str())
                .collect::<Vec<_>>(),
            vec!["/org/bluez/hci0", "/org/bluez/hci1"]
        );
        assert!(adapters.adapters[0].powered);
        assert_eq!(adapters.adapters[0].alias.as_deref(), Some("laptop"));

        assert!(state.properties_changed(
            "/org/bluez/hci0",
            InterfaceProperties::Adapter(AdapterProperties {
                discovering: Some(true),
                ..Default::default()
            }),
        ));
        assert!(!state.properties_changed(
            "/org/bluez/hci0",
            InterfaceProperties::Adapter(AdapterProperties {
                discovering: Some(true),
                ..Default::default()
            }),
        ));

        let updated = &state.adapters().adapters[0];
        assert_eq!(updated.address.as_deref(), Some("11:22:33:44:55:66"));
        assert!(updated.powered);
        assert!(updated.discovering);
        assert!(!updated.discoverable);

        assert!(state.interfaces_removed("/org/bluez/hci0", [BluetoothInterface::Adapter]));
        assert_eq!(state.adapters().adapters.len(), 1);
        assert_eq!(state.adapters().adapters[0].path, "/org/bluez/hci1");
    }

    #[test]
    fn device_and_battery_added_changed_and_removed() {
        let mut state = BluetoothState::new();
        let dev_path = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

        assert!(state.interfaces_added(
            dev_path,
            [
                InterfaceProperties::Device(DeviceProperties {
                    address: Some("AA:BB:CC:DD:EE:FF".into()),
                    alias: Some("Headphones".into()),
                    icon: Some("audio-headphones".into()),
                    connected: Some(false),
                    paired: Some(true),
                }),
                InterfaceProperties::Battery(BatteryProperties {
                    percentage: Some(80),
                }),
            ],
        ));

        let devices = state.devices();
        assert_eq!(devices.devices.len(), 1);
        assert_eq!(
            devices.devices[0],
            BluetoothDevice {
                path: dev_path.into(),
                adapter: Some("/org/bluez/hci0".into()),
                address: Some("AA:BB:CC:DD:EE:FF".into()),
                alias: Some("Headphones".into()),
                icon: Some("audio-headphones".into()),
                connected: false,
                paired: true,
                battery: Some(0.8),
            }
        );

        assert!(state.properties_changed(
            dev_path,
            InterfaceProperties::Device(DeviceProperties {
                connected: Some(true),
                ..Default::default()
            }),
        ));
        assert!(state.properties_changed(
            dev_path,
            InterfaceProperties::Battery(BatteryProperties {
                percentage: Some(65),
            }),
        ));

        let device = &state.devices().devices[0];
        assert!(device.connected);
        assert!(device.paired);
        assert_eq!(device.battery, Some(0.65));

        assert!(state.interfaces_removed(
            dev_path,
            [BluetoothInterface::Device, BluetoothInterface::Battery]
        ));
        assert!(state.devices().devices.is_empty());
    }

    #[test]
    fn battery_appears_after_device_and_goes_away_again() {
        let mut state = BluetoothState::new();
        let dev_path = "/org/bluez/hci0/dev_11_22_33_44_55_66";

        assert!(state.interfaces_added(
            dev_path,
            [InterfaceProperties::Device(DeviceProperties {
                alias: Some("Mouse".into()),
                connected: Some(true),
                paired: Some(true),
                ..Default::default()
            })],
        ));
        assert_eq!(state.devices().devices[0].battery, None);

        assert!(state.interfaces_added(
            dev_path,
            [InterfaceProperties::Battery(BatteryProperties {
                percentage: Some(42),
            })],
        ));
        assert_eq!(state.devices().devices[0].battery, Some(0.42));
        assert_eq!(state.devices().devices[0].alias.as_deref(), Some("Mouse"));

        assert!(state.interfaces_removed(dev_path, [BluetoothInterface::Battery]));
        assert!(!state.interfaces_removed(dev_path, [BluetoothInterface::Battery]));
        assert_eq!(state.devices().devices.len(), 1);
        assert_eq!(state.devices().devices[0].battery, None);
        assert!(state.devices().devices[0].connected);
    }

    #[test]
    fn unknown_path_or_missing_part_is_ignored() {
        let mut state = BluetoothState::new();
        let dev_path = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

        assert!(!state.properties_changed(
            "/org/bluez/hci0/unknown",
            InterfaceProperties::Device(DeviceProperties {
                connected: Some(true),
                ..Default::default()
            }),
        ));
        assert!(
            !state.interfaces_removed("/org/bluez/hci0/unknown", [BluetoothInterface::Device],)
        );

        assert!(state.interfaces_added(
            dev_path,
            [InterfaceProperties::Device(DeviceProperties {
                alias: Some("Speaker".into()),
                ..Default::default()
            })],
        ));
        assert!(!state.properties_changed(
            dev_path,
            InterfaceProperties::Battery(BatteryProperties {
                percentage: Some(50),
            }),
        ));
        assert!(!state.properties_changed(
            dev_path,
            InterfaceProperties::Adapter(AdapterProperties {
                powered: Some(true),
                ..Default::default()
            }),
        ));
        assert_eq!(state.devices().devices[0].battery, None);
        assert!(state.adapters().adapters.is_empty());
    }

    #[test]
    fn invalidated_properties_are_forgotten() {
        let mut state = BluetoothState::new();
        let dev_path = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";
        state.interfaces_added(
            dev_path,
            [
                InterfaceProperties::Device(DeviceProperties {
                    icon: Some("audio-headphones".into()),
                    connected: Some(true),
                    ..Default::default()
                }),
                InterfaceProperties::Battery(BatteryProperties {
                    percentage: Some(80),
                }),
            ],
        );

        assert!(state.properties_invalidated(
            dev_path,
            BluetoothInterface::Device,
            ["Icon", "Connected", "Bogus"],
        ));
        assert!(state.properties_invalidated(
            dev_path,
            BluetoothInterface::Battery,
            ["Percentage"]
        ));
        let device = &state.devices().devices[0];
        assert_eq!((device.icon.as_deref(), device.connected), (None, false));
        assert_eq!(device.battery, None);

        assert!(!state.properties_invalidated(dev_path, BluetoothInterface::Device, ["Icon"]));
    }
}
