//! Pure MPRIS state reducer and metadata/position helpers.

use splinter_ipc::schema::media::{
    MediaActivePlayer, MediaMetadata, MediaPlaybackStatus, MediaPlayer, MediaPlayerList,
};

/// Error returned when trying to activate a player that is not registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownPlayerError;

/// Decoded MPRIS `Metadata` property fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataInput {
    /// Track title (`xesam:title`).
    pub title: Option<String>,
    /// Track artists (`xesam:artist`).
    pub artist: Vec<String>,
    /// Album title (`xesam:album`).
    pub album: Option<String>,
    /// Cover art URL or local path (`mpris:artUrl`).
    pub art_url: Option<String>,
    /// Track duration in microseconds (`mpris:length`).
    pub length_us: Option<i64>,
}

/// Partial update to a player's MPRIS properties.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerPropertiesUpdate {
    /// Updated playback status, if present.
    pub playback_status: Option<MediaPlaybackStatus>,
    /// Replacement track metadata, if present.
    pub metadata: Option<MetadataInput>,
    /// Updated playback position in microseconds, if present.
    pub position_us: Option<i64>,
}

/// Maps an MPRIS `PlaybackStatus` string to [`MediaPlaybackStatus`].
pub fn parse_playback_status(status: &str) -> MediaPlaybackStatus {
    match status {
        "Playing" => MediaPlaybackStatus::Playing,
        "Paused" => MediaPlaybackStatus::Paused,
        _ => MediaPlaybackStatus::Stopped,
    }
}

/// Returns the canonical MPRIS `PlaybackStatus` string for a [`MediaPlaybackStatus`].
pub fn mpris_playback_status_name(status: MediaPlaybackStatus) -> &'static str {
    match status {
        MediaPlaybackStatus::Playing => "Playing",
        MediaPlaybackStatus::Paused => "Paused",
        MediaPlaybackStatus::Stopped => "Stopped",
    }
}

/// Converts decoded MPRIS metadata fields into a [`MediaMetadata`] payload.
pub fn parse_metadata(input: &MetadataInput) -> MediaMetadata {
    MediaMetadata {
        title: input.title.clone(),
        artist: input.artist.first().cloned(),
        album: input.album.clone(),
        art_url: input.art_url.clone(),
        length_us: input.length_us,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct PlayerEntry {
    bus_name: String,
    status: MediaPlaybackStatus,
    metadata: MediaMetadata,
    position_us: i64,
    position_updated_at_us: i64,
    /// MPRIS `Rate`: how fast the position advances while playing.
    rate: f64,
}

/// A usable playback rate. Players report 0, negative or odd values; those count as normal speed
/// rather than freezing or reversing the position.
fn sanitize_rate(rate: f64) -> f64 {
    if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    }
}

impl PlayerEntry {
    fn new(bus_name: String, now_us: i64) -> Self {
        Self {
            bus_name,
            status: MediaPlaybackStatus::Stopped,
            metadata: MediaMetadata {
                title: None,
                artist: None,
                album: None,
                art_url: None,
                length_us: None,
            },
            position_us: 0,
            position_updated_at_us: now_us,
            rate: 1.0,
        }
    }

    fn effective_position_us(&self, now_us: i64) -> i64 {
        let raw = if self.status == MediaPlaybackStatus::Playing {
            let elapsed = now_us.saturating_sub(self.position_updated_at_us).max(0);
            // A float cast saturates, so a huge rate can't overflow.
            self.position_us
                .saturating_add((elapsed as f64 * self.rate) as i64)
        } else {
            self.position_us
        };

        let non_negative = raw.max(0);
        match self.metadata.length_us {
            Some(length_us) => non_negative.min(length_us.max(0)),
            None => non_negative,
        }
    }
}

/// Pure state machine tracking discovered MPRIS players and the active selection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MprisState {
    players: Vec<PlayerEntry>,
    active_bus_name: Option<String>,
    manual_active: bool,
}

