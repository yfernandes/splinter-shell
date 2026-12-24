//! Sinks, sources and defaults from PipeWire, and the commands that change them.
//!
//! Channels: `audio.sinks`, `audio.sources`, `audio.default`, `audio.sink.default`. Commands:
//! `audio.set_volume`, `audio.set_mute`, `audio.set_default`. The service has its own thread,
//! because PipeWire brings its own loop: see [`pipewire`]. It is driven by events alone, so it runs
//! whether or not anyone is subscribed.
//!
//! - A burst of changes becomes one snapshot, and each channel is published only when it changed.
//! - The payloads have no `available` field. Without PipeWire the lists are empty, the defaults
//!   are unset and `audio.sink.default` is volume 0, not muted.
//! - `Audio/Source/Virtual` nodes (what noise suppression creates) count as sources: they can be
//!   the default source. Per-app streams are left out until `audio.streams`.
//! - `ok: true` means that PipeWire was asked. The new state comes back through the channels, never
//!   from the command itself. `ok: false` means that there is no such node, or no PipeWire.
//! - `audio.set_volume` sets the loudest channel, the one the channels report, and keeps the
//!   balance. Volumes are clamped to the range of [`volume::linear_volume`].

use serde::Serialize;
use splinter_ipc::schema::audio::{AudioDefault, AudioNodeList, AudioSinkDefault};

use crate::ctx::ServiceCtx;
use crate::runtime::{Backoff, Service};

mod commands;
pub mod pipewire;
pub mod reducer;
pub mod volume;

use reducer::AudioState;

const SINKS: &str = "audio.sinks";
const SOURCES: &str = "audio.sources";
const DEFAULT: &str = "audio.default";
const SINK_DEFAULT: &str = "audio.sink.default";

/// `audio.sink.default` when there is no default sink.
const NO_SINK: AudioSinkDefault = AudioSinkDefault {
    volume: 0,
    muted: false,
};

/// Declares the service: four state channels and three commands, on the PipeWire thread.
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
    .command(commands::SET_VOLUME)
    .command(commands::SET_MUTE)
    .command(commands::SET_DEFAULT)
    .restart(Backoff::default())
}

/// The last snapshot published on each channel.
#[derive(Debug, Default)]
struct Published {
    sinks: Option<AudioNodeList>,
    sources: Option<AudioNodeList>,
    defaults: Option<AudioDefault>,
    sink_default: Option<AudioSinkDefault>,
}

impl Published {
    /// Publishes the channels whose snapshot changed.
    fn publish(&mut self, ctx: &ServiceCtx, state: &AudioState) {
        let sink_default = sink_default(state, self.sink_default);
        send(ctx, SINKS, &mut self.sinks, state.sinks());
        send(ctx, SOURCES, &mut self.sources, state.sources());
        send(ctx, DEFAULT, &mut self.defaults, state.defaults());
        send(ctx, SINK_DEFAULT, &mut self.sink_default, sink_default);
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
}
