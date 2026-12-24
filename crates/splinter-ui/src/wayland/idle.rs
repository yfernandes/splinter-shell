//! `idle.state`: whether the user is idle, through `ext_idle_notifier_v1`. Spec:
//! `docs/services.md` -> idle.
//!
//! The compositor does all the timing: we ask it for one notification object per seat and
//! timeout, and it says `idled` and `resumed`. We run no timers and never poll.
//!
//! The objects come from `get_idle_notification`, not from `get_input_idle_notification`
//! (protocol version 2). Only the first respects idle inhibitors: while a video player, or
//! anything else holding a `zwp_idle_inhibitor_v1` on a visible surface, keeps the compositor
//! from going idle, the notification never fires, so a lock or dim policy built on this channel
//! doesn't lock under a movie. The input-only variant reports raw input and would ignore them.
//!
//! [`Reducer`] holds the state and decides what to publish:
//!
//! - Each report is about one timeout (`timeout_ms`), as the payload says. The user counts as
//!   idle for a timeout only when every seat is idle for it, so one active seat resumes it. With
//!   no seat at all nobody is idle.
//! - Reports are edges, and the broker caches only the last one. Two edges can come in one
//!   dispatch (a click resumes the 60 s and the 300 s notification together), and both are
//!   published, in an order that leaves the cache true: resumes go from the longest timeout to
//!   the shortest, so the last value after "all resumed" says the shortest timeout is active,
//!   which implies every longer one. Idles go from the shortest to the longest, so the last value
//!   after "all idle" says the longest timeout is reached, which implies the shorter ones.
//! - A timeout is never reported twice in a row with the same value, and nothing is published
//!   before the first edge: a late subscriber then gets no value, as with zig-shell, instead of
//!   a guess.

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{Connection, QueueHandle, globals::GlobalList, protocol::wl_seat::WlSeat},
        protocols::ext::idle_notify::v1::client::{
            ext_idle_notification_v1::{self, ExtIdleNotificationV1},
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        },
    },
};
use splinter_ipc::broker::Broker;
use splinter_ipc::schema::idle::IdleState;

use crate::app::App;

const CHANNEL: &str = "idle.state";

/// What zig-shell watches: 60 s for dimming, 300 s for locking.
pub(crate) const DEFAULT_TIMEOUTS_MS: &[u32] = &[60_000, 300_000];

#[derive(Debug)]
struct SeatState {
    id: u64,
    /// Whether the seat is idle, one entry per timeout of the reducer.
    idle: Vec<bool>,
}

/// The idleness of every seat and what has been published about it.
#[derive(Debug)]
pub(crate) struct Reducer {
    /// Ascending, without repeats.
    timeouts: Vec<u32>,
    seats: Vec<SeatState>,
    next_seat: u64,
    /// What the last report of each timeout said. A timeout never reported counts as active.
    reported: Vec<bool>,
}

impl Reducer {
    pub fn new(timeouts: &[u32]) -> Self {
        let mut timeouts = timeouts.to_vec();
        timeouts.sort_unstable();
        timeouts.dedup();
        Self {
            reported: vec![false; timeouts.len()],
            timeouts,
            seats: Vec::new(),
            next_seat: 0,
        }
    }

    pub fn timeouts(&self) -> &[u32] {
        &self.timeouts
    }

    /// A seat appeared. It starts active: the compositor says `idled` when it is not.
    pub fn add_seat(&mut self) -> u64 {
        let id = self.next_seat;
        self.next_seat += 1;
        self.seats.push(SeatState {
            id,
            idle: vec![false; self.timeouts.len()],
        });
        id
    }

    /// A seat went away, idle or not. Whatever it held no longer counts, so the state can't stay
    /// stuck on a seat that will never say `resumed`.
    pub fn remove_seat(&mut self, id: u64) {
        self.seats.retain(|seat| seat.id != id);
    }

    /// Seat `id` became idle or active for `timeout_ms`. Unknown seats and timeouts are ignored:
    /// the compositor may still have events in flight for an object we dropped.
    pub fn set(&mut self, id: u64, timeout_ms: u32, idle: bool) {
        let Ok(slot) = self.timeouts.binary_search(&timeout_ms) else {
            return;
        };
        if let Some(seat) = self.seats.iter_mut().find(|seat| seat.id == id) {
            seat.idle[slot] = idle;
        }
    }