impl MprisState {
    /// Creates an empty MPRIS state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the D-Bus name of the currently active player, if any.
    pub fn active_bus_name(&self) -> Option<&str> {
        self.active_bus_name.as_deref()
    }

    /// Registers a player in arrival order. Returns `false` if it already exists.
    pub fn add_player(&mut self, bus_name: impl Into<String>, now_us: i64) -> bool {
        let bus_name = bus_name.into();
        if self.players.iter().any(|p| p.bus_name == bus_name) {
            return false;
        }

        self.players.push(PlayerEntry::new(bus_name, now_us));
        self.choose_active_player();
        true
    }

    /// Applies a partial property update to an existing player. Returns whether state changed.
    pub fn update_player(
        &mut self,
        bus_name: &str,
        update: PlayerPropertiesUpdate,
        now_us: i64,
    ) -> bool {
        let Some(entry) = self.players.iter_mut().find(|p| p.bus_name == bus_name) else {
            return false;
        };

        let old_status = entry.status;
        let old_metadata = entry.metadata.clone();
        let old_position_us = entry.position_us;
        let old_playing_anchor = if old_status == MediaPlaybackStatus::Playing {
            Some(entry.position_updated_at_us)
        } else {
            None
        };
        let old_active = self.active_bus_name.clone();

        let mut track_changed = false;
        if let Some(metadata) = update.metadata {
            let metadata = parse_metadata(&metadata);
            track_changed = metadata != entry.metadata;
            entry.metadata = metadata;
        }

        let new_status = update.playback_status.unwrap_or(old_status);
        let was_playing = old_status == MediaPlaybackStatus::Playing;
        let is_playing = new_status == MediaPlaybackStatus::Playing;
        let stopped = new_status == MediaPlaybackStatus::Stopped;

        if let Some(pos_us) = update.position_us {
            entry.position_us = pos_us.max(0);
            entry.position_updated_at_us = now_us;
        } else if track_changed || stopped {
            // MPRIS restarts a stopped track from the beginning, and a new track starts at 0
            // unless the player reports a position with it.
            entry.position_us = 0;
            entry.position_updated_at_us = now_us;
        } else if was_playing && !is_playing {
            entry.position_us = entry.effective_position_us(now_us);
            entry.position_updated_at_us = now_us;
        } else if !was_playing && is_playing {
            entry.position_us = entry.position_us.max(0);
            entry.position_updated_at_us = now_us;
        }

        entry.status = new_status;

        let new_playing_anchor = if entry.status == MediaPlaybackStatus::Playing {
            Some(entry.position_updated_at_us)
        } else {
            None
        };

        let entry_changed = entry.status != old_status
            || entry.metadata != old_metadata
            || entry.position_us != old_position_us
            || new_playing_anchor != old_playing_anchor;

        self.choose_active_player();

        entry_changed || self.active_bus_name != old_active
    }

    /// Whether any player is playing, which is when its position moves without a signal.
    pub fn any_playing(&self) -> bool {
        self.playing().next().is_some()
    }

    /// The players that are playing.
    pub fn playing(&self) -> impl Iterator<Item = &str> {
        self.players
            .iter()
            .filter(|p| p.status == MediaPlaybackStatus::Playing)
            .map(|p| p.bus_name.as_str())
    }

    /// Sets a player's playback rate from `now_us` on, keeping the position it has reached.
    /// Returns whether the rate changed.
    pub fn set_rate(&mut self, bus_name: &str, rate: f64, now_us: i64) -> bool {
        let Some(entry) = self.players.iter_mut().find(|p| p.bus_name == bus_name) else {
            return false;
        };
        let rate = sanitize_rate(rate);
        if entry.rate == rate {
            return false;
        }
        entry.position_us = entry.effective_position_us(now_us);
        entry.position_updated_at_us = now_us;
        entry.rate = rate;
        true
    }

