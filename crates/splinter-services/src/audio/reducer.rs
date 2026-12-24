//! Pure state reducer for PipeWire audio nodes and defaults.

use std::collections::BTreeMap;

use splinter_ipc::schema::audio::{
    AudioDefault, AudioNode, AudioNodeList, AudioSinkDefault, AudioStreamList,
};

use super::streams::StreamState;
use super::volume::perceptual_volume;

/// Kind of PipeWire audio node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioKind {
    /// Output device.
    Sink,
    /// Input device.
    Source,
    /// Playback or capture stream.
    Stream,
}

/// Decoded PipeWire node property update.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeUpdate {
    /// PipeWire node identifier.
    pub id: u32,
    /// PipeWire node name.
    pub name: String,
    /// Human-readable node nickname.
    pub nick: String,
    /// Node kind.
    pub kind: AudioKind,
    /// Linear PipeWire volume, if provided in this update.
    pub linear_volume: Option<f32>,
    /// Mute state, if provided in this update.
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
struct NodeEntry {
    kind: AudioKind,
    node: AudioNode,
}

/// Pure audio service state indexed by PipeWire node id.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct AudioState {
    nodes: BTreeMap<u32, NodeEntry>,
    default_sink: Option<String>,
    default_source: Option<String>,
    /// Application streams. They live here because their target is one of the nodes above.
    pub(super) streams: StreamState,
}

impl AudioState {
    /// Create an empty audio state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or update a node, returning whether the state changed.
    pub fn update(&mut self, update: NodeUpdate) -> bool {
        let existing = self.nodes.get(&update.id);
        let volume = update
            .linear_volume
            .map(perceptual_volume)
            .unwrap_or_else(|| existing.map_or(0.0, |entry| entry.node.volume));
        let muted = update
            .muted
            .unwrap_or_else(|| existing.is_some_and(|entry| entry.node.muted));

        let next = NodeEntry {
            kind: update.kind,
            node: AudioNode {
                id: update.id,
                name: update.name,
                nick: update.nick,
                volume,
                muted,
            },
        };

        if existing == Some(&next) {
            return false;
        }

        self.nodes.insert(update.id, next);
        true
    }

    /// Remove a node by id, returning whether it was present.
    pub fn remove(&mut self, id: u32) -> bool {
        self.nodes.remove(&id).is_some()
    }

    /// Update the default sink and source names, returning whether either changed.
    pub fn set_defaults(&mut self, sink: Option<String>, source: Option<String>) -> bool {
        if self.default_sink == sink && self.default_source == source {
            return false;
        }
        self.default_sink = sink;
        self.default_source = source;
        true
    }

    /// Build the `audio.sinks` payload ordered by node id.
    pub fn sinks(&self) -> AudioNodeList {
        self.nodes_for_kind(AudioKind::Sink)
    }

    /// Build the `audio.sources` payload ordered by node id.
    pub fn sources(&self) -> AudioNodeList {
        self.nodes_for_kind(AudioKind::Source)
    }

    /// Build the `audio.default` payload.
    pub fn defaults(&self) -> AudioDefault {
        AudioDefault {
            sink: self.default_sink.clone(),
            source: self.default_source.clone(),
        }
    }

    /// Build the `audio.sink.default` payload if the default sink exists.
    pub fn sink_default(&self) -> Option<AudioSinkDefault> {
        let name = self.default_sink.as_deref()?;
        let entry = self
            .nodes
            .values()
            .find(|entry| entry.kind == AudioKind::Sink && entry.node.name == name)?;
        let volume = if entry.node.volume.is_nan() {
            0
        } else {
            (entry.node.volume * 100.0).round().clamp(0.0, 100.0) as u32
        };
        Some(AudioSinkDefault {
            volume,
            muted: entry.node.muted,
        })
    }

    /// Build the `audio.streams` payload ordered by node id.
    pub fn streams(&self) -> AudioStreamList {
        self.streams.snapshot(|id| {
            self.nodes
                .get(&id)
                .is_some_and(|entry| entry.kind != AudioKind::Stream)
        })
    }

    fn nodes_for_kind(&self, kind: AudioKind) -> AudioNodeList {
        let nodes = self
            .nodes
            .values()
            .filter(|entry| entry.kind == kind)
            .map(|entry| entry.node.clone())
            .collect();
        AudioNodeList { nodes }
    }
}

#[cfg(test)]
mod tests {
    use splinter_ipc::schema::audio::{AudioDefault, AudioSinkDefault};

    use super::{AudioKind, AudioState, NodeUpdate};

    fn make_update(
        id: u32,
        name: &str,
        nick: &str,
        kind: AudioKind,
        linear_volume: Option<f32>,
        muted: Option<bool>,
    ) -> NodeUpdate {
        NodeUpdate {
            id,
            name: name.to_string(),
            nick: nick.to_string(),
            kind,
            linear_volume,
            muted,
        }
    }

