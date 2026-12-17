//! Built-in `brightness.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<BrightnessState>("brightness.screen"),
    event::<BrightnessState>("brightness.keyboard"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<BrightnessSetArgs, BrightnessSetReply>("brightness.set"),
];

/// Backlight brightness snapshot published on `brightness.screen` and `brightness.keyboard`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BrightnessState {
    /// Brightness from 0 to 1.
    pub value: f64,
    /// Raw hardware brightness value.
    pub raw: u32,
    /// Maximum raw hardware brightness value.
    pub max: u32,
    /// Sysfs backlight or LED device name.
    pub device: String,
}

/// Arguments for `brightness.set`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BrightnessSetArgs {
    /// Target brightness from 0 to 1.
    pub value: f64,
}

/// Reply for `brightness.set`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct BrightnessSetReply {
    /// Whether setting the brightness succeeded.
    pub ok: bool,
    /// Resulting brightness from 0 to 1, if available.
    #[serde(default)]
    pub value: Option<f64>,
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
    fn brightness_screen_validates_and_rejects_missing_field() {
        let valid = json!({
            "value": 0.75,
            "raw": 150,
            "max": 200,
            "device": "intel_backlight"
        });
        assert!(validate_event("brightness.screen", &valid).is_ok());

        let missing = json!({
            "value": 0.75,
            "raw": 150,
            "max": 200
        });
        assert_eq!(
            validate_event("brightness.screen", &missing)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn brightness_keyboard_validates_and_rejects_wrong_type() {
        let valid = json!({
            "value": 0.5,
            "raw": 1,
            "max": 2,
            "device": "tpacpi::kbd_backlight"
        });
        assert!(validate_event("brightness.keyboard", &valid).is_ok());

        let wrong_type = json!({
            "value": 0.5,
            "raw": "1",
            "max": 2,
            "device": "tpacpi::kbd_backlight"
        });
        assert_eq!(
            validate_event("brightness.keyboard", &wrong_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn brightness_set_validates_args_and_reply() {
        assert!(validate_command("brightness.set", &json!({ "value": 0.6 })).is_ok());
        assert_eq!(
            validate_command("brightness.set", &json!({ "value": 0.6, "extra": true }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        for reply in [
            json!({ "ok": true }),
            json!({ "ok": true, "value": 0.6, "error": null }),
            json!({ "ok": false, "value": null, "error": "no device" }),
        ] {
            assert!(validate_reply("brightness.set", &reply).is_ok());
        }
        assert_eq!(
            validate_reply("brightness.set", &json!({ "ok": 1 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
