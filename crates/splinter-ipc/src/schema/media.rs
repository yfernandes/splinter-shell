//! Built-in `media.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[
    event::<MediaPlayerList>("media.players"),
    event::<MediaActivePlayer>("media.active"),
];

pub(super) const COMMANDS: &[CommandSpec] = &[
    command::<MediaTransportArgs, OkReply>("media.play_pause"),
    command::<MediaTransportArgs, OkReply>("media.next"),
    command::<MediaTransportArgs, OkReply>("media.previous"),
    command::<MediaSeekArgs, OkReply>("media.seek"),
    command::<MediaSetActiveArgs, OkReply>("media.set_active"),
];

/// MPRIS playback state of a media player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MediaPlaybackStatus {
    /// Player is actively playing media.
    Playing,
    /// Playback is paused.
    Paused,
    /// Playback is stopped.
    Stopped,
}

/// Track metadata reported by an MPRIS player.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct MediaMetadata {
    /// Track title, if known.
    #[serde(default)]
    pub title: Option<String>,
    /// Track artist, if known.
    #[serde(default)]
    pub artist: Option<String>,
    /// Album title, if known.
    #[serde(default)]
    pub album: Option<String>,
    /// Cover art URL or local path, if known.
    #[serde(default)]
    pub art_url: Option<String>,
    /// Track duration in microseconds, if known.
    #[serde(default)]
    pub length_us: Option<i64>,
}

/// State of a single MPRIS media player.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MediaPlayer {
    /// D-Bus well-known or unique name of the player.
    pub bus_name: String,
    /// Current playback status.
    pub playback_status: MediaPlaybackStatus,
    /// Current track metadata.
    pub metadata: MediaMetadata,
    /// Current playback position in microseconds.
    pub position_us: i64,
}

/// Snapshot of available MPRIS media players published on `media.players`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MediaPlayerList {
    /// Currently discovered MPRIS players.
    pub players: Vec<MediaPlayer>,
}

/// Active MPRIS player published on `media.active`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct MediaActivePlayer {
    /// D-Bus name of the active player, if any.
    #[serde(default)]
    pub bus_name: Option<String>,
}

/// Arguments for `media.play_pause`, `media.next`, and `media.previous`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct MediaTransportArgs {
    /// Target player D-Bus name, or `null` for the active player.
    #[serde(default)]
    pub bus_name: Option<String>,
}

/// Arguments for `media.seek`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct MediaSeekArgs {
    /// Target player D-Bus name, or `null` for the active player.
    #[serde(default)]
    pub bus_name: Option<String>,
    /// Relative seek offset in microseconds.
    pub offset_us: i64,
}

/// Arguments for `media.set_active`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct MediaSetActiveArgs {
    /// D-Bus name of the player to activate, or `null` to clear.
    #[serde(default)]
    pub bus_name: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn media_players_event_validates_and_rejects_invalid() {
        let valid = json!({
            "players": [
                {
                    "bus_name": "org.mpris.MediaPlayer2.spotify",
                    "playback_status": "playing",
                    "metadata": {
                        "title": "Song",
                        "artist": "Artist",
                        "album": null,
                        "length_us": 180_000_000
                    },
                    "position_us": 12_000_000
                },
                {
                    "bus_name": "org.mpris.MediaPlayer2.mpv",
                    "playback_status": "paused",
                    "metadata": {},
                    "position_us": 0
                }
            ]
        });
        assert!(validate_event("media.players", &valid).is_ok());

        let unknown_enum = json!({
            "players": [
                {
                    "bus_name": "org.mpris.MediaPlayer2.spotify",
                    "playback_status": "Playing",
                    "metadata": {},
                    "position_us": 0
                }
            ]
        });
        assert_eq!(
            validate_event("media.players", &unknown_enum)
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        // Serde reads a unit variant from `{"playing": null}` too; the bus must not.
        let tagged_enum = json!({
            "players": [
                {
                    "bus_name": "org.mpris.MediaPlayer2.spotify",
                    "playback_status": { "playing": null },
                    "metadata": {},
                    "position_us": 0
                }
            ]
        });
        assert!(validate_event("media.players", &tagged_enum).is_err());
    }

    #[test]
    fn media_active_event_accepts_omitted_null_or_present_bus_name() {
        for payload in [
            json!({}),
            json!({ "bus_name": null }),
            json!({ "bus_name": "org.mpris.MediaPlayer2.spotify" }),
        ] {
            assert!(validate_event("media.active", &payload).is_ok());
        }

        assert_eq!(
            validate_event("media.active", &json!({ "bus_name": 42 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn media_commands_validate_args_and_replies() {
        for cmd in ["media.play_pause", "media.next", "media.previous", "media.set_active"] {
            for payload in [
                json!({}),
                json!({ "bus_name": null }),
                json!({ "bus_name": "org.mpris.MediaPlayer2.spotify" }),
            ] {
                assert!(validate_command(cmd, &payload).is_ok());
            }
            assert!(validate_reply(cmd, &json!({ "ok": true })).is_ok());
        }

        assert_eq!(
            validate_command("media.play_pause", &json!({ "extra": true }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            validate_command("media.next", &json!({ "bus_name": 1 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            validate_command("media.previous", &json!(["org.mpris.MediaPlayer2.mpv"]))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            validate_command("media.set_active", &json!({ "busName": "spotify" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        assert!(
            validate_command(
                "media.seek",
                &json!({ "bus_name": "org.mpris.MediaPlayer2.spotify", "offset_us": -5_000_000 })
            )
            .is_ok()
        );
        assert!(validate_command("media.seek", &json!({ "offset_us": 1_000_000 })).is_ok());
        assert_eq!(
            validate_command("media.seek", &json!({ "bus_name": null }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert!(validate_reply("media.seek", &json!({ "ok": true })).is_ok());
    }

    #[test]
    fn old_non_snake_case_media_channels_are_unknown() {
        for channel in ["media.playpause", "media.setActive"] {
            assert_eq!(
                validate_command(channel, &json!({}))
                    .unwrap_err()
                    .code,
                ErrorCode::UnknownCommand
            );
        }
    }
}
