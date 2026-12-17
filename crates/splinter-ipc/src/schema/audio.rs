//! Built-in `audio.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<AudioNodeList>("audio.sinks"),
    event::<AudioNodeList>("audio.sources"),
    event::<AudioDefault>("audio.default"),
    event::<AudioSinkDefault>("audio.sink.default"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<AudioSetVolumeArgs, OkReply>("audio.set_volume"),
    command::<AudioSetMuteArgs, OkReply>("audio.set_mute"),
    command::<AudioSetDefaultArgs, OkReply>("audio.set_default"),
];

/// PipeWire audio sink or source node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioNode {
    /// PipeWire node identifier.
    pub id: u32,
    /// PipeWire node name.
    pub name: String,
    /// Human-readable node nickname.
    pub nick: String,
    /// Perceptual volume: 0 is silent, 1 is 100 %, higher is amplified.
    pub volume: f64,
    /// Whether the node is muted.
    pub muted: bool,
}

/// Snapshot of PipeWire sinks or sources published on `audio.sinks` and `audio.sources`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioNodeList {
    /// Audio nodes in the snapshot.
    pub nodes: Vec<AudioNode>,
}

/// Default sink and source names published on `audio.default`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AudioDefault {
    /// Name of the default audio sink, if any.
    #[serde(default)]
    pub sink: Option<String>,
    /// Name of the default audio source, if any.
    #[serde(default)]
    pub source: Option<String>,
}

/// Default sink volume and mute state published on `audio.sink.default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioSinkDefault {
    /// Volume percentage (`0` to `100`).
    pub volume: u32,
    /// Whether the default sink is muted.
    pub muted: bool,
}

/// Arguments for `audio.set_volume`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioSetVolumeArgs {
    /// Target PipeWire node identifier.
    pub id: u32,
    /// Target perceptual volume: 0 is silent, 1 is 100 %, higher is amplified.
    pub volume: f64,
}

/// Arguments for `audio.set_mute`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioSetMuteArgs {
    /// Target PipeWire node identifier.
    pub id: u32,
    /// Whether the node should be muted.
    pub muted: bool,
}

/// Arguments for `audio.set_default`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioSetDefaultArgs {
    /// PipeWire node name to make default.
    pub name: String,
    /// Node kind (for example `"sink"` or `"source"`).
    pub kind: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn audio_sinks_and_sources_validate_and_reject_invalid() {
        let valid = json!({
            "nodes": [
                {
                    "id": 42,
                    "name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
                    "nick": "Built-in Audio Analog Stereo",
                    "volume": 0.65,
                    "muted": false
                }
            ]
        });
        assert!(validate_event("audio.sinks", &valid).is_ok());
        assert!(validate_event("audio.sources", &valid).is_ok());

        let missing_field = json!({
            "nodes": [
                {
                    "id": 42,
                    "name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
                    "nick": "Built-in Audio Analog Stereo",
                    "volume": 0.65
                }
            ]
        });
        assert_eq!(
            validate_event("audio.sinks", &missing_field)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        let wrong_type = json!({
            "nodes": [
                {
                    "id": "42",
                    "name": "mic",
                    "nick": "Mic",
                    "volume": 1.0,
                    "muted": false
                }
            ]
        });
        assert_eq!(
            validate_event("audio.sources", &wrong_type)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn audio_default_accepts_omitted_null_or_present_fields() {
        for payload in [
            json!({}),
            json!({ "sink": null, "source": null }),
            json!({ "sink": "alsa_output.default", "source": "alsa_input.default" }),
        ] {
            assert!(validate_event("audio.default", &payload).is_ok());
        }

        let extra_field = json!({ "sink": "default", "extra": true });
        assert_eq!(
            validate_event("audio.default", &extra_field)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn audio_sink_default_validates_and_rejects_invalid() {
        let valid = json!({ "volume": 75, "muted": false });
        assert!(validate_event("audio.sink.default", &valid).is_ok());

        let fractional_volume = json!({ "volume": 0.75, "muted": false });
        assert_eq!(
            validate_event("audio.sink.default", &fractional_volume)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn audio_commands_validate_args_and_replies() {
        assert!(
            validate_command("audio.set_volume", &json!({ "id": 42, "volume": 0.5 })).is_ok()
        );
        assert_eq!(
            validate_command("audio.set_volume", &json!({ "id": 42 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("audio.set_volume", &json!({ "ok": true })).is_ok());

        assert!(validate_command("audio.set_mute", &json!({ "id": 42, "muted": true })).is_ok());
        assert_eq!(
            validate_command(
                "audio.set_mute",
                &json!({ "id": 42, "muted": true, "extra": 1 })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("audio.set_mute", &json!({ "ok": false })).is_ok());

        assert!(
            validate_command(
                "audio.set_default",
                &json!({ "name": "alsa_output.default", "kind": "sink" })
            )
            .is_ok()
        );
        assert_eq!(
            validate_command("audio.set_default", &json!({ "name": 123, "kind": "sink" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("audio.set_default", &json!({ "ok": true })).is_ok());
    }

    #[test]
    fn old_camel_case_audio_channels_are_unknown() {
        for channel in ["audio.setVolume", "audio.setMute", "audio.setDefault"] {
            assert_eq!(
                validate_command(channel, &json!({}))
                    .unwrap_err()
                    .code,
                ErrorCode::UnknownCommand
            );
        }
    }
}
