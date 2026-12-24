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
    event::<AudioStreamList>("audio.streams"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<AudioSetVolumeArgs, OkReply>("audio.set_volume"),
    command::<AudioSetMuteArgs, OkReply>("audio.set_mute"),
    command::<AudioSetDefaultArgs, OkReply>("audio.set_default"),
    command::<AudioStreamSetVolumeArgs, OkReply>("audio.stream.set_volume"),
    command::<AudioStreamSetMuteArgs, OkReply>("audio.stream.set_mute"),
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

/// Direction of an application audio stream. Internal stream nodes
/// (PipeWire media class ending in `Audio/Internal`) are not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AudioStreamKind {
    /// The application plays sound (PipeWire `Stream/Output/Audio`).
    Playback,
    /// The application records sound (PipeWire `Stream/Input/Audio`).
    Capture,
}

/// One application audio stream, such as a browser tab playing music or a recorder.
///
/// Every field except `id`, `name`, `kind`, `volume` and `muted` comes from the node's
/// properties, which applications fill in as they please: any of them can be missing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AudioStream {
    /// PipeWire node identifier. Valid for as long as the stream exists: it is the key for
    /// `audio.stream.set_volume` and `audio.stream.set_mute`, and it is not kept across
    /// restarts of the application or of PipeWire.
    pub id: u32,
    /// PipeWire node name. Always present, but often generic (for example `"Playback"`).
    pub name: String,
    /// Human-readable node description (`node.description`), if set.
    #[serde(default)]
    pub description: Option<String>,
    /// Whether the stream plays or records.
    pub kind: AudioStreamKind,
    /// Application name (`application.name`), if the application set one.
    #[serde(default)]
    pub app_name: Option<String>,
    /// Icon name for the application (`application.icon-name`), if set.
    #[serde(default)]
    pub app_icon: Option<String>,
    /// Name of the application's executable (`application.process.binary`), if set. A shell
    /// can fall back to it to find a desktop entry when the other fields are missing.
    #[serde(default)]
    pub binary: Option<String>,
    /// What the application says it is playing or recording (`media.name`), if set.
    #[serde(default)]
    pub media_name: Option<String>,
    /// Perceptual volume, as on `audio.sinks`: 0 is silent, 1 is 100 %, higher is amplified.
    pub volume: f64,
    /// Whether the stream is muted.
    pub muted: bool,
    /// Identifier of the node the stream is linked to, as listed on `audio.sinks` or
    /// `audio.sources`. A playback stream links to a sink; a capture stream to a source, or to
    /// a sink when it records that sink's monitor. Absent while the stream is not linked, and
    /// when the link goes to a node on neither list.
    #[serde(default)]
    pub target_id: Option<u32>,
}

/// Snapshot of application audio streams published on `audio.streams`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioStreamList {
    /// Streams currently known to PipeWire, ordered by `id`.
    pub streams: Vec<AudioStream>,
}

/// Arguments for `audio.stream.set_volume`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioStreamSetVolumeArgs {
    /// Target stream node identifier, from `audio.streams`.
    pub id: u32,
    /// Target perceptual volume: 0 is silent, 1 is 100 %, higher is amplified.
    pub volume: f64,
}

/// Arguments for `audio.stream.set_mute`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioStreamSetMuteArgs {
    /// Target stream node identifier, from `audio.streams`.
    pub id: u32,
    /// Whether the stream should be muted.
    pub muted: bool,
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
    fn audio_streams_validate_with_and_without_metadata() {
        let full = json!({
            "streams": [{
                "id": 61,
                "name": "Playback",
                "description": "Example stream",
                "kind": "playback",
                "app_name": "Player",
                "app_icon": "player",
                "binary": "player",
                "media_name": "Track one",
                "volume": 0.8,
                "muted": false,
                "target_id": 42
            }]
        });
        assert!(validate_event("audio.streams", &full).is_ok());

        // Applications often set none of the optional properties; absent and null both count.
        for bare in [
            json!({ "id": 7, "name": "x", "kind": "capture", "volume": 1.0, "muted": true }),
            json!({
                "id": 7, "name": "x", "kind": "capture", "volume": 1.0, "muted": true,
                "description": null, "app_name": null, "app_icon": null, "binary": null, "media_name": null,
                "target_id": null
            }),
        ] {
            assert!(validate_event("audio.streams", &json!({ "streams": [bare] })).is_ok());
        }
        assert!(validate_event("audio.streams", &json!({ "streams": [] })).is_ok());
    }

    #[test]
    fn audio_streams_reject_invalid() {
        let base = json!({ "id": 7, "name": "x", "kind": "playback", "volume": 1.0, "muted": false });
        let with = |key: &str, value: serde_json::Value| {
            let mut stream = base.clone();
            stream[key] = value;
            json!({ "streams": [stream] })
        };
        for bad in [
            with("kind", json!("output")),
            with("id", json!("7")),
            with("target_id", json!(-1)),
            with("appName", json!("Player")),
            json!({ "streams": [{ "id": 7, "name": "x", "kind": "playback", "volume": 1.0 }] }),
            json!({}),
        ] {
            assert_eq!(
                validate_event("audio.streams", &bad).unwrap_err().code,
                ErrorCode::InvalidPayload
            );
        }
    }

    #[test]
    fn audio_stream_commands_validate_args_and_replies() {
        assert!(
            validate_command("audio.stream.set_volume", &json!({ "id": 61, "volume": 0.5 }))
                .is_ok()
        );
        assert_eq!(
            validate_command("audio.stream.set_volume", &json!({ "id": 61, "volume": "loud" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("audio.stream.set_volume", &json!({ "ok": true })).is_ok());

        assert!(
            validate_command("audio.stream.set_mute", &json!({ "id": 61, "muted": true })).is_ok()
        );
        assert_eq!(
            validate_command(
                "audio.stream.set_mute",
                &json!({ "id": 61, "muted": true, "extra": 1 })
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("audio.stream.set_mute", &json!({ "ok": false })).is_ok());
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
