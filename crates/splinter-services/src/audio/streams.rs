//! Application audio streams: which exist, what they say about themselves, where they are linked
//! and how loud they are. Pure; [`pipewire`](super::pipewire) owns the objects they come from.
//!
//! Streams are `Stream/Output/Audio` (playback) and `Stream/Input/Audio` (capture) nodes. The
//! `.../Internal` classes are what the system itself plays and are left out by the exact match.
//! A stream has no device route, so its volume and mute go to the node's own `Props`.

use std::collections::BTreeMap;

use splinter_ipc::schema::audio::{AudioStream, AudioStreamKind, AudioStreamList};

use super::volume::perceptual_volume;

pub(super) const SET_VOLUME: &str = "audio.stream.set_volume";
pub(super) const SET_MUTE: &str = "audio.stream.set_mute";

/// The kind of stream a media class is, or `None` for anything else.
pub(super) fn stream_kind(media_class: &str) -> Option<AudioStreamKind> {
    match media_class {
        "Stream/Output/Audio" => Some(AudioStreamKind::Playback),
        "Stream/Input/Audio" => Some(AudioStreamKind::Capture),
        _ => None,
    }
}

/// What an application says about itself. Empty values count as missing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct AppProps {
    pub(super) app_name: Option<String>,
    pub(super) app_icon: Option<String>,
    pub(super) binary: Option<String>,
}

impl AppProps {
    /// Reads the `application.*` properties through `get`.
    pub(super) fn read<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Self {
        Self {
            app_name: text(get(*pipewire::keys::APP_NAME)),
            app_icon: text(get(*pipewire::keys::APP_ICON_NAME)),
            binary: text(get(*pipewire::keys::APP_PROCESS_BINARY)),
        }
    }
}

/// The properties of a stream node. They can change while the stream lives: a browser sets
/// `media.name` again with each track.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct StreamProps {
    pub(super) name: String,
    pub(super) description: Option<String>,
    pub(super) media_name: Option<String>,
    /// The client that owns the node. Some applications put their identity there only.
    pub(super) client: Option<u32>,
    pub(super) app: AppProps,
}

impl StreamProps {
    pub(super) fn read<'a>(get: impl Fn(&str) -> Option<&'a str> + Copy) -> Self {
        Self {
            name: get(*pipewire::keys::NODE_NAME)
                .unwrap_or_default()
                .to_owned(),
            description: text(get(*pipewire::keys::NODE_DESCRIPTION)),
            media_name: text(get(*pipewire::keys::MEDIA_NAME)),
            client: get(*pipewire::keys::CLIENT_ID).and_then(|id| id.parse().ok()),
            app: AppProps::read(get),
        }
    }
}

fn text(value: Option<&str>) -> Option<String> {
    value.filter(|value| !value.is_empty()).map(str::to_owned)
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    kind: AudioStreamKind,
    props: StreamProps,
    /// Perceptual. A stream that never reports a volume is shown at full, unlike a device: it is
    /// what the application plays at, so 0 would say that it is silent.
    volume: f64,
    muted: bool,
}

/// The streams, and what is needed to say where each one goes.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct StreamState {
    streams: BTreeMap<u32, Entry>,
    /// Link id to the nodes it joins: output (where the sound comes from), input (where it goes).
    links: BTreeMap<u32, (u32, u32)>,
    clients: BTreeMap<u32, AppProps>,
}

impl StreamState {
    /// Adds a stream, or replaces its properties. Volume and mute stay.
    pub(super) fn set_stream(&mut self, id: u32, kind: AudioStreamKind, props: StreamProps) {
        match self.streams.get_mut(&id) {
            Some(entry) => {
                entry.kind = kind;
                entry.props = props;
            }
            None => {
                self.streams.insert(
                    id,
                    Entry {
                        kind,
                        props,
                        volume: 1.0,
                        muted: false,
                    },
                );
            }
        }
    }

    /// Replaces the properties of a known stream.
    pub(super) fn set_props(&mut self, id: u32, props: StreamProps) {
        if let Some(entry) = self.streams.get_mut(&id) {
            // A name that went missing keeps the old one: it is always present on the node.
            let name = if props.name.is_empty() {
                std::mem::take(&mut entry.props.name)
            } else {
                props.name.clone()
            };
            entry.props = StreamProps { name, ..props };
        }
    }

    /// What a `Props` param said about a known stream. Absent parts stay as they were.
    pub(super) fn set_levels(&mut self, id: u32, linear: Option<f32>, muted: Option<bool>) {
        if let Some(entry) = self.streams.get_mut(&id) {
            if let Some(linear) = linear {
                entry.volume = perceptual_volume(linear);
            }
            if let Some(muted) = muted {
                entry.muted = muted;
            }
        }
    }

