//! Wayland protocols the shell speaks beyond layer-shell: one file per protocol.
//!
//! Each protocol file follows the same shape, so the next one can copy it:
//!
//! - a pure reducer (plain types and functions, unit-tested) that owns the protocol's state and
//!   decides what a snapshot looks like;
//! - the glue: `bind` (a missing global is logged once and means "unavailable", never an error),
//!   the `Dispatch2` impls that turn events into reducer calls, and a `pump` that runs the queued
//!   commands and publishes.
//!
//! [`Wayland`] holds them all, so [`App`](crate::App) needs one field, one `bind`, one `register`
//! and one `pump`. Commands and events go through the broker like `shell.popup.*` does: handlers
//! parse and queue (see [`register_queued`]), `pump` answers them, and a state channel is
//! published only when its snapshot differs from the last one published. `pump` runs once per
//! turn of the loop, so several protocol events in one dispatch cost one publish.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde::de::DeserializeOwned;
use serde_json::Value;
use smithay_client_toolkit::reexports::client::{
    QueueHandle,
    globals::GlobalList,
    protocol::{wl_seat::WlSeat, wl_surface::WlSurface},
};
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::shell::MonitorList;

use crate::app::App;

pub(crate) mod idle;
pub(crate) mod idle_inhibitor;
pub(crate) mod screencopy;
pub(crate) mod toplevels;

/// Every protocol bound for the shell, in one place.
pub(crate) struct Wayland {
    pub toplevels: toplevels::Toplevels,
    pub idle: idle::Idle,
    pub idle_inhibitor: idle_inhibitor::IdleInhibitor,
    pub screencopy: screencopy::Screencopy,
}

impl Wayland {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Self {
        Self {
            toplevels: toplevels::Toplevels::bind(globals, qh),
            idle: idle::Idle::bind(globals, qh, idle::DEFAULT_TIMEOUTS_MS),
            idle_inhibitor: idle_inhibitor::IdleInhibitor::bind(globals, qh),
            screencopy: screencopy::Screencopy::bind(globals, qh),
        }
    }

    /// Handle the commands of each protocol on `broker`.
    pub fn register(&self, broker: &mut Broker) -> Result<(), SchemaError> {
        self.toplevels.register(broker)?;
        self.idle_inhibitor.register(broker)?;
        self.screencopy.register(broker)
    }

    /// Run the queued commands, answer them and publish what changed. Returns whether it did
    /// anything, which means the broker has something to deliver. `seat` is asked for only by a
    /// command that needs one.
    /// `mapped` are the visible layer surfaces, in order of preference. `monitors` lists the
    /// connected outputs and is asked for only by a command that needs it.
    pub fn pump(
        &mut self,
        broker: &mut Broker,
        seat: impl Fn() -> Option<WlSeat>,
        mapped: &[WlSurface],
        monitors: impl Fn() -> MonitorList,
    ) -> bool {
        self.toplevels.pump(broker, &seat)
            | self.idle.pump(broker)
            | self.idle_inhibitor.pump(broker, mapped)
            | self.screencopy.pump(broker, &monitors)
    }
}

/// Commands waiting for [`Wayland::pump`].
pub(crate) type Queue<C> = Rc<RefCell<VecDeque<(RequestId, C)>>>;

/// Register `channel` so that its payload, parsed as `A` and turned into a `C` by `wrap`, waits
/// on `queue`. A payload that doesn't parse is refused here; the command is answered by `pump`.
pub(crate) fn register_queued<A: DeserializeOwned + 'static, C: 'static>(
    broker: &mut Broker,
    queue: &Queue<C>,
    channel: &'static str,
    wrap: fn(A) -> C,
) -> Result<(), SchemaError> {
    let queue = queue.clone();
    let handler = move |request, payload: &Value| match serde_json::from_value::<A>(payload.clone())
    {
        Ok(args) => {
            queue.borrow_mut().push_back((request, wrap(args)));
            Outcome::Pending
        }
        Err(err) => Outcome::Fail(ErrorPayload {
            code: ErrorCode::InvalidPayload,
            message: format!("invalid payload for command '{channel}': {err}"),
        }),
    };
    broker.register_command(channel, Box::new(handler))
}
