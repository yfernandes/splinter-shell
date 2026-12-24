//! The BlueZ side of the D-Bus: names, the proxies the commands call, and how property
//! dictionaries become reducer input.
//!
//! BlueZ has one `ObjectManager` at `/` and one object per adapter and device, with interfaces
//! that come and go. The state side therefore keeps no proxy per object: it reads the manager once
//! and follows its signals plus one `PropertiesChanged` match for the whole `/org/bluez` tree.
//! That needs only `zbus::fdo::ObjectManagerProxy` and `zbus::fdo::PropertiesChanged`;
//! `zbus-xmlgen` skips `org.freedesktop.DBus.*` interfaces.
//!
//! The commands use the two generated proxies below. They are built per call, with the daemon's
//! unique name as destination and the object's path, so they never start `bluetoothd`.

use zbus::Variant;
use zbus::proxy;

use super::reducer::{
    AdapterProperties, BatteryProperties, BluetoothInterface, DeviceProperties, InterfaceProperties,
};

/// The well-known name of the daemon.
pub const BLUEZ: &str = "org.bluez";
/// Where BlueZ puts every adapter and device.
pub const NAMESPACE: &str = "/org/bluez";
/// Where BlueZ exports its `ObjectManager`.
pub const MANAGER_PATH: &str = "/";

// Generated with `zbus-xmlgen 6.0.2` from the live system bus, by read-only introspection:
//
//     zbus-xmlgen system org.bluez /org/bluez/<adapter>
//     zbus-xmlgen system org.bluez /org/bluez/<adapter>/dev_<address>
//
// Trimmed to the calls the commands make; `default_path` is dropped because the path is always
// the object being acted on.

/// `org.bluez.Adapter1`: one Bluetooth radio.
#[proxy(interface = "org.bluez.Adapter1", default_service = "org.bluez")]
pub trait Adapter1 {
    /// StartDiscovery method
    fn start_discovery(&self) -> zbus::Result<()>;

    /// StopDiscovery method
    fn stop_discovery(&self) -> zbus::Result<()>;

    /// RemoveDevice method
    fn remove_device(&self, device: &zbus::ObjectPath<'_>) -> zbus::Result<()>;

    /// Powered property
    #[zbus(property)]
    fn set_powered(&self, value: bool) -> zbus::Result<()>;
}

/// `org.bluez.Device1`: one remote device.
#[proxy(interface = "org.bluez.Device1", default_service = "org.bluez")]
pub trait Device1 {
    /// Disconnect method
    fn disconnect(&self) -> zbus::Result<()>;

    /// Connect method
    fn connect(&self) -> zbus::Result<()>;

    /// Pair method
    fn pair(&self) -> zbus::Result<()>;

