//! `shell.lua`: config written as a program, and later (W2-07, W2-08) hooks on the bus.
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
//!
//! # Limits
//!
//! Every run of scripts gets [`CONFIG_BUDGET`] in total. A script that doesn't return by then is
//! stopped by an instruction hook (`sandbox`), the layer is left out and the error is
//! logged with the file name. A native function can't be interrupted by a hook: a long
//! `string.find` finishes first. The host then gives up waiting after a further [`GRACE`]
//! and abandons that thread, which ends by itself once the call returns; the next request starts
//! a new one. Each VM is limited to [`MEMORY_LIMIT`] bytes.

mod config;
mod sandbox;
mod thread;

use std::sync::mpsc;
use std::time::Duration;

use crate::config::paths::LuaLayer;
use thread::Thread;
pub use thread::{Configure, LayerResult, Request};

/// How long the scripts of one startup or reload may run, all together.
pub const CONFIG_BUDGET: Duration = Duration::from_secs(2);

/// How long past the budget the host waits for a thread that a hook couldn't stop.
pub const GRACE: Duration = Duration::from_secs(1);

/// The Lua thread, started on first use.
#[derive(Default)]
pub struct LuaHost {
    thread: Option<Thread>,
}

impl LuaHost {
    pub fn new() -> Self {
        Self::default()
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
                let thread =
                    Thread::spawn().map_err(|err| format!("starting the Lua thread: {err}"))?;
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
    pub fn configure(
        &mut self,
        layers: Vec<LuaLayer>,
        reply: impl FnOnce(Vec<LayerResult>) + Send + 'static,
    ) -> Result<(), String> {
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

    /// The last `configure` is the running config.
    pub fn adopt(&mut self) {
        // Nothing to adopt on a thread that isn't there.
        if let Some(thread) = &self.thread {
            let _ = thread.requests.send(Request::Adopt);
        }
    }

    /// The last `configure` isn't used.
    pub fn discard(&mut self) {
        // Nothing to discard on a thread that isn't there.
        if let Some(thread) = &self.thread {
            let _ = thread.requests.send(Request::Discard);
        }
    }

    /// Lets go of the thread without waiting. An idle one ends at once and drops its VMs; one that
    /// is stuck in a native function ends when that returns. A request after this starts a new one.
    pub fn abandon(&mut self) {
        self.thread = None;
    }

    /// Stops the thread and waits for it for up to `patience`, so that its VMs are dropped before
    /// the process ends. A stuck thread is left to the process exit.
    pub fn shutdown(&mut self, patience: Duration) {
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
mod tests;
