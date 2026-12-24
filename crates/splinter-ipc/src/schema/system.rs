//! Built-in `system.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<SystemCpu>("system.cpu"),
    event::<SystemMemory>("system.memory"),
    event::<SystemDisk>("system.disk"),
    event::<SystemGpus>("system.gpu"),
    event::<SystemTemps>("system.temps"),
    event::<SystemNetUsage>("system.net_usage"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[];

/// CPU utilization snapshot published on `system.cpu`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemCpu {
    /// Total CPU usage from 0 to 100.
    pub percent: f64,
}

/// System memory usage snapshot published on `system.memory`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemMemory {
    /// Total physical memory in kibibytes.
    pub total_kb: i64,
    /// Available memory in kibibytes.
    pub available_kb: i64,
    /// Used memory in kibibytes.
    pub used_kb: i64,
    /// Memory usage from 0 to 100.
    pub percent: f64,
}

/// Filesystem usage snapshot published on `system.disk`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemDisk {
    /// Mounted filesystem path.
    pub mountpoint: String,
    /// Total capacity in bytes.
    pub total_bytes: i64,
    /// Free capacity in bytes.
    pub free_bytes: i64,
    /// Used capacity in bytes.
    pub used_bytes: i64,
    /// Disk usage from 0 to 100.
    pub percent: f64,
}

/// Maker of a graphics device, from its PCI vendor id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SystemGpuVendor {
    /// AMD (PCI vendor `0x1002`).
    Amd,
    /// NVIDIA (PCI vendor `0x10de`).
    Nvidia,
    /// Intel (PCI vendor `0x8086`).
    Intel,
    /// Any other vendor.
    Other,
}

/// One graphics device. Most figures are optional: which ones exist depends on the kernel
/// driver, and a device that is powered down is not woken up to read them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SystemGpu {
    /// DRM card name (for example `"card1"`). Unique, and stable while the device exists.
    pub id: String,
    /// Kernel name of the parent device: a PCI address (`0000:04:00.0`), a platform device, or
    /// a name such as `nvme0`. Not guaranteed to be the same after a reboot. Matches `device`
    /// on `system.temps`, which links the GPU to its sensors; `id` can be renumbered between
    /// boots.
    #[serde(default)]
    pub device: Option<String>,
    /// Kernel driver bound to the device (for example `"amdgpu"`).
    pub driver: String,
    /// Maker of the device.
    pub vendor: SystemGpuVendor,
    /// Product name, if it could be looked up. Sysfs only has PCI ids, so this can be absent
    /// even for a working device.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether this is the GPU a single-GPU display should show. Exactly one device is
    /// primary when the list is not empty: the one the firmware booted with (`boot_vga`),
    /// else the first device whose driver exposes a usage figure (whether or not a reading is
    /// available right now), else the first by `id`.
    pub primary: bool,
    /// Busy time from 0 to 100, as in `system.cpu`, rounded to one decimal. Absent for drivers that don't expose it
    /// (the proprietary NVIDIA driver, most Intel setups).
    #[serde(default)]
    pub percent: Option<f64>,
    /// Total video memory in bytes, if the driver reports it.
    #[serde(default)]
    pub vram_total_bytes: Option<i64>,
    /// Used video memory in bytes, if the driver reports it.
    #[serde(default)]
    pub vram_used_bytes: Option<i64>,
    /// Temperature in degrees Celsius, rounded to one decimal, if a hwmon sensor is attached to
    /// the device.
    #[serde(default)]
    pub celsius: Option<f64>,
}

/// Graphics devices published on `system.gpu`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemGpus {
    /// Devices ordered by `id`. Empty when the machine has no GPU the service can see.
    pub gpus: Vec<SystemGpu>,
}

