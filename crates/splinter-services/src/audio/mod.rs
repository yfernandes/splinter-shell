//! Sinks, sources, defaults and application streams from PipeWire, and the commands that change
//! them.
//!
//! Channels: `audio.sinks`, `audio.sources`, `audio.default`, `audio.sink.default`,
//! `audio.streams`. Commands: `audio.set_volume`, `audio.set_mute`, `audio.set_default`,
//! `audio.stream.set_volume`, `audio.stream.set_mute`. The service has its own thread,
//! because PipeWire brings its own loop: see [`pipewire`]. It is driven by events alone, so it runs
//! whether or not anyone is subscribed.
//!
//! - A burst of changes becomes one snapshot, and each channel is published only when it changed.
//! - The payloads have no `available` field. Without PipeWire the lists are empty, the defaults
//!   are unset and `audio.sink.default` is volume 0, not muted.
//! - `Audio/Source/Virtual` nodes (what noise suppression creates) count as sources: they can be
//!   the default source. Per-app streams are on `audio.streams`: see [`streams`].
//! - `ok: true` means that PipeWire was asked. The new state comes back through the channels, never
//!   from the command itself. `ok: false` means that there is no such node, or no PipeWire.
//! - `audio.set_volume` sets the loudest channel, the one the channels report, and keeps the
//!   balance. Volumes are clamped to the range of [`volume::linear_volume`].

use serde::Serialize;
use splinter_ipc::schema::audio::{AudioDefault, AudioNodeList, AudioSinkDefault, AudioStreamList};

use crate::ctx::ServiceCtx;
use crate::runtime::{Backoff, Service};

mod commands;
pub mod pipewire;
pub mod reducer;
pub mod streams;
pub mod volume;

use reducer::AudioState;

const SINKS: &str = "audio.sinks";
const SOURCES: &str = "audio.sources";
const DEFAULT: &str = "audio.default";
const SINK_DEFAULT: &str = "audio.sink.default";
const STREAMS: &str = "audio.streams";

/// `audio.sink.default` when there is no default sink.
const NO_SINK: AudioSinkDefault = AudioSinkDefault {
    volume: 0,
    muted: false,
};

/// Declares the service: five state channels and five commands, on the PipeWire thread.
pub fn service() -> Service {
    let empty = AudioState::new();
    Service::on_thread("audio", || {
        let (sender, receiver) = ::pipewire::channel::channel();
        (
            move |message| sender.send(message),
            move |ctx| pipewire::run(&ctx, receiver),
        )
    })
    .event(SINKS, &empty.sinks())
    .event(SOURCES, &empty.sources())
    .event(DEFAULT, &empty.defaults())
    .event(SINK_DEFAULT, &NO_SINK)
    .event(STREAMS, &empty.streams())
    .command(commands::SET_VOLUME)
    .command(commands::SET_MUTE)
    .command(commands::SET_DEFAULT)
    .command(streams::SET_VOLUME)
    .command(streams::SET_MUTE)
    .restart(Backoff::default())
}

/// The last snapshot published on each channel.
#[derive(Debug, Default)]
struct Published {
    sinks: Option<AudioNodeList>,
    sources: Option<AudioNodeList>,
    defaults: Option<AudioDefault>,
    sink_default: Option<AudioSinkDefault>,
    streams: Option<AudioStreamList>,
}

impl Published {
    /// Publishes the channels whose snapshot changed.
    fn publish(&mut self, ctx: &ServiceCtx, state: &AudioState) {
        let sink_default = sink_default(state, self.sink_default);
        send(ctx, SINKS, &mut self.sinks, state.sinks());
        send(ctx, SOURCES, &mut self.sources, state.sources());
        send(ctx, DEFAULT, &mut self.defaults, state.defaults());
        send(ctx, SINK_DEFAULT, &mut self.sink_default, sink_default);
        send(ctx, STREAMS, &mut self.streams, state.streams());
    }
}

fn send<T: Serialize + PartialEq>(
    ctx: &ServiceCtx,
    channel: &str,
    last: &mut Option<T>,
    snapshot: T,
) {
    if last.as_ref() != Some(&snapshot) {
        ctx.publish(channel, &snapshot);
        *last = Some(snapshot);
    }
}

/// When the default sink is unplugged, its node goes a moment before the session manager names
/// another default. The last value stays meanwhile, or an OSD would flash 0 %.
fn sink_default(state: &AudioState, last: Option<AudioSinkDefault>) -> AudioSinkDefault {
    match (state.sink_default(), last) {
        (Some(now), _) => now,
        (None, Some(last)) if state.defaults().sink.is_some() => last,
        (None, _) => NO_SINK,
    }
}

#[cfg(test)]
mod tests {
    use super::reducer::{AudioKind, NodeUpdate};
    use super::*;

    fn speakers() -> NodeUpdate {
        NodeUpdate {
            id: 1,
            name: String::from("speakers"),
            nick: String::from("Speakers"),
            kind: AudioKind::Sink,
            linear_volume: Some(0.125),
            muted: Some(true),
        }
    }

    #[test]
    fn sink_default_survives_the_gap_between_two_defaults() {
        let half = AudioSinkDefault {
            volume: 50,
            muted: true,
        };
        let mut state = AudioState::new();
        assert_eq!(sink_default(&state, None), NO_SINK);

        state.set_defaults(Some(String::from("speakers")), None);
        assert_eq!(
            sink_default(&state, None),
            NO_SINK,
            "nothing to hold on to yet"
        );
        state.update(speakers());
        assert_eq!(sink_default(&state, None), half);

        state.remove(1);
        assert_eq!(sink_default(&state, Some(half)), half);
        state.set_defaults(None, None);
        assert_eq!(sink_default(&state, Some(half)), NO_SINK);
    }

    #[test]
    fn streams_target_devices_and_not_streams() {
        use splinter_ipc::schema::audio::AudioStreamKind;

        use super::streams::StreamProps;

        let mut state = AudioState::new();
        state.update(speakers());
        state
            .streams
            .set_stream(5, AudioStreamKind::Playback, StreamProps::default());
        state
            .streams
            .set_stream(6, AudioStreamKind::Capture, StreamProps::default());
        state.streams.set_link(20, 5, 1);
        state.streams.set_link(21, 5, 6);
        assert_eq!(state.streams().streams[0].target_id, Some(1));
        assert_eq!(state.streams().streams[1].target_id, None);

        // The speakers going away leaves the stream unlinked as far as the lists go.
        state.remove(1);
        assert_eq!(state.streams().streams[0].target_id, None);
    }
}
