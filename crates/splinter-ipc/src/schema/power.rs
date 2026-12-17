//! Built-in `power.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<PowerBattery>("power.battery"),
    event::<PowerProfile>("power.profile"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<PowerProfileSetArgs, PowerProfileSetReply>("power.profile.set"),
];

/// Charging state of a UPower battery device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PowerBatteryState {
    /// Battery state could not be determined.
    Unknown,
    /// Battery is actively charging.
    Charging,
    /// Battery is discharging on battery power.
    Discharging,
    /// Battery is empty.
    Empty,
    /// Battery is fully charged.
    Full,
    /// Battery is plugged in and waiting to charge.
    PendingCharge,
    /// Battery is waiting to discharge.
    PendingDischarge,
}

/// Battery state snapshot published on `power.battery`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PowerBattery {
    /// Whether a battery is present.
    pub present: bool,
    /// Current charging state.
    pub state: PowerBatteryState,
    /// Charge level from 0 to 1.
    #[serde(default)]
    pub percent: Option<f64>,
    /// Estimated seconds until full or empty.
    #[serde(default)]
    pub time_to: Option<i64>,
    /// Power draw or charge rate in watts.
    #[serde(default)]
    pub rate_w: Option<f64>,
    /// Whether the system is currently running on battery power.
    pub on_battery: bool,
}

/// Available power profile entry reported by `power-profiles-daemon`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PowerProfileItem {
    /// Profile identifier (for example `"balanced"` or `"power-saver"`).
    pub profile: String,
    /// Backend driver providing the profile.
    pub driver: String,
}

/// Power profile snapshot published on `power.profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PowerProfile {
    /// Currently active power profile name, if known.
    #[serde(default)]
    pub active: Option<String>,
    /// Available power profiles.
    pub profiles: Vec<PowerProfileItem>,
}

/// Arguments for `power.profile.set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PowerProfileSetArgs {
    /// Target power profile name (for example `"power-saver"`).
    pub profile: String,
}

/// Reply for `power.profile.set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PowerProfileSetReply {
    /// Whether the profile change succeeded.
    pub ok: bool,
    /// Profile name that was requested or applied.
    pub profile: String,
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
    fn power_battery_validates_and_rejects_bad_enum_and_camel_case() {
        let valid = json!({
            "present": true,
            "state": "discharging",
            "percent": 0.42,
            "time_to": 3600,
            "rate_w": 7.5,
            "on_battery": true
        });
        assert!(validate_event("power.battery", &valid).is_ok());

        for state in [
            "unknown",
            "charging",
            "discharging",
            "empty",
            "full",
            "pending_charge",
            "pending_discharge",
        ] {
            let payload = json!({
                "present": false,
                "state": state,
                "on_battery": false
            });
            assert!(validate_event("power.battery", &payload).is_ok());
        }

        let with_nulls = json!({
            "present": true,
            "state": "pending_charge",
            "percent": null,
            "time_to": null,
            "rate_w": null,
            "on_battery": false
        });
        assert!(validate_event("power.battery", &with_nulls).is_ok());

        let bad_enum = json!({
            "present": true,
            "state": "trickle",
            "on_battery": false
        });
        assert_eq!(
            validate_event("power.battery", &bad_enum).unwrap_err().code,
            ErrorCode::InvalidPayload
        );

        let camel = json!({
            "present": true,
            "state": "charging",
            "timeTo": 1200,
            "rateW": 15.0,
            "onBattery": false
        });
        assert_eq!(
            validate_event("power.battery", &camel).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn power_profile_validates_optional_active_and_rejects_missing_field() {
        let valid = json!({
            "active": "balanced",
            "profiles": [
                {
                    "profile": "balanced",
                    "driver": "platform_profile"
                }
            ]
        });
        assert!(validate_event("power.profile", &valid).is_ok());

        for payload in [
            json!({ "profiles": [] }),
            json!({ "active": null, "profiles": [] }),
        ] {
            assert!(validate_event("power.profile", &payload).is_ok());
        }

        let missing = json!({ "active": "balanced" });
        assert_eq!(
            validate_event("power.profile", &missing).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn power_profile_set_validates_args_and_reply() {
        assert!(validate_command("power.profile.set", &json!({ "profile": "power-saver" })).is_ok());

        let unknown_field = json!({ "profile": "power-saver", "force": true });
        assert_eq!(
            validate_command("power.profile.set", &unknown_field)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        for reply in [
            json!({ "ok": true, "profile": "power-saver" }),
            json!({ "ok": true, "profile": "power-saver", "error": null }),
            json!({ "ok": false, "profile": "power-saver", "error": "permission denied" }),
        ] {
            assert!(validate_reply("power.profile.set", &reply).is_ok());
        }

        let wrong_type = json!({ "ok": "yes", "profile": "power-saver" });
        assert_eq!(
            validate_reply("power.profile.set", &wrong_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