/// One hwmon temperature sensor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct SystemTemp {
    /// hwmon chip name (for example `"k10temp"`, `"coretemp"`, `"nvme"`, `"amdgpu"`). Shells
    /// recognise the CPU sensor by chip and label, which differ per vendor.
    pub chip: String,
    /// Sensor label (for example `"Tctl"` or `"Package id 0"`), if the chip has one.
    #[serde(default)]
    pub label: Option<String>,
    /// Kernel name of the parent device: a PCI address (`0000:04:00.0`), a platform device, or
    /// a name such as `nvme0`. Not guaranteed to be the same after a reboot. Tells apart
    /// several chips with the same name, such as two NVMe drives.
    #[serde(default)]
    pub device: Option<String>,
    /// Sensor number on the chip (the `N` of `tempN_input`).
    pub index: u32,
    /// Current temperature in degrees Celsius, rounded to one decimal place.
    pub celsius: f64,
    /// Critical threshold in degrees Celsius, if the chip reports one.
    #[serde(default)]
    pub critical_celsius: Option<f64>,
}

/// Temperature sensors published on `system.temps`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemTemps {
    /// Sensors ordered by chip, device, then index. Empty when the machine has none.
    pub sensors: Vec<SystemTemp>,
}

/// Traffic of one network interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemNetInterface {
    /// Interface name (for example `"wlan0"`).
    pub name: String,
    /// Download rate in bytes per second, averaged since the previous sample.
    pub rx_bytes_per_sec: f64,
    /// Upload rate in bytes per second, averaged since the previous sample.
    pub tx_bytes_per_sec: f64,
    /// Bytes received since the interface appeared (normally since boot), from the kernel.
    pub rx_total_bytes: i64,
    /// Bytes sent since the interface appeared (normally since boot), from the kernel.
    pub tx_total_bytes: i64,
}

