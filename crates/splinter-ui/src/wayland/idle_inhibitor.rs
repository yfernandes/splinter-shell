//! `idle_inhibitor.state` and `idle_inhibitor.enable`, `.disable` and `.toggle`, through
//! `zwp_idle_inhibit_manager_v1`. Spec: `docs/services.md` -> idle_inhibitor.
//!
//! An inhibitor is tied to a surface and holds back idling only while that surface is visible
//! on the compositor, so the shell keeps one on a surface of its own (the bar, in practice: the
//! first mapped layer surface). Two things are therefore kept apart:
//!
//! - [`Wish`], what the user asked for. It is what `idle_inhibitor.state` says and it belongs to
//!   the shell, not to a page, so a reloaded page reads it back. zig-shell had no such split: it
//!   reported whether the inhibitor object existed and failed to start without a surface.
//! - the object, held by [`IdleInhibitor`] on whichever surface [`choose`] picks. When the
//!   surface is hidden or destroyed the inhibitor moves to another one. With none left the wish
//!   stays on and is reported as enabled (the button doesn't flip back by itself); the object is
//!   created as soon as a surface is mapped. Commands reply `ok: true` meanwhile, since the
//!   request was recorded and will be honoured.
//!
//! The reconciling runs once per turn, in [`pump`](IdleInhibitor::pump), from the list of mapped
//! surfaces the app hands over. The one case it can't wait for is a surface being destroyed: the
//! inhibitor object has to go first, so the app calls [`surface_gone`](IdleInhibitor::surface_gone)
//! before it drops a surface (and [`release`](IdleInhibitor::release) when it stops).

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{Connection, QueueHandle, globals::GlobalList, protocol::wl_surface::WlSurface},
        protocols::wp::idle_inhibit::zv1::client::{
            zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1,
            zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
        },
    },
};
use splinter_ipc::broker::Broker;
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::idle::{IdleInhibitorArgs, IdleInhibitorReply, IdleInhibitorState};

use super::{Queue, register_queued};
use crate::app::App;

const CHANNEL: &str = "idle_inhibitor.state";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Enable,
    Disable,
    Toggle,
}

/// Whether the user wants the compositor kept awake, and since when.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wish {
    enabled: bool,
    /// Milliseconds since the epoch of the last off-to-on edge.
    since: Option<i64>,
}

impl Wish {
    /// Apply `command` at `now_ms`. The time only changes on the off-to-on edge, so enabling
    /// twice keeps the first moment.
    pub fn apply(&mut self, command: Command, now_ms: i64) {
        let enable = match command {
            Command::Enable => true,
            Command::Disable => false,
            Command::Toggle => !self.enabled,
        };
        match (self.enabled, enable) {
            (false, true) => self.since = Some(now_ms),
            (true, false) => self.since = None,
            _ => {}
        }
        self.enabled = enable;
    }

    pub fn state(&self) -> IdleInhibitorState {
        IdleInhibitorState {
            enabled: self.enabled,
            enabled_since: self.since,
        }
    }
}

/// The surface that should hold the inhibitor: none unless it is `wanted`, else `holder` while it
/// is still among the `mapped` surfaces (so it doesn't hop around), else the first of them.
pub(crate) fn choose<'a, S: PartialEq>(
    wanted: bool,
    holder: Option<&S>,
    mapped: &'a [S],
) -> Option<&'a S> {
    if !wanted {
        return None;
    }
    holder
        .and_then(|held| mapped.iter().find(|surface| *surface == held))
        .or_else(|| mapped.first())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

fn reply(available: bool) -> Value {
    let reply = IdleInhibitorReply {
        ok: available,
        error: (!available).then(|| "the compositor has no idle-inhibit support".to_owned()),
    };
    serde_json::to_value(reply).expect("a reply is plain data")
}

/// The protocol's state in the [`App`].
pub(crate) struct IdleInhibitor {
    /// `None` if the compositor lacks the global.
    manager: Option<ZwpIdleInhibitManagerV1>,
    qh: QueueHandle<App>,
    wish: Wish,
    /// The inhibitor and the surface it is on.
    held: Option<(WlSurface, ZwpIdleInhibitorV1)>,
    queue: Queue<Command>,
    /// What `idle_inhibitor.state` last said.
    published: Option<IdleInhibitorState>,
}

impl IdleInhibitor {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Self {
        let manager = match globals.bind(qh, 1..=1, ManagerData) {
            Ok(manager) => Some(manager),
            Err(err) => {
                tracing::info!("no idle inhibitor (zwp_idle_inhibit_manager_v1: {err})");
                None
            }
        };
        Self {
            manager,
            qh: qh.clone(),
            wish: Wish::default(),
            held: None,
            queue: Queue::default(),
            published: None,
        }
    }

    pub fn register(&self, broker: &mut Broker) -> Result<(), SchemaError> {
        let queue = &self.queue;
        register_queued(
            broker,
            queue,
            "idle_inhibitor.enable",
            |_: IdleInhibitorArgs| Command::Enable,
        )?;
        register_queued(
            broker,
            queue,
            "idle_inhibitor.disable",
            |_: IdleInhibitorArgs| Command::Disable,
        )?;
        register_queued(
            broker,
            queue,
            "idle_inhibitor.toggle",
            |_: IdleInhibitorArgs| Command::Toggle,
        )
    }

