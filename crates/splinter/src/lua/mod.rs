//! `shell.lua`: config written as a program, and hooks on the bus.
//! Spec: `docs/sdk.md` → Lua, `docs/config.md` → Layering.
//!
//! The shell's own Lua file (the manifest's `lua`) runs first and the user's
//! `$XDG_CONFIG_HOME/<app_id>/shell.lua` after it, each in a VM of its own so that neither can
//! redefine the other's globals. Each one's config is merged on top of the TOML layers in that
//! order: the user's has the last word. A shell with neither file has no thread, no VM and no cost.
//!
//! # Threads
//!
//! All VMs live on one thread of their own ([`thread`]), made when the first file has to run. The
//! rest of the process talks to it through a channel of [`Request`]s and gets answers through a
//! closure, so that the main thread decides whether to wait. A script can never delay a frame.
//! What scripts want from the broker goes the other way, through messages that [`LuaHost::settle`]
//! applies; see [`bus`].
//!
//! # Limits
//!
//! Every run of scripts gets [`CONFIG_BUDGET`] in total. A script that doesn't return by then is
//! stopped by an instruction hook (`sandbox`), the layer is left out and the error is
//! logged with the file name. A native function can't be interrupted by a hook: a long
//! `string.find` finishes first. The host then gives up waiting after a further [`GRACE`]
//! and abandons that thread, which ends by itself once the call returns; the next request starts
//! a new one. Each VM is limited to [`MEMORY_LIMIT`] bytes. A callback gets [`CALLBACK_BUDGET`].

mod bus;
mod command;
mod config;
mod convert;
mod sandbox;
mod thread;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use calloop::channel::{Channel, Event, Sender, channel};
use splinter_ipc::broker::{Broker, Outbound};

use crate::config::paths::LuaLayer;
pub use bus::CALLBACK_BUDGET;
use bus::{Bus, FromLua, Port};
use thread::Thread;
pub use thread::{Configure, LayerResult, Request};

/// How long the scripts of one startup or reload may run, all together.
pub const CONFIG_BUDGET: Duration = Duration::from_secs(2);

/// How long past the budget the host waits for a thread that a hook couldn't stop.
pub const GRACE: Duration = Duration::from_secs(1);

/// How long a reload waits for the thread: it may be in a callback, then come the scripts.
pub const RELOAD_PATIENCE: Duration = CALLBACK_BUDGET
    .saturating_add(CONFIG_BUDGET)
    .saturating_add(GRACE);

/// The Lua thread, started on first use, and the main thread's side of what its scripts do on the
/// bus.
pub struct LuaHost {
    thread: Option<Thread>,
    /// How many threads there have been; the last one's id.
    threads: u64,
    bus: Bus,
    to_main: Sender<FromLua>,
    /// Until [`connect`](Self::connect).
    messages: Option<Channel<FromLua>>,
    /// Messages the loop has taken and [`settle`](Self::settle) hasn't.
    inbox: Rc<RefCell<VecDeque<FromLua>>>,
    /// Set once the main loop answers scripts.
    answering: Arc<AtomicBool>,
    /// Set while a reload waits for the thread.
    hurry: Arc<AtomicBool>,
}

impl Default for LuaHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LuaHost {
    pub fn new() -> Self {
        let (to_main, messages) = channel();
        Self {
            thread: None,
            threads: 0,
            bus: Bus::default(),
            to_main,
            messages: Some(messages),
            inbox: Rc::default(),
            answering: Arc::default(),
            hurry: Arc::default(),
        }
    }

    /// Lets the scripts' messages wake the main loop. From then on [`settle`](Self::settle) has to
    /// run after each turn.
    pub fn connect<D>(&mut self, handle: &calloop::LoopHandle<'_, D>) -> Result<(), String> {
        let Some(messages) = self.messages.take() else {
            return Ok(());
        };
        let inbox = self.inbox.clone();
        handle
            .insert_source(messages, move |event, _, _| {
                if let Event::Msg(message) = event {
                    inbox.borrow_mut().push_back(message);
                }
            })
            .map_err(|err| err.to_string())?;
        self.answering.store(true, Ordering::Release);
        Ok(())
    }

    /// Applies what the scripts asked for to the broker. Never waits.
    pub fn settle(&mut self, broker: &mut Broker) {
        self.bus.sweep(broker);
        loop {
            let Some(message) = self.inbox.borrow_mut().pop_front() else {
                return;
            };
            // Dropping one of a thread that was let go tells its script that no answer comes.
            if self.thread.as_ref().is_some_and(|t| t.id == message.thread) {
                self.bus.apply(broker, message.kind);
            }
        }
    }