/// Network traffic published on `system.net_usage`.
///
/// Totals are the kernel's own counters, so they need no storage and are the same after the
/// shell restarts. Loopback and virtual interfaces are not listed or counted.
///
/// The first snapshot comes after the second sample, since a rate needs two. An interface that
/// is new or whose counter went backwards reports rate 0 for its first window. A snapshot that
/// didn't change is not sent again, so a sparkline should sample the cached value on its own
/// timer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SystemNetUsage {
    /// Sum of the download rates of all listed interfaces, in bytes per second.
    pub rx_bytes_per_sec: f64,
    /// Sum of the upload rates of all listed interfaces, in bytes per second.
    pub tx_bytes_per_sec: f64,
    /// Sum of the received bytes of all listed interfaces. Drops when an interface goes away.
    pub rx_total_bytes: i64,
    /// Sum of the sent bytes of all listed interfaces. Drops when an interface goes away.
    pub tx_total_bytes: i64,
    /// Per-interface figures, ordered by name.
    pub interfaces: Vec<SystemNetInterface>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::validate_event;

    #[test]
    fn system_cpu_validates_and_rejects_unknown_field() {
        assert!(validate_event("system.cpu", &json!({ "percent": 12.5 })).is_ok());
        assert_eq!(
            validate_event("system.cpu", &json!({ "percent": 12.5, "cores": 8 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn system_memory_validates_and_rejects_missing_field() {
        let valid = json!({
            "total_kb": 16_384_000,
            "available_kb": 8_192_000,
            "used_kb": 8_192_000,
            "percent": 50.0
        });
        assert!(validate_event("system.memory", &valid).is_ok());

        let missing = json!({
            "total_kb": 16_384_000,
            "available_kb": 8_192_000,
            "used_kb": 8_192_000
        });
        assert_eq!(
            validate_event("system.memory", &missing).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn system_disk_validates_and_rejects_wrong_type() {
        let valid = json!({
            "mountpoint": "/",
            "total_bytes": 500_000_000_000_i64,
            "free_bytes": 250_000_000_000_i64,
            "used_bytes": 250_000_000_000_i64,
            "percent": 50.0
        });
        assert!(validate_event("system.disk", &valid).is_ok());

        let wrong_type = json!({
            "mountpoint": 1,
            "total_bytes": 500_000_000_000_i64,
            "free_bytes": 250_000_000_000_i64,
            "used_bytes": 250_000_000_000_i64,
            "percent": 50.0
        });
        assert_eq!(
            validate_event("system.disk", &wrong_type).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn system_gpu_validates_with_and_without_figures() {
        let full = json!({ "gpus": [{
            "id": "card1", "device": "0000:04:00.0", "driver": "amdgpu", "vendor": "amd", "name": "Example GPU",
            "primary": true, "percent": 18.0,
            "vram_total_bytes": 1_073_741_824_i64, "vram_used_bytes": 611_700_736_i64,
            "celsius": 51.0
        }]});
        assert!(validate_event("system.gpu", &full).is_ok());

        // A driver with no figures at all, and a machine with no GPU.
        let bare = json!({ "gpus": [{
            "id": "card0", "driver": "nvidia", "vendor": "nvidia", "primary": true
        }]});
        assert!(validate_event("system.gpu", &bare).is_ok());
        assert!(validate_event("system.gpu", &json!({ "gpus": [] })).is_ok());
    }

    #[test]
    fn system_gpu_rejects_invalid() {
        let wrong_vendor = json!({ "gpus": [{
            "id": "card0", "driver": "x", "vendor": "ATI", "primary": true
        }]});
        let missing_primary = json!({ "gpus": [{ "id": "card0", "driver": "x", "vendor": "other" }]});
        let fractional_bytes = json!({ "gpus": [{
            "id": "card0", "driver": "x", "vendor": "other", "primary": true,
            "vram_total_bytes": 1.5
        }]});
        for bad in [wrong_vendor, missing_primary, fractional_bytes, json!({})] {
            assert_eq!(
                validate_event("system.gpu", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn system_temps_validates_and_rejects_invalid() {
        let valid = json!({ "sensors": [
            { "chip": "k10temp", "label": "Tctl", "device": "0000:00:18.3", "index": 1,
              "celsius": 53.1, "critical_celsius": 95.0 },
            { "chip": "acpitz", "index": 1, "celsius": 40.0 }
        ]});
        assert!(validate_event("system.temps", &valid).is_ok());
        assert!(validate_event("system.temps", &json!({ "sensors": [] })).is_ok());

        for bad in [
            json!({ "sensors": [{ "chip": "x", "index": 1 }] }),
            json!({ "sensors": [{ "chip": "x", "index": 1, "celsius": "hot" }] }),
            json!({ "sensors": [{ "chip": "x", "index": -1, "celsius": 1.0 }] }),
            json!({ "sensors": [{ "chip": "x", "index": 1, "celsius": 1.0, "max": 2.0 }] }),
            json!({ "sensors": [{ "chip": "x", "index": 1, "celsius": 1.0, "critical": 2.0 }] }),
        ] {
            assert_eq!(
                validate_event("system.temps", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn system_net_usage_validates_and_rejects_invalid() {
        let valid = json!({
                        "rx_bytes_per_sec": 1500.5, "tx_bytes_per_sec": 20.0,
            "rx_total_bytes": 123_456_789_i64, "tx_total_bytes": 9_876_543_i64,
            "interfaces": [{
                "name": "wlan0", "rx_bytes_per_sec": 1500.5, "tx_bytes_per_sec": 20.0,
                "rx_total_bytes": 123_456_789_i64, "tx_total_bytes": 9_876_543_i64
            }]
        });
        assert!(validate_event("system.net_usage", &valid).is_ok());

        let mut no_interfaces = valid.clone();
        no_interfaces["interfaces"] = json!([]);
        assert!(validate_event("system.net_usage", &no_interfaces).is_ok());

        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove("rx_total_bytes");
        let mut stale_field = valid.clone();
        stale_field["interval_ms"] = json!(1000);
        let mut camel = valid.clone();
        camel["interfaces"][0]["rxBytesPerSec"] = json!(1.0);
        for bad in [missing, stale_field, camel] {
            assert_eq!(
                validate_event("system.net_usage", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }
}