    /// Removes a player by D-Bus name. Returns `false` if it was not present.
    pub fn remove_player(&mut self, bus_name: &str) -> bool {
        let Some(pos) = self.players.iter().position(|p| p.bus_name == bus_name) else {
            return false;
        };

        self.players.remove(pos);

        if self.active_bus_name.as_deref() == Some(bus_name) {
            self.active_bus_name = None;
            self.manual_active = false;
        }

        self.choose_active_player();
        true
    }

    /// Manually selects the active player, or clears the active player when `None`.
    pub fn set_active(&mut self, bus_name: Option<&str>) -> Result<bool, UnknownPlayerError> {
        let old_active = self.active_bus_name.clone();

        match bus_name {
            Some(name) => {
                if !self.players.iter().any(|p| p.bus_name == name) {
                    return Err(UnknownPlayerError);
                }
                self.active_bus_name = Some(name.to_owned());
                self.manual_active = true;
            }
            None => {
                // As in zig: no player is active until the next player event chooses one.
                self.active_bus_name = None;
                self.manual_active = false;
            }
        }

        Ok(self.active_bus_name != old_active)
    }

    /// Produces the `media.players` snapshot payload at timestamp `now_us`.
    pub fn players_payload(&self, now_us: i64) -> MediaPlayerList {
        MediaPlayerList {
            players: self
                .players
                .iter()
                .map(|p| MediaPlayer {
                    bus_name: p.bus_name.clone(),
                    playback_status: p.status,
                    metadata: p.metadata.clone(),
                    position_us: p.effective_position_us(now_us),
                })
                .collect(),
        }
    }

    /// Produces the `media.active` payload.
    pub fn active_payload(&self) -> MediaActivePlayer {
        MediaActivePlayer {
            bus_name: self.active_bus_name.clone(),
        }
    }

    fn choose_active_player(&mut self) {
        if self.manual_active {
            if let Some(active) = &self.active_bus_name
                && self.players.iter().any(|p| &p.bus_name == active)
            {
                return;
            }
            self.manual_active = false;
        }

        if let Some(playing) = self
            .players
            .iter()
            .find(|p| p.status == MediaPlaybackStatus::Playing)
        {
            self.active_bus_name = Some(playing.bus_name.clone());
            return;
        }

        if let Some(active) = &self.active_bus_name
            && self.players.iter().any(|p| &p.bus_name == active)
        {
            return;
        }

        self.active_bus_name = self.players.first().map(|p| p.bus_name.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_status_from_string() {
        assert_eq!(
            parse_playback_status("Playing"),
            MediaPlaybackStatus::Playing
        );
        assert_eq!(parse_playback_status("Paused"), MediaPlaybackStatus::Paused);
        assert_eq!(
            parse_playback_status("Stopped"),
            MediaPlaybackStatus::Stopped
        );
        assert_eq!(
            parse_playback_status("unknown"),
            MediaPlaybackStatus::Stopped
        );
    }

    #[test]
    fn playback_status_round_trips() {
        for status in [
            MediaPlaybackStatus::Playing,
            MediaPlaybackStatus::Paused,
            MediaPlaybackStatus::Stopped,
        ] {
            assert_eq!(
                parse_playback_status(mpris_playback_status_name(status)),
                status
            );
        }
    }

    #[test]
    fn playing_player_wins() {
        let mut state = MprisState::new();
        assert!(state.add_player("org.mpris.MediaPlayer2.mpv", 0));
        assert!(state.add_player("org.mpris.MediaPlayer2.spotify", 0));
        assert_eq!(state.active_bus_name(), Some("org.mpris.MediaPlayer2.mpv"));

        assert!(state.update_player(
            "org.mpris.MediaPlayer2.spotify",
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Playing),
                ..Default::default()
            },
            1_000_000,
        ));
        assert_eq!(
            state.active_bus_name(),
            Some("org.mpris.MediaPlayer2.spotify")
        );
    }

    #[test]
    fn manual_choice_sticks_even_when_another_starts_playing() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.mpv", 0);
        state.add_player("org.mpris.MediaPlayer2.spotify", 0);