    pub(super) fn set_link(&mut self, id: u32, output: u32, input: u32) {
        self.links.insert(id, (output, input));
    }

    pub(super) fn set_client(&mut self, id: u32, app: AppProps) {
        self.clients.insert(id, app);
    }

    /// Forgets a stream, link or client by global id. Returns whether it was known.
    pub(super) fn remove(&mut self, id: u32) -> bool {
        let streams = self.streams.remove(&id).is_some();
        let links = self.links.remove(&id).is_some();
        let clients = self.clients.remove(&id).is_some();
        streams || links || clients
    }

    /// Builds `audio.streams`, ordered by id. `is_device` says whether a node is on
    /// `audio.sinks` or `audio.sources`.
    pub fn snapshot(&self, is_device: impl Fn(u32) -> bool) -> AudioStreamList {
        let streams = self
            .streams
            .iter()
            .map(|(&id, entry)| {
                let client = entry
                    .props
                    .client
                    .and_then(|client| self.clients.get(&client));
                let app = &entry.props.app;
                let pick = |own: &Option<String>, theirs: fn(&AppProps) -> &Option<String>| {
                    own.clone()
                        .or_else(|| client.and_then(|client| theirs(client).clone()))
                };
                AudioStream {
                    id,
                    name: entry.props.name.clone(),
                    description: entry.props.description.clone(),
                    kind: entry.kind,
                    app_name: pick(&app.app_name, |app| &app.app_name),
                    app_icon: pick(&app.app_icon, |app| &app.app_icon),
                    binary: pick(&app.binary, |app| &app.binary),
                    media_name: entry.props.media_name.clone(),
                    volume: entry.volume,
                    muted: entry.muted,
                    target_id: self.target(id, entry.kind, &is_device),
                }
            })
            .collect();
        AudioStreamList { streams }
    }

