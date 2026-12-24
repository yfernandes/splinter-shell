//! Shell Plugin Protocol (SPP, Draft 1.2) sessions, pure.
//!
//! The codec ([`codec`]), the session state machine and the routing tables
//! ([`host::PluginHost`]) live here without I/O, threads or a real clock: callers pass bytes
//! and a monotonic [`Time`] in, and read messages, [`host::Action`]s and broker operations out.
//! The supervisor (W2-10) owns processes, timers and bounded channels around it, and the
//! frontend bridge (W2-16) owns delivery to surfaces. Design: `docs/plugins.md`; wire rules:
//! `docs/reference/spp/draft-1.2.md` (a pinned snapshot).
//!
//! # Seams
//!
//! * **Input**: [`PluginPackage`] is the plain description of one enabled package. W2-10 maps
//!   the parsed `plugin.toml` and config entry onto it; nothing here parses TOML.
//! * **Process side**: [`host::PluginHost::open`], `receive`, `next_outbound`, `tick`,
//!   `next_deadline`, `disconnect` and [`host::Action`].
//! * **Typed bus**: [`host::PluginHost::sync`] moves public state, transient events,
//!   availability and commands between the host and a [`Broker`](crate::broker::Broker).
//! * **Frontends and demand**: [`host::Consumer`] with `read_state`, `emit_transient`
//!   subscribers via the broker, and [`host::PluginHost::demand`] for first and last
//!   subscriber edges.
//!
//! Native Envelope v1 is untouched: `identify` still grants nothing.

pub mod codec;
pub mod host;
pub mod key;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

pub use codec::{Code, CodecError, DecodeFailure, Kind, Line, LineSplitter, Message, SppError};
pub use host::{Action, CloseReason, ConnId, Consumer, PluginHost};
pub use key::Capability;

/// Monotonic time since an arbitrary origin. The caller supplies it; nothing here reads a clock.
pub type Time = Duration;

/// Fresh per launch of a service; ties every connection and cleanup to one instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceToken(pub u64);

/// Whether a provided capability's keys are reachable by unrelated plugins and ordinary clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Exported through `ext.<alias>.*` and readable by anyone.
    Public,
    /// Own service and associated frontends only. The default for any key in no capability.
    Private,
}

/// One `[[provides]]` entry, keys relative to the plugin's scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provide {
    /// Capability name with its major, e.g. `noctalia.bitwarden.status@1`.
    pub capability: String,
    /// Exposure.
    pub visibility: Visibility,
    /// Keys never appear in diagnostics.
    pub sensitive: bool,
    /// State keys.
    pub state: Vec<String>,
    /// Command keys.
    pub commands: Vec<String>,
    /// Transient event keys.
    pub events: Vec<String>,
}

/// Capabilities local policy lets this plugin use. Draft 1.2 grants `system.log` regardless.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginPolicy {
    /// Allowed `name@major` pairs.
    pub allow: BTreeSet<Capability>,
}

/// Directories reported in `welcome`, scoped by shell and plugin id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginDirs {
    /// Package directory.
    pub package: String,
    /// Persistent data directory.
    pub data: String,
    /// Cache directory.
    pub cache: String,
}

/// Everything the session needs to know about one enabled package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPackage {
    /// Local alias: one channel segment, the `<alias>` of `ext.<alias>.*`.
    pub alias: String,
    /// Stable id `<namespace>/<name>`.
    pub id: String,
    /// `spec` from the manifest (1).
    pub spec: u32,
    /// Required capabilities.
    pub requires: Vec<Capability>,
    /// Optional capabilities.
    pub optional: Vec<Capability>,
    /// Provided capabilities with their public and private keys.
    pub provides: Vec<Provide>,
    /// Local policy.
    pub policy: PluginPolicy,
    /// Directories for `welcome`.
    pub dirs: PluginDirs,
}

/// What the host reports about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    /// `host.name` in `welcome`.
    pub name: String,
    /// `host.version` in `welcome`.
    pub version: String,
    /// `context.locale`, omitted when `None`.
    pub locale: Option<String>,
    /// Capabilities this host implements.
    pub supports: BTreeSet<Capability>,
}

/// Provisional limits (Draft 1.2): all configurable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Longest accepted line.
    pub max_line: usize,
    /// Outbound messages queued per connection. Events beyond it drop the oldest event and are
    /// announced by `bus.dropped`; a stream that cannot make room for a command fails the
    /// service as `overloaded`. Draft 1.2 asks for at least 256.
    pub queue: usize,
    /// Bytes those messages may hold, with the same consequences. A bigger message still goes
    /// into an empty queue.
    pub queue_bytes: usize,
    /// Calls a service may have in flight as a handler.
    pub max_inflight: usize,
    /// Deadline for a call that passes no `timeout_ms`.
    pub command_deadline: Duration,
    /// Time from `open` to `ready` before the service counts as crashed `start_timeout`.
    pub start_deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_line: codec::DEFAULT_MAX_LINE,
            queue: 1024,
            queue_bytes: 2 * codec::DEFAULT_MAX_LINE,
            max_inflight: 1024,
            command_deadline: Duration::from_secs(30),
            start_deadline: Duration::from_secs(30),
        }
    }
}

/// Maps each capability name to the majors in `set`.
pub(crate) fn majors_by_name(set: &BTreeSet<Capability>) -> BTreeMap<&str, BTreeSet<u32>> {
    let mut out: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    for cap in set {
        out.entry(cap.name.as_str()).or_default().insert(cap.major);
    }
    out
}
