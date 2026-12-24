//! Subscriber interest: which event channels are watched, and when that changes.
//!
//! Polling services run only while something watches them (`docs/architecture.md` → Process and
//! threads). The unit of interest is the **event channel**: a channel is watched while at least
//! one connected client holds a subscription pattern covering it. A client counts once per
//! channel however many of its patterns cover it, so `system.*` plus `system.cpu` is one watcher
//! of `system.cpu`, and subscribing twice to the same pattern changes nothing.
//!
//! Patterns expand against the exact channel names in the static schema ([`schema::events`]).
//! Shell-defined `ui.<key>` channels can be subscribed to but are not counted: the shell sets
//! them, so no service has work to start or stop. Plugin channels (`ext.<alias>.<key>`) are
//! declared at run time (`Broker::declare_channel`) and counted like built-in ones.
//!
//! [`Interest`] is pure. The broker diffs a client's covered channels before and after each
//! change and records [`Transition`]s in channel order; the caller drains them with
//! `Broker::drain_transition`, so no callback runs inside the broker. A service that owns several
//! channels folds the transitions through [`OwnerWatch`] to get one first and one last edge per
//! service rather than one per channel.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::broker::matches;
use crate::channel;
use crate::schema;

/// Direction of a watched-state change on one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// The channel went from zero watchers to one.
    First,
    /// The channel went from one watcher to zero.
    Last,
}

/// A channel's watched state changed.
#[derive(Clone, PartialEq, Eq)]
pub struct Transition {
    /// Exact event channel whose watcher count crossed zero.
    pub channel: String,
    /// Whether it became watched or unwatched.
    pub edge: Edge,
}

impl fmt::Debug for Transition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transition")
            .field("channel", &channel::for_diagnostics(&self.channel))
            .field("edge", &self.edge)
            .finish()
    }
}

/// Per-channel watcher counts, one watcher per client.
#[derive(Debug, Default)]
pub struct Interest {
    counts: BTreeMap<String, usize>,
}

impl Interest {
    /// Creates a tracker with no watchers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the known event channels covered by any of `patterns`.
    pub fn covered(patterns: &BTreeSet<String>) -> BTreeSet<String> {
        Self::covered_with(patterns, std::iter::empty())
    }

    /// Like [`covered`](Self::covered), also expanding against `declared`: the exact dynamic
    /// channels (`ext.<alias>.<key>`) that plugins export, which are not in the static schema.
    pub fn covered_with<'a>(
        patterns: &BTreeSet<String>,
        declared: impl Iterator<Item = &'a String>,
    ) -> BTreeSet<String> {
        schema::events()
            .map(|spec| spec.channel)
            .chain(declared.map(String::as_str))
            .filter(|channel| patterns.iter().any(|pattern| matches(pattern, channel)))
            .map(str::to_owned)
            .collect()
    }

    /// Returns how many clients currently watch `channel`.
    pub fn watchers(&self, channel: &str) -> usize {
        self.counts.get(channel).copied().unwrap_or(0)
    }

    /// Applies one client's change in coverage and returns the resulting transitions.
    ///
    /// Channels in `after` but not `before` gain a watcher; channels in `before` but not `after`
    /// lose one. Transitions come out in channel order, gains before losses.
    pub fn update(
        &mut self,
        before: &BTreeSet<String>,
        after: &BTreeSet<String>,
    ) -> Vec<Transition> {
        let mut out = Vec::new();
        for channel in after.difference(before) {
            let count = self.counts.entry(channel.clone()).or_insert(0);
            *count += 1;
            if *count == 1 {
                out.push(Transition {
                    channel: channel.clone(),
                    edge: Edge::First,
                });
            }
        }
        for channel in before.difference(after) {
            let Some(count) = self.counts.get_mut(channel) else {
                continue;
            };
            *count -= 1;
            if *count == 0 {
                self.counts.remove(channel);
                out.push(Transition {
                    channel: channel.clone(),
                    edge: Edge::Last,
                });
            }
        }
        out
    }
}