    /// The device at the other end of the stream's first link that goes to one. A playback stream
    /// is the output end of its links; a capture stream the input end, and what it records is on
    /// the other side, which for a sink's monitor is the sink.
    fn target(
        &self,
        id: u32,
        kind: AudioStreamKind,
        is_device: &impl Fn(u32) -> bool,
    ) -> Option<u32> {
        self.links
            .values()
            .filter_map(|&(output, input)| match kind {
                AudioStreamKind::Playback => (output == id).then_some(input),
                AudioStreamKind::Capture => (input == id).then_some(output),
            })
            .find(|&node| is_device(node))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(name: &str) -> StreamProps {
        StreamProps {
            name: name.to_owned(),
            ..StreamProps::default()
        }
    }

    fn state() -> StreamState {
        let mut state = StreamState::default();
        state.set_stream(10, AudioStreamKind::Playback, props("Playback"));
        state.set_stream(11, AudioStreamKind::Capture, props("Capture"));
        state
    }

    fn devices(ids: &'static [u32]) -> impl Fn(u32) -> bool {
        move |id| ids.contains(&id)
    }

    #[test]
    fn only_plain_streams_count() {
        assert_eq!(
            stream_kind("Stream/Output/Audio"),
            Some(AudioStreamKind::Playback)
        );
        assert_eq!(
            stream_kind("Stream/Input/Audio"),
            Some(AudioStreamKind::Capture)
        );
        assert_eq!(stream_kind("Stream/Output/Audio/Internal"), None);
        assert_eq!(stream_kind("Stream/Input/Audio/Internal"), None);
        assert_eq!(stream_kind("Audio/Sink"), None);
        assert_eq!(stream_kind("Stream/Output/Video"), None);
    }

    #[test]
    fn streams_come_and_go_by_id() {
        let mut state = state();
        let list = state.snapshot(devices(&[]));
        assert_eq!(
            list.streams
                .iter()
                .map(|stream| stream.id)
                .collect::<Vec<_>>(),
            [10, 11]
        );
        assert!(state.remove(10));
        assert!(!state.remove(10));
        assert_eq!(state.snapshot(devices(&[])).streams.len(), 1);
    }

    #[test]
    fn properties_come_from_the_node_then_the_client() {
        let mut state = StreamState::default();
        let mut own = props("Playback");
        own.client = Some(5);
        own.app.app_name = Some(String::from("Player"));
        own.media_name = Some(String::from("Track one"));
        state.set_stream(10, AudioStreamKind::Playback, own);
        state.set_client(
            5,
            AppProps {
                app_name: Some(String::from("Client name")),
                app_icon: Some(String::from("player-icon")),
                binary: Some(String::from("player")),
            },
        );
        let stream = &state.snapshot(devices(&[])).streams[0];
        assert_eq!(stream.app_name.as_deref(), Some("Player"));
        assert_eq!(stream.app_icon.as_deref(), Some("player-icon"));
        assert_eq!(stream.binary.as_deref(), Some("player"));
        assert_eq!(stream.media_name.as_deref(), Some("Track one"));

        // The client leaving takes its fallback with it.
        state.remove(5);
        let stream = &state.snapshot(devices(&[])).streams[0];
        assert_eq!(stream.app_icon, None);
    }

    #[test]
    fn read_properties_skip_empty_values() {
        let dict = |key: &str| match key {
            "node.name" => Some("Playback"),
            "application.name" => Some(""),
            "application.process.binary" => Some("player"),
            "media.name" => Some("Song"),
            "client.id" => Some("42"),
            _ => None,
        };
        let read = StreamProps::read(dict);
        assert_eq!(read.name, "Playback");
        assert_eq!(read.app.app_name, None);
        assert_eq!(read.app.binary.as_deref(), Some("player"));
        assert_eq!(read.media_name.as_deref(), Some("Song"));
        assert_eq!(read.client, Some(42));
        assert_eq!(StreamProps::read(|_| Some("x")).client, None);
    }

    #[test]
    fn a_renamed_stream_changes_and_keeps_its_levels() {
        let mut state = state();
        state.set_levels(10, Some(0.125), Some(true));
        let before = state.snapshot(devices(&[]));

        let mut renamed = props("Playback");
        renamed.media_name = Some(String::from("Track two"));
        state.set_props(10, renamed.clone());
        let after = state.snapshot(devices(&[]));
        assert_ne!(before, after);
        assert_eq!(after.streams[0].media_name.as_deref(), Some("Track two"));
        assert!((after.streams[0].volume - 0.5).abs() < 1e-9);
        assert!(after.streams[0].muted);

        // The same properties again change nothing.
        state.set_props(10, renamed);
        assert_eq!(state.snapshot(devices(&[])), after);

        // Info for a gone stream, or without a name, doesn't invent or erase anything.
        state.set_props(99, props("x"));
        state.set_props(10, StreamProps::default());
        assert_eq!(state.snapshot(devices(&[])).streams.len(), 2);
        assert_eq!(state.snapshot(devices(&[])).streams[0].name, "Playback");
    }

    #[test]
    fn volume_is_perceptual_and_parts_stay() {
        let mut state = state();
        assert_eq!(state.snapshot(devices(&[])).streams[0].volume, 1.0);
        state.set_levels(10, Some(0.125), None);
        state.set_levels(10, None, Some(true));
        let stream = &state.snapshot(devices(&[])).streams[0];
        assert!((stream.volume - 0.5).abs() < 1e-9);
        assert!(stream.muted);
        state.set_levels(10, Some(f32::INFINITY), None);
        assert!(state.snapshot(devices(&[])).streams[0].volume.is_finite());
        state.set_levels(99, Some(0.5), Some(true));
    }

    #[test]
    fn playback_targets_its_sink() {
        let mut state = state();
        state.set_link(20, 10, 1);
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, Some(1));
    }

    #[test]
    fn capture_targets_a_source_or_a_sink_monitor() {
        let mut state = state();
        state.set_link(20, 2, 11);
        assert_eq!(state.snapshot(devices(&[2])).streams[1].target_id, Some(2));
        // The capture stream is not the target of the playback one next to it.
        assert_eq!(state.snapshot(devices(&[2])).streams[0].target_id, None);
    }

    #[test]
    fn unlinked_or_foreign_links_have_no_target() {
        let mut state = state();
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, None);

        // A filter chain is on neither list.
        state.set_link(20, 10, 77);
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, None);

        // A device further along the links is not the target, only the next node is.
        state.set_link(21, 77, 1);
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, None);

        // A link to a device wins over one to a filter, whatever order they came in.
        state.set_link(22, 10, 1);
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, Some(1));

        // Removing the link unlinks the stream.
        assert!(state.remove(22));
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, None);
    }

    #[test]
    fn target_follows_the_device_lists() {
        let mut state = state();
        state.set_link(20, 10, 1);
        assert_eq!(state.snapshot(devices(&[])).streams[0].target_id, None);
        assert_eq!(state.snapshot(devices(&[1])).streams[0].target_id, Some(1));
    }
}