    /// Answer the queued commands, put the inhibitor on a surface of `mapped` (in order of
    /// preference) and say what changed on `idle_inhibitor.state`.
    pub fn pump(&mut self, broker: &mut Broker, mapped: &[WlSurface]) -> bool {
        let mut did = false;
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some((request, command)) = next else {
                break;
            };
            did = true;
            if self.manager.is_some() {
                self.wish.apply(command, now_ms());
            }
            broker.complete(request, Ok(reply(self.manager.is_some())));
        }
        self.reconcile(mapped);
        did | self.publish(broker)
    }

    /// Make the inhibitor object match the wish: on the surface [`choose`] picks, or gone.
    fn reconcile(&mut self, mapped: &[WlSurface]) {
        let Some(manager) = self.manager.clone() else {
            return;
        };
        let held = self.held.as_ref().map(|(surface, _)| surface);
        let target = choose(self.wish.state().enabled, held, mapped);
        if target == held {
            return;
        }
        let target = target.cloned();
        self.release();
        if let Some(surface) = target {
            let inhibitor = manager.create_inhibitor(&surface, &self.qh, InhibitorData);
            self.held = Some((surface, inhibitor));
        }
    }

    fn publish(&mut self, broker: &mut Broker) -> bool {
        let state = self.wish.state();
        if self.published == Some(state) {
            return false;
        }
        match serde_json::to_value(state) {
            Ok(payload) => {
                if let Err(err) = broker.publish(CHANNEL, payload) {
                    tracing::warn!("publishing {CHANNEL}: {err}");
                }
            }
            Err(err) => tracing::warn!("encoding {CHANNEL}: {err}"),
        }
        self.published = Some(state);
        true
    }

    /// `surface` is about to be destroyed: let go of the inhibitor first if it sits on it. The
    /// next [`pump`](Self::pump) moves it to another surface.
    pub fn surface_gone(&mut self, surface: &WlSurface) {
        if self.held.as_ref().is_some_and(|(held, _)| held == surface) {
            self.release();
        }
    }

    /// Destroy the inhibitor object, if there is one.
    pub fn release(&mut self) {
        if let Some((_, inhibitor)) = self.held.take() {
            inhibitor.destroy();
        }
    }
}

/// User data of the manager.
pub(crate) struct ManagerData;

/// User data of an inhibitor.
pub(crate) struct InhibitorData;

impl Dispatch2<ZwpIdleInhibitManagerV1, App> for ManagerData {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpIdleInhibitManagerV1,
        _: <ZwpIdleInhibitManagerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        // The manager has no events.
    }
}

impl Dispatch2<ZwpIdleInhibitorV1, App> for InhibitorData {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpIdleInhibitorV1,
        _: <ZwpIdleInhibitorV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        // The inhibitor has no events.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_off_without_a_time() {
        let state = Wish::default().state();
        assert!(!state.enabled);
        assert_eq!(state.enabled_since, None);
    }

    #[test]
    fn enable_sets_the_time_on_the_off_to_on_edge_only() {
        let mut wish = Wish::default();
        wish.apply(Command::Enable, 1_000);
        assert_eq!(wish.state().enabled_since, Some(1_000));
        wish.apply(Command::Enable, 2_000);
        assert_eq!(wish.state().enabled_since, Some(1_000));
        assert!(wish.state().enabled);
    }

    #[test]
    fn disable_clears_the_time_and_is_idempotent() {
        let mut wish = Wish::default();
        wish.apply(Command::Disable, 5);
        assert_eq!(wish.state(), Wish::default().state());
        wish.apply(Command::Enable, 10);
        wish.apply(Command::Disable, 20);
        assert!(!wish.state().enabled);
        assert_eq!(wish.state().enabled_since, None);
    }

    #[test]
    fn toggle_flips_and_times_each_new_on() {
        let mut wish = Wish::default();
        wish.apply(Command::Toggle, 1);
        assert_eq!(wish.state().enabled_since, Some(1));
        wish.apply(Command::Toggle, 2);
        assert_eq!(wish.state().enabled_since, None);
        wish.apply(Command::Toggle, 3);
        assert_eq!(wish.state().enabled_since, Some(3));
    }

    #[test]
    fn nothing_holds_it_while_it_is_not_wanted() {
        assert_eq!(choose(false, None, &["bar"]), None);
        assert_eq!(choose(false, Some(&"bar"), &["bar"]), None);
    }

    #[test]
    fn the_first_mapped_surface_gets_it() {
        assert_eq!(choose(true, None, &["bar", "dock"]), Some(&"bar"));
    }

    #[test]
    fn it_stays_on_its_surface_while_that_is_mapped() {
        assert_eq!(choose(true, Some(&"dock"), &["bar", "dock"]), Some(&"dock"));
    }

    #[test]
    fn it_moves_when_its_surface_goes_away() {
        assert_eq!(choose(true, Some(&"bar"), &["dock"]), Some(&"dock"));
        assert_eq!(
            choose(true, Some(&"bar"), &["dock", "panel"]),
            Some(&"dock")
        );
    }

    #[test]
    fn with_no_surface_it_waits_and_comes_back_with_the_next_one() {
        assert_eq!(choose(true, Some(&"bar"), &[]), None);
        assert_eq!(choose(true, None, &[] as &[&str]), None);
        assert_eq!(choose(true, None, &["bar"]), Some(&"bar"));
    }

    #[test]
    fn disabling_without_a_surface_stays_off_when_one_appears() {
        let mut wish = Wish::default();
        wish.apply(Command::Enable, 1);
        // No surface: the wish is kept and reported.
        assert!(wish.state().enabled);
        assert_eq!(choose(wish.state().enabled, None, &[] as &[&str]), None);
        wish.apply(Command::Disable, 2);
        assert_eq!(choose(wish.state().enabled, None, &["bar"]), None);
    }
}