    /// CancelPairing method
    fn cancel_pairing(&self) -> zbus::Result<()>;
}

/// The interface a BlueZ interface name stands for, or `None` for the ones the service ignores
/// (`AgentManager1`, `GattManager1`, `MediaControl1` and so on).
pub fn interface_kind(name: &str) -> Option<BluetoothInterface> {
    match name {
        "org.bluez.Adapter1" => Some(BluetoothInterface::Adapter),
        "org.bluez.Device1" => Some(BluetoothInterface::Device),
        "org.bluez.Battery1" => Some(BluetoothInterface::Battery),
        _ => None,
    }
}

/// Reads the properties of a known interface from a D-Bus dictionary.
///
/// Properties that are missing, of another type or not carried by the reducer (`RSSI`,
/// `ManufacturerData`, `UUIDs`...) are left out, so an update that only carries those decodes to
/// nothing and changes nothing.
pub fn decode<'a, 'v: 'a>(
    kind: BluetoothInterface,
    properties: impl IntoIterator<Item = (&'a str, &'a Variant<'v>)>,
) -> InterfaceProperties {
    match kind {
        BluetoothInterface::Adapter => {
            let mut out = AdapterProperties::default();
            for (name, value) in properties {
                match name {
                    "Address" => out.address = text(value),
                    "Alias" => out.alias = text(value),
                    "Powered" => out.powered = flag(value),
                    "Discovering" => out.discovering = flag(value),
                    "Discoverable" => out.discoverable = flag(value),
                    _ => {}
                }
            }
            InterfaceProperties::Adapter(out)
        }
        BluetoothInterface::Device => {
            let mut out = DeviceProperties::default();
            for (name, value) in properties {
                match name {
                    "Address" => out.address = text(value),
                    "Alias" => out.alias = text(value),
                    "Icon" => out.icon = text(value),
                    "Connected" => out.connected = flag(value),
                    "Paired" => out.paired = flag(value),
                    _ => {}
                }
            }
            InterfaceProperties::Device(out)
        }
        BluetoothInterface::Battery => {
            let mut out = BatteryProperties::default();
            for (name, value) in properties {
                if name == "Percentage" {
                    out.percentage = value.downcast_ref::<u8>().ok();
                }
            }
            InterfaceProperties::Battery(out)
        }
    }
}

fn text(value: &Variant<'_>) -> Option<String> {
    value.downcast_ref::<&str>().ok().map(str::to_owned)
}

fn flag(value: &Variant<'_>) -> Option<bool> {
    value.downcast_ref::<bool>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs<'a>(
        items: &'a [(&'a str, Variant<'a>)],
    ) -> impl Iterator<Item = (&'a str, &'a Variant<'a>)> {
        items.iter().map(|(name, value)| (*name, value))
    }

    #[test]
    fn knows_the_three_interfaces() {
        assert_eq!(
            interface_kind("org.bluez.Adapter1"),
            Some(BluetoothInterface::Adapter)
        );
        assert_eq!(
            interface_kind("org.bluez.Device1"),
            Some(BluetoothInterface::Device)
        );
        assert_eq!(
            interface_kind("org.bluez.Battery1"),
            Some(BluetoothInterface::Battery)
        );
        assert_eq!(interface_kind("org.bluez.GattManager1"), None);
        assert_eq!(interface_kind("org.freedesktop.DBus.Properties"), None);
    }

    #[test]
    fn decodes_a_device() {
        let items = [
            ("Alias", Variant::from("Speaker")),
            ("Connected", Variant::from(true)),
            ("Paired", Variant::from(false)),
            ("Icon", Variant::from("audio-card")),
            ("RSSI", Variant::from(-60_i16)),
        ];
        assert_eq!(
            decode(BluetoothInterface::Device, pairs(&items)),
            InterfaceProperties::Device(DeviceProperties {
                alias: Some("Speaker".into()),
                connected: Some(true),
                paired: Some(false),
                icon: Some("audio-card".into()),
                address: None,
            })
        );
    }

    #[test]
    fn scan_noise_decodes_to_nothing() {
        let items = [
            ("RSSI", Variant::from(-71_i16)),
            ("ManufacturerData", Variant::from(7_u32)),
        ];
        assert_eq!(
            decode(BluetoothInterface::Device, pairs(&items)),
            InterfaceProperties::Device(DeviceProperties::default())
        );
    }

    #[test]
    fn a_property_of_the_wrong_type_is_left_out() {
        let items = [
            ("Powered", Variant::from("yes")),
            ("Alias", Variant::from(3_u32)),
            ("Discovering", Variant::from(true)),
        ];
        assert_eq!(
            decode(BluetoothInterface::Adapter, pairs(&items)),
            InterfaceProperties::Adapter(AdapterProperties {
                discovering: Some(true),
                ..AdapterProperties::default()
            })
        );
    }

    #[test]
    fn decodes_a_battery_percentage() {
        let items = [("Percentage", Variant::from(57_u8))];
        assert_eq!(
            decode(BluetoothInterface::Battery, pairs(&items)),
            InterfaceProperties::Battery(BatteryProperties {
                percentage: Some(57)
            })
        );
        let wrong = [("Percentage", Variant::from(57_u32))];
        assert_eq!(
            decode(BluetoothInterface::Battery, pairs(&wrong)),
            InterfaceProperties::Battery(BatteryProperties::default())
        );
    }
}