        assert_eq!(
            state.set_active(Some("org.mpris.MediaPlayer2.spotify")),
            Ok(true)
        );

        assert!(state.update_player(
            "org.mpris.MediaPlayer2.mpv",
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Playing),
                ..Default::default()
            },
            1_000_000,
        ));

        assert_eq!(
            state.active_bus_name(),
            Some("org.mpris.MediaPlayer2.spotify")
        );
    }

    #[test]
    fn choosing_unknown_player_is_refused() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.mpv", 0);

        assert_eq!(
            state.set_active(Some("org.mpris.MediaPlayer2.unknown")),
            Err(UnknownPlayerError)
        );
        assert_eq!(state.active_bus_name(), Some("org.mpris.MediaPlayer2.mpv"));
    }

    #[test]
    fn active_player_leaves_forgets_manual_choice_and_picks_next() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.mpv", 0);
        state.add_player("org.mpris.MediaPlayer2.spotify", 0);
        state.add_player("org.mpris.MediaPlayer2.vlc", 0);

        state.update_player(
            "org.mpris.MediaPlayer2.vlc",
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Playing),
                ..Default::default()
            },
            1_000_000,
        );

        assert_eq!(
            state.set_active(Some("org.mpris.MediaPlayer2.spotify")),
            Ok(true)
        );
        assert_eq!(
            state.active_bus_name(),
            Some("org.mpris.MediaPlayer2.spotify")
        );

        assert!(state.remove_player("org.mpris.MediaPlayer2.spotify"));
        assert_eq!(state.active_bus_name(), Some("org.mpris.MediaPlayer2.vlc"));
        assert_eq!(
            state.active_payload(),
            MediaActivePlayer {
                bus_name: Some("org.mpris.MediaPlayer2.vlc".to_owned()),
            }
        );
    }

    #[test]
    fn metadata_update_replaces_all_fields_and_clears_missing() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.spotify", 0);

        assert!(state.update_player(
            "org.mpris.MediaPlayer2.spotify",
            PlayerPropertiesUpdate {
                metadata: Some(MetadataInput {
                    title: Some("Track One".to_owned()),
                    artist: vec!["First Artist".to_owned(), "Second Artist".to_owned()],
                    album: Some("Album".to_owned()),
                    art_url: Some("file:///cover.png".to_owned()),
                    length_us: Some(120_000_000),
                }),
                ..Default::default()
            },
            0,
        ));

        let list = state.players_payload(0);
        assert_eq!(
            list.players[0].metadata,
            MediaMetadata {
                title: Some("Track One".to_owned()),
                artist: Some("First Artist".to_owned()),
                album: Some("Album".to_owned()),
                art_url: Some("file:///cover.png".to_owned()),
                length_us: Some(120_000_000),
            }
        );

        assert!(state.update_player(
            "org.mpris.MediaPlayer2.spotify",
            PlayerPropertiesUpdate {
                metadata: Some(MetadataInput {
                    title: Some("Track Two".to_owned()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            0,
        ));

        let list = state.players_payload(0);
        assert_eq!(
            list.players[0].metadata,
            MediaMetadata {
                title: Some("Track Two".to_owned()),
                artist: None,
                album: None,
                art_url: None,
                length_us: None,
            }
        );
    }

    #[test]
    fn position_while_playing_paused_and_past_end() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.spotify", 1_000_000);

        state.update_player(
            "org.mpris.MediaPlayer2.spotify",
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Playing),
                metadata: Some(MetadataInput {
                    length_us: Some(10_000_000),
                    ..Default::default()
                }),
                position_us: Some(2_000_000),
            },
            1_000_000,
        );

        assert_eq!(
            state.players_payload(4_000_000).players[0].position_us,
            5_000_000
        );
        assert_eq!(
            state.players_payload(20_000_000).players[0].position_us,
            10_000_000
        );

        state.update_player(
            "org.mpris.MediaPlayer2.spotify",
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Paused),
                ..Default::default()
            },
            6_000_000,
        );

        assert_eq!(
            state.players_payload(6_000_000).players[0].position_us,
            7_000_000
        );
        assert_eq!(
            state.players_payload(50_000_000).players[0].position_us,
            7_000_000
        );
    }

    #[test]
    fn position_follows_the_rate_and_keeps_what_it_reached_when_the_rate_changes() {
        let mut state = MprisState::new();
        let name = "org.mpris.MediaPlayer2.mpv";
        state.add_player(name, 0);
        state.update_player(
            name,
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Playing),
                position_us: Some(0),
                ..Default::default()
            },
            0,
        );
        assert!(state.set_rate(name, 2.0, 1_000_000));
        // One second at normal speed, then two seconds at double speed.
        assert_eq!(
            state.players_payload(3_000_000).players[0].position_us,
            5_000_000
        );
        assert!(!state.set_rate(name, 2.0, 3_000_000));
        // Nonsense rates fall back to normal speed.
        assert!(state.set_rate(name, 0.0, 3_000_000));
        assert_eq!(
            state.players_payload(4_000_000).players[0].position_us,
            6_000_000
        );
        assert!(!state.set_rate(name, f64::NAN, 4_000_000));
        assert!(!state.set_rate("org.mpris.MediaPlayer2.gone", 1.5, 0));
    }

    #[test]
    fn any_playing_follows_the_status() {
        let mut state = MprisState::new();
        let name = "org.mpris.MediaPlayer2.mpv";
        state.add_player(name, 0);
        assert!(!state.any_playing());
        let status = |status| PlayerPropertiesUpdate {
            playback_status: Some(status),
            ..Default::default()
        };
        state.update_player(name, status(MediaPlaybackStatus::Playing), 0);
        assert!(state.any_playing());
        state.update_player(name, status(MediaPlaybackStatus::Paused), 1);
        assert!(!state.any_playing());
    }

    #[test]
    fn position_never_negative_and_no_overflow() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.mpv", 0);

        state.update_player(
            "org.mpris.MediaPlayer2.mpv",
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Playing),
                position_us: Some(-500),
                ..Default::default()
            },
            100,
        );
        assert_eq!(state.players_payload(50).players[0].position_us, 0);

        state.update_player(
            "org.mpris.MediaPlayer2.mpv",
            PlayerPropertiesUpdate {
                position_us: Some(i64::MAX - 10),
                ..Default::default()
            },
            0,
        );
        assert_eq!(state.players_payload(1000).players[0].position_us, i64::MAX);
    }
    #[test]
    fn stopping_or_changing_track_restarts_position() {
        let bus = "org.mpris.MediaPlayer2.mpv";
        let playing_at = |position_us| PlayerPropertiesUpdate {
            playback_status: Some(MediaPlaybackStatus::Playing),
            position_us: Some(position_us),
            ..Default::default()
        };
        let mut state = MprisState::new();
        state.add_player(bus, 0);

        state.update_player(bus, playing_at(45_000_000), 0);
        state.update_player(
            bus,
            PlayerPropertiesUpdate {
                playback_status: Some(MediaPlaybackStatus::Stopped),
                ..Default::default()
            },
            1_000_000,
        );
        assert_eq!(state.players_payload(2_000_000).players[0].position_us, 0);

        state.update_player(bus, playing_at(120_000_000), 2_000_000);
        state.update_player(
            bus,
            PlayerPropertiesUpdate {
                metadata: Some(MetadataInput {
                    title: Some("Next".into()),
                    length_us: Some(30_000_000),
                    ..Default::default()
                }),
                ..Default::default()
            },
            3_000_000,
        );
        assert_eq!(
            state.players_payload(4_000_000).players[0].position_us,
            1_000_000
        );
    }

    #[test]
    fn clearing_the_active_player_leaves_none_active() {
        let mut state = MprisState::new();
        state.add_player("org.mpris.MediaPlayer2.mpv", 0);
        assert_eq!(state.set_active(None), Ok(true));
        assert_eq!(state.active_payload().bus_name, None);
    }
}
