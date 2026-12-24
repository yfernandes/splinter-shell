//! The typed bus's side of plugins: what `ext.*` state looks like, the request that finds the
//! channel of an exported key, and the overflow notice. Spec: `docs/plugins.md` → Mapping to the
//! typed bus.
//!
//! The payloads inside are the plugin's own JSON. Everything around them is described here.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::{CommandSpec, EventSpec, command, ephemeral};
use crate::types::{RegisterTypeFn, register_type};

/// Command that returns the channel of a plugin's exported key. Answered by the plugin host.
pub const RESOLVE: &str = "plugins.resolve";
/// Notice that transient plugin events were dropped for the client receiving it.
pub const DROPPED: &str = "bus.dropped";

pub(super) const EVENTS: &[EventSpec] = &[ephemeral::<BusDroppedEvent>(DROPPED)];

pub(super) const COMMANDS: &[CommandSpec] =
    &[command::<PluginsResolveArgs, PluginsResolveReply>(RESOLVE)];

/// Types that no fixed channel carries, because plugin channels are declared at run time.
pub(crate) const TYPES: &[RegisterTypeFn] = &[
    register_type::<PluginState>,
    register_type::<PluginServiceStatus>,
    register_type::<crate::plugin::Code>,
];

/// Sent to a client that fell behind on transient plugin events, whether or not it subscribed to
/// `bus.dropped`. It takes the place of the events that are missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BusDroppedEvent {
    /// How many events were dropped, oldest first.
    pub count: u64,
}

/// What a plugin's exported key names. A state key, an event and a command may share a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PluginKeyKind {
    /// Retained state.
    State,
    /// Transient event.
    Event,
    /// Command.
    Command,
}

/// Arguments for `plugins.resolve`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PluginsResolveArgs {
    /// Alias of the plugin in the shell config.
    pub plugin: String,
    /// What `key` names.
    pub kind: PluginKeyKind,
    /// Local key as the plugin declares it, in any case.
    pub key: String,
}

/// Reply to `plugins.resolve`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PluginsResolveReply {
    /// Channel to subscribe to or send the command on. Opaque, and the same for as long as the
    /// plugin keeps its alias.
    pub channel: String,
}

/// A plugin's state on the bus. An envelope can't say that a key has no value, so this does:
/// absent means unknown, and differs from a value of `null`.
#[derive(Clone, PartialEq, Serialize, TS)]
#[serde(untagged)]
pub enum PluginState {
    /// The key has a value.
    Present {
        /// Always `true`.
        #[ts(type = "true")]
        present: bool,
        /// The plugin's own JSON.
        #[ts(type = "unknown")]
        value: Value,
    },
    /// The key has no value, for example because the service isn't running.
    Absent {
        /// Always `false`.
        #[ts(type = "false")]
        present: bool,
    },
}

impl From<Option<Value>> for PluginState {
    fn from(value: Option<Value>) -> Self {
        match value {
            Some(value) => Self::Present {
                present: true,
                value,
            },
            None => Self::Absent { present: false },
        }
    }
}

/// Where a plugin's service is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PluginServiceState {
    /// Launched, not ready yet.
    Starting,
    /// Ready.
    Running,
    /// Asked to stop.
    Stopping,
    /// Stopped on purpose, or its handshake was refused.
    Stopped,
    /// Ended without being asked to.
    Crashed,
}

/// Why a service counts as crashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PluginCrashReason {
    /// The process exited, whatever its code.
    Exit,
    /// It wasn't ready in time.
    StartTimeout,
    /// It couldn't keep up with what it was sent.
    Overloaded,
}

/// The value inside `bus.service.<alias>`, which is a `PluginState` like `ext.*` state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PluginServiceStatus {
    /// Current state.
    pub state: PluginServiceState,
    /// When it entered the state, in milliseconds on the host's monotonic clock.
    pub since: u64,
    /// Set when `state` is `crashed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<PluginCrashReason>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::schema::{is_ephemeral, validate_command, validate_reply};

    #[test]
    fn absent_null_and_empty_containers_are_four_different_states() {
        let json = |v| serde_json::to_value(PluginState::from(v)).unwrap();
        assert_eq!(json(None), json!({ "present": false }));
        for value in [json!(null), json!({}), json!([])] {
            assert_eq!(
                json(Some(value.clone())),
                json!({ "present": true, "value": value })
            );
        }
    }

    #[test]
    fn resolve_is_typed_and_the_notice_is_not_retained() {
        let args = json!({ "plugin": "hello", "kind": "event", "key": "Timer.Done" });
        assert!(validate_command(RESOLVE, &args).is_ok());
        let bad_kind = json!({ "plugin": "hello", "kind": "secret", "key": "a" });
        assert!(validate_command(RESOLVE, &bad_kind).is_err());
        assert!(validate_reply(RESOLVE, &json!({ "channel": "ext.hello.a" })).is_ok());
        assert!(is_ephemeral(DROPPED));
    }
}