    #[test]
    fn add_and_update_with_and_without_volume_and_mute() {
        let mut state = AudioState::new();

        assert!(state.update(make_update(
            10,
            "sink.main",
            "Main Sink",
            AudioKind::Sink,
            Some(0.125),
            Some(true),
        )));
        assert_eq!(state.sinks().nodes.len(), 1);
        assert!((state.sinks().nodes[0].volume - 0.5).abs() < 1e-9);
        assert!(state.sinks().nodes[0].muted);

        // Unchanged update returns false.
        assert!(!state.update(make_update(
            10,
            "sink.main",
            "Main Sink",
            AudioKind::Sink,
            Some(0.125),
            Some(true),
        )));

        // Update without volume or mute keeps the old values.
        assert!(state.update(make_update(
            10,
            "sink.main",
            "Renamed Sink",
            AudioKind::Sink,
            None,
            None,
        )));
        let node = &state.sinks().nodes[0];
        assert_eq!(node.nick, "Renamed Sink");
        assert!((node.volume - 0.5).abs() < 1e-9);
        assert!(node.muted);

        // Update with only volume keeps mute; update with only mute keeps volume.
        assert!(state.update(make_update(
            10,
            "sink.main",
            "Renamed Sink",
            AudioKind::Sink,
            Some(1.0),
            None,
        )));
        assert!((state.sinks().nodes[0].volume - 1.0).abs() < 1e-9);
        assert!(state.sinks().nodes[0].muted);

        assert!(state.update(make_update(
            10,
            "sink.main",
            "Renamed Sink",
            AudioKind::Sink,
            None,
            Some(false),
        )));
        assert!((state.sinks().nodes[0].volume - 1.0).abs() < 1e-9);
        assert!(!state.sinks().nodes[0].muted);
    }

    #[test]
    fn remove_known_and_unknown_id() {
        let mut state = AudioState::new();
        assert!(!state.remove(42));

        state.update(make_update(
            42,
            "source.mic",
            "Mic",
            AudioKind::Source,
            Some(0.5),
            Some(false),
        ));
        assert_eq!(state.sources().nodes.len(), 1);

        assert!(state.remove(42));
        assert!(state.sources().nodes.is_empty());
        assert!(!state.remove(42));
    }

    #[test]
    fn default_change_and_cleared() {
        let mut state = AudioState::new();
        assert!(!state.set_defaults(None, None));
        assert_eq!(
            state.defaults(),
            AudioDefault {
                sink: None,
                source: None,
            }
        );
        assert_eq!(state.sink_default(), None);

        state.update(make_update(
            1,
            "alsa_output.default",
            "Speakers",
            AudioKind::Sink,
            Some(0.125),
            Some(false),
        ));
        assert!(state.set_defaults(
            Some("alsa_output.default".to_string()),
            Some("alsa_input.default".to_string()),
        ));
        assert!(!state.set_defaults(
            Some("alsa_output.default".to_string()),
            Some("alsa_input.default".to_string()),
        ));
        assert_eq!(
            state.defaults(),
            AudioDefault {
                sink: Some("alsa_output.default".to_string()),
                source: Some("alsa_input.default".to_string()),
            }
        );
        assert_eq!(
            state.sink_default(),
            Some(AudioSinkDefault {
                volume: 50,
                muted: false,
            })
        );

        assert!(state.set_defaults(None, None));
        assert_eq!(
            state.defaults(),
            AudioDefault {
                sink: None,
                source: None,
            }
        );
        assert_eq!(state.sink_default(), None);
    }

    #[test]
    fn change_of_kind_leaves_old_list() {
        let mut state = AudioState::new();
        state.update(make_update(
            7,
            "node.7",
            "Node 7",
            AudioKind::Sink,
            Some(0.5),
            Some(true),
        ));
        assert_eq!(state.sinks().nodes.len(), 1);
        assert!(state.sources().nodes.is_empty());

        assert!(state.update(make_update(
            7,
            "node.7",
            "Node 7",
            AudioKind::Source,
            None,
            None,
        )));
        assert!(state.sinks().nodes.is_empty());
        assert_eq!(state.sources().nodes.len(), 1);
        assert!(state.sources().nodes[0].muted);

        assert!(state.update(make_update(
            7,
            "node.7",
            "Node 7",
            AudioKind::Stream,
            None,
            None,
        )));
        assert!(state.sinks().nodes.is_empty());
        assert!(state.sources().nodes.is_empty());
    }

    #[test]
    fn insertion_order_does_not_affect_payloads() {
        let updates = [
            make_update(30, "sink.c", "C", AudioKind::Sink, Some(0.5), Some(false)),
            make_update(10, "sink.a", "A", AudioKind::Sink, Some(0.25), Some(true)),
            make_update(
                20,
                "source.b",
                "B",
                AudioKind::Source,
                Some(1.0),
                Some(false),
            ),
            make_update(5, "source.a", "A", AudioKind::Source, Some(0.0), Some(true)),
        ];

        let mut forward = AudioState::new();
        for u in updates.clone() {
            forward.update(u);
        }

        let mut reverse = AudioState::new();
        for u in updates.into_iter().rev() {
            reverse.update(u);
        }

        assert_eq!(forward.sinks(), reverse.sinks());
        assert_eq!(forward.sources(), reverse.sources());
        assert_eq!(
            forward
                .sinks()
                .nodes
                .iter()
                .map(|n| n.id)
                .collect::<Vec<_>>(),
            vec![10, 30]
        );
        assert_eq!(
            forward
                .sources()
                .nodes
                .iter()
                .map(|n| n.id)
                .collect::<Vec<_>>(),
            vec![5, 20]
        );
    }
}
