//! Runs real plugin packages without a compositor: the supervisor, the broker, the services
//! thread and a loop, wired as in `src/run.rs`.
//!
//! The test file has to declare `config` and `plugins` at its root, see `tests/plugins.rs`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use calloop::EventLoop;
use calloop::channel::Event;
use serde_json::Value;
use splinter_ipc::broker::Broker;
use splinter_services::ctx::ServiceMessage;
use splinter_services::runtime::Services;

use crate::config::load::load_shell;
use crate::config::paths::Env;
use crate::plugins::{Options, Plugins};

/// How long [`Running::until`] waits before it fails the test.
const PATIENCE: Duration = Duration::from_secs(20);

/// A temporary shell directory, removed on drop.
pub struct Files {
    pub root: PathBuf,
}

impl Files {
    /// `name` must be unique among the tests of the binary.
    pub fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("splinter-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            root: root.canonicalize().unwrap(),
        }
    }

    pub fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A package at `plugins/<name>` with `service` as its executable. `NAME` in `manifest` is
    /// replaced.
    pub fn package(&self, name: &str, manifest: &str, service: &str) {
        let entry = format!("plugins/{name}/service");
        self.write(
            &format!("plugins/{name}/plugin.toml"),
            &manifest.replace("NAME", name),
        );
        self.write(&entry, service);
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(self.root.join(entry), mode).unwrap();
    }

    /// Writes `shell.toml` with these plugin tables.
    pub fn manifest(&self, plugins: &str) {
        let head = "app_id = \"test\"\nui = \"ui.js\"\n";
        self.write("shell.toml", &format!("{head}{plugins}"));
    }

    pub fn read(&self, path: impl AsRef<Path>) -> Option<String> {
        std::fs::read_to_string(self.root.join(path)).ok()
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The parts of the daemon that plugins need.
pub struct Running {
    pub broker: Broker,
    pub plugins: Plugins,
    services: Option<Services>,
    event_loop: EventLoop<'static, ()>,
    inbox: Rc<RefCell<VecDeque<ServiceMessage>>>,
    /// The longest turn so far, dispatch excluded: what a frame could have had to wait.
    pub longest_turn: Duration,
}

impl Running {
    pub fn new(options: Options) -> Self {
        let event_loop: EventLoop<'static, ()> = EventLoop::try_new().unwrap();
        let handle = event_loop.handle();
        let (services, messages) = Services::spawn().unwrap();
        let inbox: Rc<RefCell<VecDeque<ServiceMessage>>> = Rc::default();
        let queued = inbox.clone();
        handle
            .insert_source(messages, move |event, _, ()| {
                if let Event::Msg(message) = event {
                    queued.borrow_mut().push_back(message);
                }
            })
            .unwrap();
        let (plugins, wakeups) = Plugins::with_options(options).unwrap();
        handle.insert_source(wakeups, |(), (), ()| {}).unwrap();
        Self {
            broker: Broker::new(),
            plugins,
            services: Some(services),
            event_loop,
            inbox,
            longest_turn: Duration::ZERO,
        }
    }

    /// Loads the shell in `files` and applies its plugins: the start, or a reload.
    pub fn load(&mut self, files: &Files) {
        let env = Env {
            home: Some(files.root.join("home").into()),
            cwd: files.root.clone(),
            ..Env::default()
        };
        let loaded = load_shell(&env, files.root.as_os_str()).unwrap();
        let services = self.services.as_mut().unwrap();
        self.plugins.apply(&loaded, services, &mut self.broker);
        self.plugins.sync(&mut self.broker);
    }

    /// One turn of the loop. Returns whether something woke it.
    pub fn turn(&mut self, wait: Duration) -> bool {
        let before = Instant::now();
        self.event_loop.dispatch(wait, &mut ()).unwrap();
        let start = Instant::now();
        while let Some(message) = self.inbox.borrow_mut().pop_front() {
            self.services
                .as_mut()
                .unwrap()
                .apply(&mut self.broker, message);
        }
        self.plugins.receive();
        self.plugins.sync(&mut self.broker);
        while let Some(transition) = self.broker.drain_transition() {
            self.plugins.forward(&transition);
        }
        self.longest_turn = self.longest_turn.max(start.elapsed());
        start - before < wait
    }

    /// Turns the loop until `done`, and fails the test if that takes too long.
    pub fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for: {what}");
            self.turn(Duration::from_millis(50));
        }
    }

    /// `state` in `bus.service.<alias>`.
    pub fn state(&self, alias: &str) -> String {
        self.status(alias)["state"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    pub fn status(&self, alias: &str) -> Value {
        self.broker
            .last_value(&format!("bus.service.{alias}"))
            .map_or(Value::Null, |v| v["value"].clone())
    }

    /// Public state `ext.<channel>`, or `None` while it is absent.
    pub fn value(&self, channel: &str) -> Option<Value> {
        self.broker
            .last_value(&format!("ext.{channel}"))?
            .get("value")
            .cloned()
    }

    /// The daemon's shutdown. Returns how long the plugins took.
    pub fn stop(mut self) -> Duration {
        let start = Instant::now();
        self.plugins.shutdown(&mut self.broker);
        let took = start.elapsed();
        let services = self.services.take().unwrap();
        assert!(services.shutdown(&mut self.broker, Duration::from_secs(1)));
        took
    }
}

static LOG: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();

struct Log;

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        LOG.get_or_init(Default::default)
            .lock()
            .unwrap()
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Starts collecting the log of every thread at the most detailed level. Call it first in a test
/// that uses [`log`].
pub fn capture_log() {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(|| Log)
        .try_init();
}

/// The lines so far, from every test of the binary, that contain `text`.
pub fn log(text: &str) -> Vec<String> {
    let log = LOG.get_or_init(Default::default).lock().unwrap();
    String::from_utf8_lossy(&log)
        .lines()
        .filter(|line| line.contains(text))
        .map(str::to_owned)
        .collect()
}