    /// Subscribes to plugin channels that weren't there before. For after the plugins had
    /// their turn with the broker.
    pub fn retry(&mut self, broker: &mut Broker) {
        self.bus.retry(broker);
    }

    /// Passes on what the broker has for a script. Gives back what is for somebody else.
    pub fn deliver(&mut self, outbound: Outbound) -> Option<Outbound> {
        // Without a thread there are no subscriptions.
        let Some(thread) = &self.thread else {
            return Some(outbound);
        };
        match self.bus.deliver(outbound, &thread.mailbox) {
            Ok(tell) => {
                if tell {
                    let _ = thread.requests.send(Request::Events);
                }
                None
            }
            Err(outbound) => Some(outbound),
        }
    }

    /// Whether a thread exists. Without a `shell.lua` it never does.
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Sends a request, starting the thread if there is none or it is gone.
    pub fn send(&mut self, request: Request) -> Result<(), String> {
        let mut request = request;
        for _ in 0..2 {
            if !self.is_running() {
                // If there was one, it ended by a bug. Its VMs are gone.
                self.bus.reset();
                self.threads += 1;
                let port = Port {
                    thread: self.threads,
                    to_main: self.to_main.clone(),
                    answering: self.answering.clone(),
                    hurry: self.hurry.clone(),
                };
                let thread =
                    Thread::spawn(port).map_err(|err| format!("starting the Lua thread: {err}"))?;
                self.thread = Some(thread);
            }
            let Some(thread) = &self.thread else {
                break;
            };
            match thread.requests.send(request) {
                Ok(()) => return Ok(()),
                Err(mpsc::SendError(back)) => request = back,
            }
        }
        Err("the Lua thread isn't running".to_owned())
    }

    /// Runs `layers` and calls `reply` on the Lua thread with what each one gave, without waiting.
    ///
    /// A script that waits for a command stops waiting, so that the thread gets to this soon.
    pub fn configure(
        &mut self,
        layers: Vec<LuaLayer>,
        reply: impl FnOnce(Vec<LayerResult>) + Send + 'static,
    ) -> Result<(), String> {
        self.hurry.store(true, Ordering::Release);
        self.bus.commander.interrupt();
        self.send(Request::Configure(Configure {
            layers,
            budget: CONFIG_BUDGET,
            reply: Box::new(reply),
        }))
    }

    /// Like [`configure`](Self::configure), but waits: for the answer, and at most
    /// [`CONFIG_BUDGET`] plus [`GRACE`] for it. For startup, before there is anything to freeze.
    pub fn configure_and_wait(
        &mut self,
        layers: Vec<LuaLayer>,
    ) -> Result<Vec<LayerResult>, String> {
        let (answer, results) = mpsc::channel();
        self.configure(layers, move |results| {
            let _ = answer.send(results);
        })?;
        match results.recv_timeout(CONFIG_BUDGET + GRACE) {
            Ok(results) => Ok(results),
            Err(_) => {
                self.abandon();
                Err(format!(
                    "the Lua thread didn't answer within {:?}",
                    CONFIG_BUDGET + GRACE
                ))
            }
        }
    }

    fn reload_ended(&mut self) {
        self.hurry.store(false, Ordering::Release);
        self.bus.commander.reload_ended();
    }

    /// The last `configure` is the running config.
    pub fn adopt(&mut self) {
        self.reload_ended();
        // Nothing to adopt on a thread that isn't there.
        if let Some(thread) = &self.thread {
            let _ = thread.requests.send(Request::Adopt);
        }
    }

    /// The last `configure` isn't used.
    pub fn discard(&mut self) {
        self.reload_ended();
        // Nothing to discard on a thread that isn't there.
        if let Some(thread) = &self.thread {
            let _ = thread.requests.send(Request::Discard);
        }
    }

    /// Lets go of the thread without waiting. An idle one ends at once and drops its VMs; one that
    /// is stuck in a native function ends when that returns. A request after this starts a new one.
    ///
    /// Its subscriptions end with the next [`settle`](Self::settle).
    pub fn abandon(&mut self) {
        self.reload_ended();
        self.bus.reset();
        self.thread = None;
    }

    /// Stops the thread and waits for it for up to `patience`, so that its VMs are dropped before
    /// the process ends. A stuck thread is left to the process exit.
    pub fn shutdown(&mut self, patience: Duration) {
        // Whoever waits for a command stops waiting.
        self.bus.reset();
        let Some((requests, handle)) = self.thread.take().map(Thread::into_parts) else {
            return;
        };
        drop(requests);
        let end = std::time::Instant::now() + patience;
        while !handle.is_finished() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        if handle.is_finished() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod rig;
#[cfg(test)]
pub(crate) mod tests;
