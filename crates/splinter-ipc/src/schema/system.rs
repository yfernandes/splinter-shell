//! Built-in `system.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<SystemCpu>("system.cpu"),
    event::<SystemMemory>("system.memory"),
    event::<SystemDisk>("system.disk"),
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
}
