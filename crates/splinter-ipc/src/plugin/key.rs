//! Plugin ids, absolute keys and their mapping onto typed-bus channels.

use std::fmt;

use crate::channel;
use crate::schema::plugins::PluginKeyKind;

/// Longest local key accepted, in bytes.
pub const MAX_LOCAL_KEY: usize = 512;

fn id_part(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// `<namespace>/<name>`: lowercase letters, digits, `-` and `_`, never `.`.
pub fn is_valid_plugin_id(id: &str) -> bool {
    id.split_once('/')
        .is_some_and(|(ns, name)| id_part(ns) && id_part(name))
}

/// A local key is non-empty, dotted without empty segments, any printable text (mixed case ok).
pub fn is_valid_local_key(local: &str) -> bool {
    !local.is_empty()
        && local.len() <= MAX_LOCAL_KEY
        && local.split('.').all(|seg| !seg.is_empty())
        && !local.chars().any(char::is_control)
}

/// `plugin.<id>.<local>`.
pub fn plugin_key(id: &str, local: &str) -> String {
    format!("plugin.{id}.{local}")
}

/// Splits `plugin.<id>.<local>` at the first `.` after the id, so a local key may contain dots.
pub fn split_plugin_key(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix("plugin.")?;
    let (id, local) = rest.split_once('.')?;
    (is_valid_plugin_id(id) && is_valid_local_key(local)).then_some((id, local))
}

/// The host-owned availability key `bus.service.<id>`.
pub fn bus_service_key(id: &str) -> String {
    format!("bus.service.{id}")
}

/// Reads `bus.service.<id>` back to the id.
pub fn split_bus_service_key(key: &str) -> Option<&str> {
    key.strip_prefix("bus.service.")
        .filter(|id| is_valid_plugin_id(id))
}

/// The host-owned settings key `plugin.<id>.config`.
pub fn config_key(id: &str) -> String {
    plugin_key(id, "config")
}

/// Event key the host sends when it drops events for a slow consumer.
pub const BUS_DROPPED: &str = "bus.dropped";

/// `ext.<alias>.<local>` if `local` is representable: every dotted segment must be a valid
/// channel segment (lowercase). See [`export_channel`] for every kind and key.
pub fn ext_channel(alias: &str, local: &str) -> Option<String> {
    let channel = format!("ext.{alias}.{local}");
    channel::is_valid_channel(&channel).then_some(channel)
}

/// Typed-bus channel of a public key.
///
/// State and commands share `ext.<alias>.<key>`: the envelope's type tells them apart. An event
/// gets `ext-event.<alias>.<key>`, since both state and events arrive as `event` envelopes. A key
/// that is no valid channel gets `ext-key.<alias>.<kind>.x<hex of the key>`, which clients learn
/// from `plugins.resolve`. The roots differ and the encoding is reversible, so no two
/// `(kind, alias, key)` share a channel, except state and command as described.
pub fn export_channel(kind: PluginKeyKind, alias: &str, local: &str) -> String {
    use std::fmt::Write as _;

    if ext_channel(alias, local).is_some() {
        let root = match kind {
            PluginKeyKind::State | PluginKeyKind::Command => "ext",
            PluginKeyKind::Event => "ext-event",
        };
        return format!("{root}.{alias}.{local}");
    }
    let kind = match kind {
        PluginKeyKind::State => "state",
        PluginKeyKind::Event => "event",
        PluginKeyKind::Command => "command",
    };
    let mut channel = format!("ext-key.{alias}.{kind}.x");
    for byte in local.bytes() {
        let _ = write!(channel, "{byte:02x}");
    }
    channel
}

/// Typed-bus channel carrying a service's availability.
pub fn bus_service_channel(alias: &str) -> String {
    format!("bus.service.{alias}")
}

/// An alias is one channel segment, with no dot.
pub fn is_valid_alias(alias: &str) -> bool {
    !alias.contains('.') && channel::is_valid_channel(alias)
}

/// A capability such as `system.http@1`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Capability {
    /// Dotted name, e.g. `system.http`.
    pub name: String,
    /// Major version, at least 1.
    pub major: u32,
}

impl Capability {
    /// A capability value.
    pub fn new(name: impl Into<String>, major: u32) -> Self {
        Self {
            name: name.into(),
            major,
        }
    }

    /// Parses `name@major`.
    pub fn parse(s: &str) -> Option<Self> {
        let (name, major) = s.split_once('@')?;
        let parsed: u32 = major.parse().ok().filter(|m| *m >= 1)?;
        // Reject `+1` and `01`: one spelling per major.
        (parsed.to_string() == major && channel::is_valid_channel(name))
            .then(|| Self::new(name, parsed))
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.major)
    }
}