    /// The reports to publish now, in publishing order, and note them as published.
    pub fn edges(&mut self) -> Vec<IdleState> {
        let now: Vec<bool> = (0..self.timeouts.len())
            .map(|slot| !self.seats.is_empty() && self.seats.iter().all(|seat| seat.idle[slot]))
            .collect();
        let report = |slot: usize, idle| IdleState {
            idle,
            timeout_ms: self.timeouts[slot],
        };
        let changed = |slot: &usize| now[*slot] != self.reported[*slot];
        let resumes = (0..now.len()).rev().filter(changed).filter(|s| !now[*s]);
        let idles = (0..now.len()).filter(changed).filter(|s| now[*s]);
        let edges = resumes
            .map(|slot| report(slot, false))
            .chain(idles.map(|slot| report(slot, true)))
            .collect();
        self.reported = now;
        edges
    }
}

/// A seat we watch, with its notification objects, one per timeout.
struct Watched {
    id: u64,
    seat: WlSeat,
    notifications: Vec<ExtIdleNotificationV1>,
}

/// The protocol's state in the [`App`].
pub(crate) struct Idle {
    /// `None` if the compositor lacks the global.
    notifier: Option<ExtIdleNotifierV1>,
    reducer: Reducer,
    watched: Vec<Watched>,
}

impl Idle {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>, timeouts: &[u32]) -> Self {
        // Version 1 has the notification that respects inhibitors, which is all we use.
        let notifier = match globals.bind(qh, 1..=1, NotifierData) {
            Ok(notifier) => Some(notifier),
            Err(err) => {
                tracing::info!("no idle state (ext_idle_notifier_v1: {err})");
                None
            }
        };
        Self {
            notifier,
            reducer: Reducer::new(timeouts),
            watched: Vec::new(),
        }
    }

    /// Watch `seat`, unless it already is.
    pub fn seat_added(&mut self, seat: &WlSeat, qh: &QueueHandle<App>) {
        let Some(notifier) = &self.notifier else {
            return;
        };
        if self.watched.iter().any(|watched| watched.seat == *seat) {
            return;
        }
        let id = self.reducer.add_seat();
        let notifications = self
            .reducer
            .timeouts()
            .iter()
            .map(|&timeout_ms| {
                notifier.get_idle_notification(
                    timeout_ms,
                    seat,
                    qh,
                    NotificationData {
                        seat: id,
                        timeout_ms,
                    },
                )
            })
            .collect();
        self.watched.push(Watched {
            id,
            seat: seat.clone(),
            notifications,
        });
    }

    /// Stop watching `seat`.
    pub fn seat_removed(&mut self, seat: &WlSeat) {
        let Some(index) = self.watched.iter().position(|w| w.seat == *seat) else {
            return;
        };
        let watched = self.watched.remove(index);
        self.reducer.remove_seat(watched.id);
        for notification in watched.notifications {
            notification.destroy();
        }
    }

    /// Publish what changed since the last call. Returns whether it published.
    pub fn pump(&mut self, broker: &mut Broker) -> bool {
        let edges = self.reducer.edges();
        let did = !edges.is_empty();
        for edge in edges {
            match serde_json::to_value(edge) {
                Ok(payload) => {
                    if let Err(err) = broker.publish(CHANNEL, payload) {
                        tracing::warn!("publishing {CHANNEL}: {err}");
                    }
                }
                Err(err) => tracing::warn!("encoding {CHANNEL}: {err}"),
            }
        }
        did
    }
}

/// User data of the notifier.
pub(crate) struct NotifierData;

/// User data of a notification: whose it is and for which timeout.
pub(crate) struct NotificationData {
    seat: u64,
    timeout_ms: u32,
}

impl Dispatch2<ExtIdleNotifierV1, App> for NotifierData {
    fn event(
        &self,
        _: &mut App,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        // The notifier has no events.
    }
}

