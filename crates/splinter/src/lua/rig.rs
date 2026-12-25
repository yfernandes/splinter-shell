//! For tests: scripts on a real Lua thread, and a main loop with a broker as in `run.rs`, without
//! Wayland or services. What scripts do is read from the log.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use calloop::EventLoop;
use serde_json::Value;
use splinter_ipc::broker::{Broker, Outbound};
use splinter_ipc::interest::Transition;
use splinter_ipc::ui_state::UiState;
use tracing_subscriber::fmt::MakeWriter;

use super::LuaHost;
use super::tests::{Dir, THREADS};
use super::thread::LayerResult;
use crate::config::paths::{LuaKind, LuaLayer};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Captured {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

/// Everything the test binary logged so far, at every level. The subscriber is a global one: a
/// per-thread one would miss the Lua thread.
pub fn whole_log() -> String {
    static LOG: OnceLock<Captured> = OnceLock::new();
    let captured = LOG.get_or_init(|| {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(captured.clone())
            .with_ansi(false)
            .with_thread_names(true)
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("the only global subscriber");
        captured
    });
    String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned()
}

pub struct Rig {
    pub host: LuaHost,
    pub broker: Broker,
    pub ui: UiState,
    pub transitions: Vec<Transition>,
    /// What the broker had for clients that aren't scripts.
    pub others: Vec<Outbound>,
    pub event_loop: EventLoop<'static, ()>,
    pub dir: Dir,
    /// Other tests count the threads named `lua`.
    _threads: MutexGuard<'static, ()>,
}

impl Rig {
    /// Starts like the shell does: the script runs while nobody answers, then the loop begins.
    pub fn start(script: &str) -> Self {
        let mut rig = Self::before_the_loop(script);
        rig.connect();
        rig
    }

    pub fn before_the_loop(script: &str) -> Self {
        let threads = THREADS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        whole_log();
        let dir = Dir::new();
        let layer = dir.layer(LuaKind::User, script);
        let mut host = LuaHost::new();
        for result in host.configure_and_wait(vec![layer]).unwrap() {
            result.outcome.unwrap();
        }
        host.adopt();
        let mut broker = Broker::new();
        let ui = UiState::register(&mut broker).unwrap();
        Self {
            host,
            broker,
            ui,
            transitions: Vec::new(),
            others: Vec::new(),
            event_loop: EventLoop::try_new().unwrap(),
            dir,
            _threads: threads,
        }
    }

    pub fn connect(&mut self) {
        self.host.connect(&self.event_loop.handle()).unwrap();
    }

    /// Sleeps until a message arrives or `timeout` passes, without handling it.
    pub fn dispatch(&mut self, timeout: Duration) {
        self.event_loop.dispatch(timeout, &mut ()).unwrap();
    }

    /// One turn of the main loop.
    pub fn turn(&mut self, timeout: Duration) {
        self.dispatch(timeout);
        self.host.settle(&mut self.broker);
        self.ui.run(&mut self.broker);
        self.host.retry(&mut self.broker);
        self.transitions
            .extend(std::iter::from_fn(|| self.broker.drain_transition()));
        self.pass_on();
    }

    /// Hands out what the broker has, and nothing else.
    pub fn pass_on(&mut self) {
        while let Some(outbound) = self.broker.drain_one() {
            self.others.extend(self.host.deliver(outbound));
        }
    }

    pub fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}; the log:\n{}",
                self.log()
            );
            self.turn(Duration::from_millis(5));
        }
    }

    /// Turns until the script's log has `text`.
    pub fn says(&mut self, text: &str) {
        self.until(text, |rig| rig.log().contains(text));
    }

    /// Long enough for something that shouldn't happen to happen.
    pub fn linger(&mut self) {
        for _ in 0..20 {
            self.turn(Duration::from_millis(5));
        }
    }

    pub fn publish(&mut self, channel: &str, payload: Value) {
        self.broker.publish(channel, payload).unwrap();
    }

    /// Runs `script` as the new file of a reload, without adopting or discarding it.
    pub fn reload(&mut self, script: &str) -> Vec<LayerResult> {
        let layer = LuaLayer {
            kind: LuaKind::User,
            path: self.dir.write("shell.lua", script),
        };
        let (answer, answers) = std::sync::mpsc::channel();
        self.host
            .configure(vec![layer], move |results| {
                let _ = answer.send(results);
            })
            .unwrap();
        let mut results = None;
        self.until("the reload", |_| {
            results = answers.try_recv().ok();
            results.is_some()
        });
        results.unwrap()
    }

    /// The log lines about this script, with its path as `<dir>/shell.lua`.
    pub fn log(&self) -> String {
        let dir = self.dir.0.to_str().unwrap();
        whole_log()
            .lines()
            .filter(|line| line.contains(&format!("{dir}/")))
            .map(|line| line.replace(dir, "<dir>") + "\n")
            .collect()
    }

    /// How often the script's log has `text`.
    pub fn count(&self, text: &str) -> usize {
        self.log().matches(text).count()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.host.shutdown(Duration::from_secs(8));
    }
}