/// Folds per-channel transitions into per-owner ones for a service owning several channels.
///
/// The owner is whatever key the caller maps a channel to (usually the service name). An owner
/// sees [`Edge::First`] when its first channel becomes watched and [`Edge::Last`] when its last
/// watched channel is released, never twice in a row.
#[derive(Debug, Default)]
pub struct OwnerWatch {
    watched: BTreeMap<String, usize>,
}

impl OwnerWatch {
    /// Creates a fold with no watched channels.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one channel transition for `owner`, returning the owner-level edge if it changed.
    pub fn apply(&mut self, owner: &str, edge: Edge) -> Option<Edge> {
        match edge {
            Edge::First => {
                let count = self.watched.entry(owner.to_owned()).or_insert(0);
                *count += 1;
                (*count == 1).then_some(Edge::First)
            }
            Edge::Last => {
                let count = self.watched.get_mut(owner)?;
                *count -= 1;
                if *count == 0 {
                    self.watched.remove(owner);
                    Some(Edge::Last)
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Edge, Interest, OwnerWatch, Transition};
    use crate::broker::{Broker, ClientId};

    fn first(channel: &str) -> Transition {
        Transition {
            channel: channel.to_owned(),
            edge: Edge::First,
        }
    }

    fn last(channel: &str) -> Transition {
        Transition {
            channel: channel.to_owned(),
            edge: Edge::Last,
        }
    }

    fn drain(broker: &mut Broker) -> Vec<Transition> {
        std::iter::from_fn(|| broker.drain_transition()).collect()
    }

    fn set(patterns: &[&str]) -> BTreeSet<String> {
        patterns.iter().map(|p| (*p).to_owned()).collect()
    }

    fn sub(broker: &mut Broker, client: ClientId, pattern: &str) -> Vec<Transition> {
        broker.subscribe(client, pattern).unwrap();
        drain(broker)
    }

    fn unsub(broker: &mut Broker, client: ClientId, pattern: &str) -> Vec<Transition> {
        broker.unsubscribe(client, pattern).unwrap();
        drain(broker)
    }

    #[test]
    fn covered_expands_prefix_over_every_known_channel() {
        let all = Interest::covered(&set(&["system.*"]));
        assert_eq!(
            all.iter().map(String::as_str).collect::<Vec<_>>(),
            [
                "system.cpu",
                "system.disk",
                "system.gpu",
                "system.memory",
                "system.net_usage",
                "system.temps"
            ]
        );
        assert_eq!(
            Interest::covered(&set(&["system.cpu"])),
            set(&["system.cpu"])
        );
        assert!(Interest::covered(&set(&["ext.nothing.*", "ui.thing"])).is_empty());
    }

    #[test]
    fn prefix_subscription_fires_one_first_per_channel_in_order() {
        let mut broker = Broker::new();
        let a = broker.connect();
        assert_eq!(
            sub(&mut broker, a, "system.*"),
            [
                first("system.cpu"),
                first("system.disk"),
                first("system.gpu"),
                first("system.memory"),
                first("system.net_usage"),
                first("system.temps")
            ]
        );
        assert_eq!(broker.watchers("system.cpu"), 1);
        assert_eq!(broker.watchers("hyprland.workspaces"), 0);
        assert_eq!(
            unsub(&mut broker, a, "system.*"),
            [
                last("system.cpu"),
                last("system.disk"),
                last("system.gpu"),
                last("system.memory"),
                last("system.net_usage"),
                last("system.temps")
            ]
        );
        assert_eq!(broker.watchers("system.cpu"), 0);
    }

    #[test]
    fn duplicate_subscription_from_one_client_counts_once() {
        let mut broker = Broker::new();
        let a = broker.connect();
        assert_eq!(sub(&mut broker, a, "system.cpu"), [first("system.cpu")]);
        assert_eq!(sub(&mut broker, a, "system.cpu"), []);
        assert_eq!(broker.watchers("system.cpu"), 1);
        assert_eq!(unsub(&mut broker, a, "system.cpu"), [last("system.cpu")]);
        assert_eq!(unsub(&mut broker, a, "system.cpu"), []);
    }

    #[test]
    fn overlapping_patterns_from_one_client_count_once() {
        let mut broker = Broker::new();
        let a = broker.connect();
        sub(&mut broker, a, "system.*");
        // system.cpu is already watched through the prefix.
        assert_eq!(sub(&mut broker, a, "system.cpu"), []);
        assert_eq!(broker.watchers("system.cpu"), 1);

        // Dropping the exact pattern leaves the prefix covering it.
        assert_eq!(unsub(&mut broker, a, "system.cpu"), []);
        assert_eq!(broker.watchers("system.cpu"), 1);

        // Reverse order: dropping the prefix leaves only the exact pattern.
        sub(&mut broker, a, "system.cpu");
        assert_eq!(
            unsub(&mut broker, a, "system.*"),
            [
                last("system.disk"),
                last("system.gpu"),
                last("system.memory"),
                last("system.net_usage"),
                last("system.temps")
            ]
        );
        assert_eq!(broker.watchers("system.cpu"), 1);
        assert_eq!(unsub(&mut broker, a, "system.cpu"), [last("system.cpu")]);
    }

    #[test]
    fn two_clients_on_different_patterns_share_one_transition_pair() {
        let mut broker = Broker::new();
        let a = broker.connect();
        let b = broker.connect();
        assert_eq!(sub(&mut broker, a, "system.cpu").len(), 1);
        assert_eq!(
            sub(&mut broker, b, "system.*"),
            [
                first("system.disk"),
                first("system.gpu"),
                first("system.memory"),
                first("system.net_usage"),
                first("system.temps")
            ]
        );
        assert_eq!(broker.watchers("system.cpu"), 2);

        assert_eq!(unsub(&mut broker, a, "system.cpu"), []);
        assert_eq!(broker.watchers("system.cpu"), 1);
        assert_eq!(
            unsub(&mut broker, b, "system.*"),
            [
                last("system.cpu"),
                last("system.disk"),
                last("system.gpu"),
                last("system.memory"),
                last("system.net_usage"),
                last("system.temps")
            ]
        );
    }

    #[test]
    fn resubscribing_after_last_leave_fires_first_again() {
        let mut broker = Broker::new();
        let a = broker.connect();
        assert_eq!(sub(&mut broker, a, "system.cpu"), [first("system.cpu")]);
        assert_eq!(unsub(&mut broker, a, "system.cpu"), [last("system.cpu")]);
        assert_eq!(sub(&mut broker, a, "system.cpu"), [first("system.cpu")]);
    }

    #[test]
    fn rejected_subscribe_changes_no_count() {
        let mut broker = Broker::new();
        let a = broker.connect();
        assert!(broker.subscribe(a, "system.nope").is_err());
        assert!(broker.subscribe(a, "nope.*").is_err());
        assert!(broker.subscribe(a, "System.*").is_err());
        assert!(broker.subscribe(a, "ext.plugin.*").is_err());
        let gone = broker.connect();
        broker.disconnect(gone);
        assert!(broker.subscribe(gone, "system.cpu").is_err());
        assert_eq!(drain(&mut broker), []);
        assert_eq!(broker.watchers("system.cpu"), 0);
    }

    #[test]
    fn ui_state_subscriptions_are_accepted_but_not_counted() {
        let mut broker = Broker::new();
        let a = broker.connect();
        assert_eq!(sub(&mut broker, a, "ui.drawer"), []);
        assert_eq!(sub(&mut broker, a, "ui.*"), []);
        assert_eq!(broker.watchers("ui.drawer"), 0);
        broker.disconnect(a);
        assert_eq!(drain(&mut broker), []);
    }

    #[test]
    fn unsubscribing_something_never_subscribed_fires_nothing() {
        let mut broker = Broker::new();
        let a = broker.connect();
        let b = broker.connect();
        sub(&mut broker, b, "system.cpu");
        assert_eq!(unsub(&mut broker, a, "system.cpu"), []);
        assert_eq!(unsub(&mut broker, a, "system.*"), []);
        assert_eq!(broker.watchers("system.cpu"), 1);
    }

    #[test]
    fn disconnect_fires_last_for_sole_interest_exactly_once() {
        let mut broker = Broker::new();
        let a = broker.connect();
        sub(&mut broker, a, "system.cpu");
        broker.disconnect(a);
        assert_eq!(drain(&mut broker), [last("system.cpu")]);
        broker.disconnect(a);
        assert_eq!(drain(&mut broker), []);
        assert_eq!(broker.watchers("system.cpu"), 0);
    }

    #[test]
    fn disconnect_with_overlapping_patterns_fires_one_last_per_channel() {
        let mut broker = Broker::new();
        let a = broker.connect();
        let b = broker.connect();
        sub(&mut broker, a, "system.*");
        sub(&mut broker, a, "system.cpu");
        sub(&mut broker, b, "system.disk");
        broker.disconnect(a);
        assert_eq!(
            drain(&mut broker),
            [
                last("system.cpu"),
                last("system.gpu"),
                last("system.memory"),
                last("system.net_usage"),
                last("system.temps")
            ]
        );
        assert_eq!(broker.watchers("system.disk"), 1);
    }

    #[test]
    fn disconnect_with_shared_interest_fires_nothing() {
        let mut broker = Broker::new();
        let a = broker.connect();
        let b = broker.connect();
        sub(&mut broker, a, "system.cpu");
        sub(&mut broker, b, "system.cpu");
        broker.disconnect(a);
        assert_eq!(drain(&mut broker), []);
        broker.disconnect(b);
        assert_eq!(drain(&mut broker), [last("system.cpu")]);
    }

    #[test]
    fn transitions_queue_in_order_until_drained() {
        let mut broker = Broker::new();
        let a = broker.connect();
        broker.subscribe(a, "system.cpu").unwrap();
        broker.subscribe(a, "hyprland.clients").unwrap();
        broker.unsubscribe(a, "system.cpu").unwrap();
        assert_eq!(
            drain(&mut broker),
            [
                first("system.cpu"),
                first("hyprland.clients"),
                last("system.cpu")
            ]
        );
    }

    #[test]
    fn handle_routes_subscribe_and_unsubscribe_envelopes() {
        use crate::envelope::{Envelope, MessageType, VERSION};

        let mut broker = Broker::new();
        let a = broker.connect();
        let msg = |kind| Envelope {
            v: VERSION,
            kind,
            id: None,
            channel: Some("system.cpu".to_owned()),
            payload: serde_json::Value::Null,
        };
        broker.handle(a, msg(MessageType::Subscribe)).unwrap();
        assert_eq!(drain(&mut broker), [first("system.cpu")]);
        broker.handle(a, msg(MessageType::Unsubscribe)).unwrap();
        assert_eq!(drain(&mut broker), [last("system.cpu")]);
    }

    #[test]
    fn owner_watch_reports_one_edge_per_owner() {
        let mut watch = OwnerWatch::new();
        assert_eq!(watch.apply("system", Edge::First), Some(Edge::First));
        assert_eq!(watch.apply("system", Edge::First), None);
        assert_eq!(watch.apply("hyprland", Edge::First), Some(Edge::First));
        assert_eq!(watch.apply("system", Edge::Last), None);
        assert_eq!(watch.apply("system", Edge::Last), Some(Edge::Last));
        assert_eq!(watch.apply("system", Edge::Last), None);
        assert_eq!(watch.apply("system", Edge::First), Some(Edge::First));
    }
}