impl Dispatch2<ExtIdleNotificationV1, App> for NotificationData {
    fn event(
        &self,
        app: &mut App,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        let idle = match event {
            ext_idle_notification_v1::Event::Idled => true,
            ext_idle_notification_v1::Event::Resumed => false,
            _ => return,
        };
        app.wayland
            .idle
            .reducer
            .set(self.seat, self.timeout_ms, idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(idle: bool, timeout_ms: u32) -> IdleState {
        IdleState { idle, timeout_ms }
    }

    fn reducer() -> (Reducer, u64) {
        let mut reducer = Reducer::new(&[60, 10]);
        let seat = reducer.add_seat();
        (reducer, seat)
    }

    #[test]
    fn timeouts_are_sorted_and_deduplicated() {
        let reducer = Reducer::new(&[300, 60, 300]);
        assert_eq!(reducer.timeouts(), [60, 300]);
    }

    #[test]
    fn nothing_is_published_before_the_first_edge() {
        let (mut reducer, _) = reducer();
        assert!(reducer.edges().is_empty());
        assert!(Reducer::new(&[10]).edges().is_empty());
    }

    #[test]
    fn a_timeout_reports_its_own_edge() {
        let (mut reducer, seat) = reducer();
        reducer.set(seat, 10, true);
        assert_eq!(reducer.edges(), [report(true, 10)]);
        reducer.set(seat, 60, true);
        assert_eq!(reducer.edges(), [report(true, 60)]);
    }

    #[test]
    fn the_same_state_is_never_published_twice() {
        let (mut reducer, seat) = reducer();
        reducer.set(seat, 10, true);
        reducer.set(seat, 10, true);
        assert_eq!(reducer.edges().len(), 1);
        assert!(reducer.edges().is_empty());
        reducer.set(seat, 10, false);
        reducer.set(seat, 10, false);
        assert_eq!(reducer.edges(), [report(false, 10)]);
        assert!(reducer.edges().is_empty());
        // Resumed without ever having been idle: nothing to say.
        reducer.set(seat, 60, false);
        assert!(reducer.edges().is_empty());
    }

    #[test]
    fn both_resumes_in_one_dispatch_are_published_longest_first() {
        let (mut reducer, seat) = reducer();
        reducer.set(seat, 10, true);
        reducer.set(seat, 60, true);
        assert_eq!(reducer.edges(), [report(true, 10), report(true, 60)]);
        reducer.set(seat, 10, false);
        reducer.set(seat, 60, false);
        // The cache keeps the last one: the shortest timeout is active, so all are.
        assert_eq!(reducer.edges(), [report(false, 60), report(false, 10)]);
    }

    #[test]
    fn both_idles_in_one_dispatch_end_on_the_longest() {
        let (mut reducer, seat) = reducer();
        reducer.set(seat, 60, true);
        reducer.set(seat, 10, true);
        assert_eq!(reducer.edges(), [report(true, 10), report(true, 60)]);
    }

    #[test]
    fn one_active_seat_keeps_the_user_active() {
        let mut reducer = Reducer::new(&[10]);
        let a = reducer.add_seat();
        let b = reducer.add_seat();
        reducer.set(a, 10, true);
        assert!(reducer.edges().is_empty());
        reducer.set(b, 10, true);
        assert_eq!(reducer.edges(), [report(true, 10)]);
        reducer.set(a, 10, false);
        assert_eq!(reducer.edges(), [report(false, 10)]);
    }

    #[test]
    fn removing_the_active_seat_lets_the_idle_ones_count() {
        let mut reducer = Reducer::new(&[10]);
        let a = reducer.add_seat();
        let b = reducer.add_seat();
        reducer.set(a, 10, true);
        assert!(reducer.edges().is_empty());
        reducer.remove_seat(b);
        assert_eq!(reducer.edges(), [report(true, 10)]);
    }

    #[test]
    fn removing_an_idle_seat_does_not_leave_the_state_idle() {
        let mut reducer = Reducer::new(&[10]);
        let a = reducer.add_seat();
        reducer.set(a, 10, true);
        reducer.edges();
        reducer.remove_seat(a);
        assert_eq!(reducer.edges(), [report(false, 10)]);
        // Late events of the removed seat change nothing.
        reducer.set(a, 10, true);
        assert!(reducer.edges().is_empty());
    }

    #[test]
    fn a_new_seat_starts_active_and_resumes_an_idle_state() {
        let mut reducer = Reducer::new(&[10]);
        let a = reducer.add_seat();
        reducer.set(a, 10, true);
        assert_eq!(reducer.edges(), [report(true, 10)]);
        let b = reducer.add_seat();
        assert_eq!(reducer.edges(), [report(false, 10)]);
        reducer.set(b, 10, true);
        assert_eq!(reducer.edges(), [report(true, 10)]);
    }

    #[test]
    fn unknown_timeouts_and_seats_are_ignored() {
        let (mut reducer, seat) = reducer();
        reducer.set(seat, 99, true);
        reducer.set(seat + 7, 10, true);
        assert!(reducer.edges().is_empty());
    }

    #[test]
    fn without_seats_nobody_is_idle() {
        let mut reducer = Reducer::new(&[10]);
        assert!(reducer.edges().is_empty());
        let a = reducer.add_seat();
        reducer.set(a, 10, true);
        reducer.edges();
        reducer.remove_seat(a);
        assert_eq!(reducer.edges(), [report(false, 10)]);
    }
}
