//! Hyprland events, state and channel payloads, and the service that keeps them current.
//!
//! Channels: `hyprland.workspaces`, `.active_workspace`, `.clients`, `.monitors`,
//! `.active_window`. Command: `hyprland.dispatch`.
//!
//! # How it stays current
//!
//! 1. Connect to the **event** socket first, then ask for the state on the request socket. An
//!    event that happens in between waits in the socket, so nothing is lost. Events that arrive
//!    before the first answer are kept and applied on top of it.
//! 2. Events change the state at once where they carry enough ([`state::State::apply`]).
//! 3. Some events don't: a new workspace or monitor arrives as a name, a title change as an
//!    address. Those ([`needs_refresh`]) ask for the state again, **coalesced**: the first one
//!    arms a short timer and everything that arrives before it fires shares one refresh.
//!    Whatever happens while a refresh is out is followed by one more, because its answer may
//!    be older than an event we already applied.
//! 4. Whole snapshots go out, and only the ones that changed.
//!
//! Every request is a connection of its own with a deadline, and runs as a task beside the loop
//! that reads events and takes commands. A compositor that stops answering costs a timeout, not
//! a stuck dispatch queue or a service that can't be stopped.
//!
//! # When Hyprland is not there
//!
//! The channels get their empty snapshots, once, and the service keeps trying with [`Backoff`]:
//! 0.5 s doubling to 30 s, ten times. [`Backoff`] has an attempt limit so that a machine without
//! Hyprland isn't woken for ever. Running out of attempts is not giving up: the service then
//! waits on an inotify watch of `$XDG_RUNTIME_DIR/hypr` and `/tmp/hypr` (no timer, no wake-ups)
//! and starts over when something appears there, or when a `hyprland.dispatch` arrives, which is
//! a person asking for something. Without a directory to watch it tries again every
//! [`Config::slow_retry`].
//!
//! A Hyprland that restarts gets a new `HYPRLAND_INSTANCE_SIGNATURE`, which our environment
//! can't follow. The [`socket::Locator`] looks for the one other live instance when the configured
//! one is gone; see there for what it can and can't do. A restart also ends the Wayland
//! connection the whole shell runs on, so in practice this is the safety net, not the common
//! path.
//!
//! A refresh that fails, or a stream that ends, counts as losing Hyprland: the snapshots are
//! emptied and the cycle above starts again, which hydrates anew.

pub mod parse;
pub mod socket;
pub mod state;
pub mod types;

use std::future::{Future, pending};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use splinter_ipc::schema::hyprland::{
    HyprlandActiveWindow, HyprlandActiveWorkspace, HyprlandClientList, HyprlandDispatchArgs,
    HyprlandMonitorList, HyprlandWorkspaceList,
};
use splinter_ipc::schema::shell::OkReply;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult, Stopped};
use crate::runtime::{Backoff, Service};

use self::socket::{EventStream, Locator, Snapshot};
use self::state::State;
use self::types::Event;

const WORKSPACES: &str = "hyprland.workspaces";
const ACTIVE_WORKSPACE: &str = "hyprland.active_workspace";
const CLIENTS: &str = "hyprland.clients";
const MONITORS: &str = "hyprland.monitors";
const ACTIVE_WINDOW: &str = "hyprland.active_window";
const DISPATCH: &str = "hyprland.dispatch";

/// Most dispatches in flight at once. Each is a short connection with a deadline, so this only
/// bounds a flood while the compositor is wedged.
const MAX_DISPATCHES: usize = 16;

/// Most events kept while the first answer is on its way.
const MAX_BACKLOG: usize = 1024;

/// Timings, so tests don't have to wait for the real ones.
#[derive(Clone)]
struct Config {
    /// To connect to the event socket.
    connect: Duration,
    /// For one request, from connecting to the last byte.
    request: Duration,
    /// How long the first event that needs a refresh waits for others to share it.
    quiet: Duration,
    /// A connection that lasted this long was healthy, so the next loss starts over with the
    /// shortest delay.
    healthy: Duration,
    /// Delays between attempts to reach Hyprland.
    backoff: Backoff,
    /// Wait between attempts once the backoff is spent and there is nothing to watch.
    slow_retry: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(1),
            request: Duration::from_secs(2),
            quiet: Duration::from_millis(75),
            healthy: Duration::from_secs(30),
            backoff: Backoff::default(),
            slow_retry: Duration::from_secs(600),
        }
    }
}

/// What the process knows of where Hyprland is.
struct Env {
    signature: Option<String>,
    /// The `hypr` directories to look in.
    bases: Vec<PathBuf>,
}

impl Env {
    fn from_process() -> Self {
        Self {
            signature: std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
                .ok()
                .filter(|signature| !signature.is_empty()),
            bases: socket::base_dirs(
                std::env::var_os("XDG_RUNTIME_DIR")
                    .filter(|dir| !dir.is_empty())
                    .map(PathBuf::from)
                    .as_deref(),
            ),
        }
    }
}

/// Declares the service: five state channels and `hyprland.dispatch`.
///
/// Unavailable is empty lists and empty strings. It carries on without Hyprland, see the module
/// docs.
pub fn service() -> Service {
    let empty = State::new();
    Service::new("hyprland", |ctx, commands| {
        run(ctx, commands, Env::from_process(), Config::default())
    })
    .event(WORKSPACES, &empty.workspaces())
    .event(ACTIVE_WORKSPACE, &empty.active_workspace())
    .event(CLIENTS, &empty.clients())
    .event(MONITORS, &empty.monitors())
    .event(ACTIVE_WINDOW, &empty.active_window())
    .command(DISPATCH)
    // For a panic. A missing Hyprland is handled inside.
    .restart(Backoff::default())
}

/// Whether `event` is one that the state can't follow by itself and has to ask for again.
///
/// `line` is the raw line, for the events the parser doesn't know by name.
fn needs_refresh(line: &str, event: &Event) -> bool {
    match event {
        // A name where the state needs the monitor, window count or id that goes with it.
        Event::CreateWorkspace { .. }
        | Event::CreateWorkspaceV2 { .. }
        | Event::DestroyWorkspace { .. }
        | Event::MonitorAdded { .. }
        | Event::MonitorAddedV2 { .. }
        | Event::MonitorRemoved { .. } => true,
        Event::Unknown => parse::split_line(line).is_ok_and(|(name, _)| {
            // Titles, and workspaces that were renamed or moved to another monitor. Their `v2`
            // twins carry the same news.
            matches!(
                name,
                "windowtitle"
                    | "windowtitlev2"
                    | "renameworkspace"
                    | "moveworkspace"
                    | "moveworkspacev2"
            )
        }),
        _ => false,
    }
}

/// When to ask for the state again.
#[derive(Debug, Default)]
struct Refresh {
    wanted: bool,
    due: Option<Instant>,
    in_flight: bool,
    /// An event arrived while a question was out, so its answer may be older than the state.
    raced: bool,
}

impl Refresh {
    /// An event needs a refresh. The first one arms the timer; the rest join it.
    fn want(&mut self, now: Instant, quiet: Duration) {
        if !self.wanted {
            self.wanted = true;
            self.due = Some(now + quiet);
        }
    }

    /// Any event was seen.
    fn event_seen(&mut self) {
        if self.in_flight {
            self.raced = true;
        }
    }

    /// When to start the next refresh. Never while one is out: they don't overlap.
    fn due(&self) -> Option<Instant> {
        if self.in_flight { None } else { self.due }
    }

    fn start(&mut self) {
        self.wanted = false;
        self.due = None;
        self.in_flight = true;
        self.raced = false;
    }

    fn finish(&mut self, now: Instant, quiet: Duration) {
        self.in_flight = false;
        if self.raced {
            self.raced = false;
            self.want(now, quiet);
        }
        if self.wanted {
            // Asked again while out: not before another quiet period, which bounds the rate.
            self.due = Some(now + quiet);
        }
    }
}

/// What was last published, so that only changes go out.
#[derive(Default)]
struct Published {
    workspaces: Option<HyprlandWorkspaceList>,
    active_workspace: Option<HyprlandActiveWorkspace>,
    clients: Option<HyprlandClientList>,
    monitors: Option<HyprlandMonitorList>,
    active_window: Option<HyprlandActiveWindow>,
}

fn publish_changed<T: serde::Serialize + PartialEq>(
    ctx: &ServiceCtx,
    channel: &str,
    last: &mut Option<T>,
    now: T,
) {
    if last.as_ref() != Some(&now) {
        ctx.publish(channel, &now);
        *last = Some(now);
    }
}

impl Published {
    fn sync(&mut self, ctx: &ServiceCtx, state: &State) {
        publish_changed(ctx, WORKSPACES, &mut self.workspaces, state.workspaces());
        publish_changed(
            ctx,
            ACTIVE_WORKSPACE,
            &mut self.active_workspace,
            state.active_workspace(),
        );
        publish_changed(ctx, CLIENTS, &mut self.clients, state.clients());
        publish_changed(ctx, MONITORS, &mut self.monitors, state.monitors());
        publish_changed(
            ctx,
            ACTIVE_WINDOW,
            &mut self.active_window,
            state.active_window(),
        );
    }
}

/// What the loops share: the bus, the commands and the dispatches in flight.
struct Shared {
    ctx: ServiceCtx,
    commands: Commands,
    dispatches: JoinSet<()>,
    /// The instance directory last reached, for dispatches.
    dir: Option<PathBuf>,
    request: Duration,
}

impl Shared {
    /// Starts a dispatch beside everything else. It answers by itself.
    fn start_dispatch(&mut self, command: Command) {
        let args = match command.args::<HyprlandDispatchArgs>() {
            Ok(args) => args,
            Err(err) => return self.ctx.fail(command, err),
        };
        let Some(dir) = self.dir.clone() else {
            // Nothing to send to. Still an answer about the action, not a bus error.
            self.ctx.reply(command, &OkReply { ok: false });
            return;
        };
        if self.dispatches.len() >= MAX_DISPATCHES {
            tracing::warn!("too many dispatches in flight; dropping one");
            self.ctx.reply(command, &OkReply { ok: false });
            return;
        }
        let ctx = self.ctx.clone();
        let limit = self.request;
        self.dispatches.spawn_local(async move {
            let ok = match socket::dispatch(&dir, &args.cmd, limit).await {
                Ok(ok) => ok,
                Err(err) => {
                    tracing::warn!("dispatch '{}': {err}", args.cmd);
                    false
                }
            };
            ctx.reply(command, &OkReply { ok });
        });
    }

    fn reaped(result: Result<(), tokio::task::JoinError>) {
        if let Err(err) = result {
            tracing::error!("a dispatch task failed: {err}");
        }
    }

    /// Runs `work` while answering commands and noticing stop. With `wake_on_command`, a command
    /// ends it early (after being handled) with `None`.
    async fn drive<T>(
        &mut self,
        work: impl Future<Output = T>,
        wake_on_command: bool,
    ) -> Result<Option<T>, Stopped> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                () = self.ctx.stopped() => return Err(Stopped),
                command = self.commands.recv() => match command {
                    None => return Err(Stopped),
                    Some(command) => {
                        self.start_dispatch(command);
                        if wake_on_command {
                            return Ok(None);
                        }
                    }
                },
                Some(done) = self.dispatches.join_next() => Self::reaped(done),
                out = &mut work => return Ok(Some(out)),
            }
        }
    }
}

async fn run(ctx: ServiceCtx, commands: Commands, env: Env, config: Config) -> ServiceResult {
    let mut shared = Shared {
        ctx,
        commands,
        dispatches: JoinSet::new(),
        dir: None,
        request: config.request,
    };
    // Being asked to stop is how it ends, and that is not a failure.
    let _ = serve(&mut shared, env, config).await;
    Ok(())
}

async fn serve(shared: &mut Shared, env: Env, config: Config) -> Result<(), Stopped> {
    let mut published = Published::default();
    let Some(signature) = env.signature else {
        tracing::info!("not running under Hyprland: no HYPRLAND_INSTANCE_SIGNATURE");
        published.sync(&shared.ctx, &State::new());
        // Nothing can change that, so just answer commands until stopped.
        return shared.drive(pending::<()>(), false).await.map(|_| ());
    };
    let mut locator = Locator::new(&signature, env.bases);
    let mut backoff = config.backoff.clone();
    // Whether the current outage has been logged. One line per outage, not per attempt.
    let mut reported = false;

    loop {
        let attempt = async {
            let dir = locator
                .locate()
                .await
                .ok_or_else(|| "no Hyprland instance answers".to_owned())?;
            let events = EventStream::connect(&dir, config.connect)
                .await
                .map_err(|err| format!("connecting to {}: {err}", dir.display()))?;
            Ok::<_, String>((dir, events))
        };
        match shared.drive(attempt, false).await? {
            Some(Ok((dir, events))) => {
                shared.dir = Some(dir.clone());
                tracing::info!("connected to Hyprland in {}", dir.display());
                let ended = session(shared, &config, events, &dir, &mut published).await?;
                published.sync(&shared.ctx, &State::new());
                tracing::warn!("lost Hyprland: {}", ended.reason);
                reported = true;
                if ended.lasted >= config.healthy {
                    backoff.reset();
                }
            }
            Some(Err(reason)) => {
                if !reported {
                    tracing::warn!("Hyprland is not reachable: {reason}; will keep trying");
                    published.sync(&shared.ctx, &State::new());
                    reported = true;
                }
            }
            // Only when asked to wake on a command, which this call isn't.
            None => {}
        }

        // Wait for the next attempt: the backoff, then, when it is spent, a signal.
        if shared.drive(backoff.wait(), false).await? == Some(false) {
            tracing::debug!("out of attempts: waiting for Hyprland to appear");
            let bases = locator.bases().to_vec();
            // A command is a person asking: try at once.
            shared
                .drive(socket::wait_for_instance(&bases, config.slow_retry), true)
                .await?;
            backoff.reset();
        }
    }
}

/// How a connection ended.
struct Ended {
    reason: String,
    /// How long it was up.
    lasted: Duration,
}

/// One connection to Hyprland, from the first request to the end of the event stream.
async fn session(
    shared: &mut Shared,
    config: &Config,
    mut events: EventStream,
    dir: &Path,
    published: &mut Published,
) -> Result<Ended, Stopped> {
    let started = Instant::now();
    let end = |reason: String| Ended {
        reason,
        lasted: started.elapsed(),
    };
    let mut state = State::new();
    let mut hydrated = false;
    // Events from before the first answer arrived.
    let mut backlog: Vec<Event> = Vec::new();
    let mut refresh = Refresh::default();
    let mut queries: JoinSet<io::Result<Snapshot>> = JoinSet::new();

    // The event socket is already connected, so this question can't miss anything.
    refresh.start();
    queries.spawn_local(ask(dir, config.request));

    loop {
        let due = refresh.due();
        tokio::select! {
            biased;
            () = shared.ctx.stopped() => return Err(Stopped),
            command = shared.commands.recv() => match command {
                None => return Err(Stopped),
                Some(command) => shared.start_dispatch(command),
            },
            Some(done) = shared.dispatches.join_next() => Shared::reaped(done),
            Some(done) = queries.join_next() => {
                let snapshot = match done {
                    Ok(Ok(snapshot)) => snapshot,
                    Ok(Err(err)) => return Ok(end(format!("asking for the state: {err}"))),
                    Err(err) => return Ok(end(format!("the state request failed: {err}"))),
                };
                ingest(&mut state, &snapshot);
                if !hydrated {
                    hydrated = true;
                    // The answer may or may not include these. They were seen while it was out,
                    // so `raced` already has one more refresh coming to settle it.
                    for event in backlog.drain(..) {
                        state.apply(&event);
                    }
                }
                refresh.finish(Instant::now(), config.quiet);
                published.sync(&shared.ctx, &state);
            }
            read = events.read_lines() => {
                let lines = match read {
                    Ok(Some(lines)) => lines,
                    Ok(None) => return Ok(end("the event socket closed".to_owned())),
                    Err(err) => return Ok(end(format!("reading events: {err}"))),
                };
                let now = Instant::now();
                let mut changed = false;
                for line in &lines {
                    let Ok(event) = parse::parse_line(line) else {
                        tracing::debug!("dropping a malformed event line");
                        continue;
                    };
                    if needs_refresh(line, &event) {
                        refresh.want(now, config.quiet);
                    }
                    refresh.event_seen();
                    if hydrated {
                        changed |= state.apply(&event);
                    } else if backlog.len() < MAX_BACKLOG {
                        backlog.push(event);
                    }
                }
                if changed {
                    published.sync(&shared.ctx, &state);
                }
            }
            () = async {
                match due {
                    Some(due) => sleep_until(due).await,
                    None => pending().await,
                }
            } => {
                refresh.start();
                queries.spawn_local(ask(dir, config.request));
            }
        }
    }
}

/// One question for the whole state, on owned data so it can run as a task.
fn ask(dir: &Path, limit: Duration) -> impl Future<Output = io::Result<Snapshot>> + use<> {
    let dir = dir.to_owned();
    async move { socket::snapshot(&dir, limit).await }
}

/// Puts an answer into the state.
fn ingest(state: &mut State, snapshot: &Snapshot) {
    state.ingest_monitors(&snapshot.monitors);
    state.ingest_workspaces(&snapshot.workspaces);
    state.ingest_clients(&snapshot.clients);
    let (class, title) = &snapshot.active_window;
    state.apply_active_window(class, title);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use calloop::channel::{Channel, channel};
    use serde_json::{Value, json};
    use tokio::sync::{mpsc, watch};
    use tokio::task::{JoinHandle, LocalSet};
    use tokio::time::{sleep, timeout};

    use super::socket::fake::{Fake, TempDir};
    use super::*;
    use crate::ctx::{MessageKind, Origin, ServiceMessage};

    fn test_config() -> Config {
        Config {
            connect: Duration::from_millis(300),
            request: Duration::from_millis(300),
            quiet: Duration::from_millis(15),
            healthy: Duration::from_secs(600),
            backoff: Backoff::new(Duration::from_millis(10), Duration::from_millis(40), 3),
            // Long, so that a wake-up in a test has to come from what it is testing.
            slow_retry: Duration::from_secs(600),
        }
    }

    fn now() -> Instant {
        Instant::now()
    }

    #[test]
    fn events_the_state_cannot_follow_ask_for_a_refresh() {
        let asks = |line: &str| needs_refresh(line, &parse::parse_line(line).unwrap());
        for line in [
            "createworkspacev2>>5,five",
            "createworkspace>>five",
            "destroyworkspace>>five",
            "monitoraddedv2>>1,HEADLESS-2,desc",
            "monitoradded>>HEADLESS-2",
            "monitorremoved>>HEADLESS-2",
            "windowtitlev2>>0xaa,new title",
            "windowtitle>>0xaa",
            "renameworkspace>>3,three",
            "moveworkspacev2>>3,three,DP-2",
        ] {
            assert!(asks(line), "{line}");
        }
        for line in [
            "workspace>>2",
            "activewindow>>kitty,shell",
            "openwindow>>0xaa,1,kitty,shell",
            "closewindow>>0xaa",
            "movewindow>>0xaa,2",
            "focusedmon>>DP-1,2",
            "submap>>resize",
            "configreloaded>>",
        ] {
            assert!(!asks(line), "{line}");
        }
    }

    #[test]
    fn a_burst_shares_one_refresh_and_the_timer_is_not_pushed_back() {
        let quiet = Duration::from_millis(100);
        let start = now();
        let mut refresh = Refresh::default();
        assert_eq!(refresh.due(), None);

        refresh.want(start, quiet);
        refresh.want(start + Duration::from_millis(90), quiet);
        refresh.want(start + Duration::from_millis(99), quiet);
        // Counted from the first event, so a stream of them can't starve the refresh.
        assert_eq!(refresh.due(), Some(start + quiet));

        refresh.start();
        assert_eq!(refresh.due(), None, "one at a time");
        refresh.finish(start + Duration::from_millis(120), quiet);
        assert_eq!(refresh.due(), None, "nothing happened meanwhile");
    }

    #[test]
    fn what_happens_while_a_refresh_is_out_earns_another() {
        let quiet = Duration::from_millis(100);
        let start = now();
        let mut refresh = Refresh::default();
        refresh.want(start, quiet);
        refresh.start();

        // An event the state already applied: the answer may predate it.
        refresh.event_seen();
        refresh.finish(start + Duration::from_millis(30), quiet);
        assert_eq!(refresh.due(), Some(start + Duration::from_millis(130)));

        // A refresh wanted while one is out waits for it, then a quiet period.
        refresh.start();
        refresh.want(start + Duration::from_millis(140), quiet);
        assert_eq!(refresh.due(), None);
        refresh.finish(start + Duration::from_millis(150), quiet);
        assert_eq!(refresh.due(), Some(start + Duration::from_millis(250)));
    }

    /// The service's end of the bus, in a test.
    struct Bus {
        messages: Channel<ServiceMessage>,
        stop: watch::Sender<bool>,
        commands: mpsc::UnboundedSender<Command>,
        seen: Vec<(String, Value)>,
    }

    impl Bus {
        fn drain(&mut self) {
            while let Ok(message) = self.messages.try_recv() {
                if let MessageKind::Publish(channel, value) = message.kind {
                    self.seen.push((channel, value));
                }
            }
        }

        /// The payloads published on `channel` so far.
        fn on(&mut self, channel: &str) -> Vec<Value> {
            self.drain();
            self.seen
                .iter()
                .filter(|(name, _)| name == channel)
                .map(|(_, value)| value.clone())
                .collect()
        }

        fn last(&mut self, channel: &str) -> Option<Value> {
            self.on(channel).pop()
        }

        /// Waits until `done` holds, for at most five seconds.
        async fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
            let waited = timeout(Duration::from_secs(5), async {
                while !done(self) {
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await;
            assert!(
                waited.is_ok(),
                "timed out waiting for {what}: {:?}",
                self.seen
            );
        }

        /// Lets the service run for a moment, for things that must *not* happen.
        async fn quiet(&mut self) {
            sleep(Duration::from_millis(120)).await;
            self.drain();
        }
    }

    fn start(env: Env, config: Config) -> (Bus, JoinHandle<ServiceResult>) {
        let (sender, messages) = channel();
        let (stop, watched) = watch::channel(false);
        let (commands_in, commands_out) = mpsc::unbounded_channel();
        let origin = Origin::new(0, 1, sender);
        let ctx = ServiceCtx::new(Arc::clone(&origin), watched.clone());
        let commands = Commands::new(commands_out, watched);
        let service = tokio::task::spawn_local(run(ctx, commands, env, config));
        let bus = Bus {
            messages,
            stop,
            commands: commands_in,
            seen: Vec::new(),
        };
        (bus, service)
    }

    fn env(base: &TempDir) -> Env {
        Env {
            signature: Some("sig".to_owned()),
            bases: vec![base.path().join("hypr")],
        }
    }

    fn local_test(test: impl AsyncFnOnce()) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        LocalSet::new().block_on(&runtime, test());
    }

    fn name_of(channel: &Value, field: &str) -> Value {
        channel[field].clone()
    }

    #[test]
    fn publishes_the_state_before_any_event_and_reads_a_split_line() {
        local_test(async || {
            let base = TempDir::new("service");
            let hypr = base.path().join("hypr");
            let fake = Fake::start(&hypr, "sig");
            let (mut bus, service) = start(env(&base), test_config());

            bus.until("the first snapshots", |bus| {
                bus.last("hyprland.active_window").is_some()
                    && bus.last("hyprland.clients").is_some()
            })
            .await;
            assert_eq!(
                bus.last("hyprland.workspaces").unwrap(),
                json!({"workspaces": [{"id": 1, "name": "1", "monitor": "DP-1", "windows": 1, "active": true}]})
            );
            assert_eq!(
                bus.last("hyprland.active_workspace").unwrap(),
                json!({"id": 1, "name": "1", "monitor": "DP-1"})
            );
            assert_eq!(
                bus.last("hyprland.monitors").unwrap()["monitors"][0]["name"],
                "DP-1"
            );
            assert_eq!(
                bus.last("hyprland.clients").unwrap()["clients"][0]["class"],
                "kitty"
            );
            assert_eq!(
                bus.last("hyprland.active_window").unwrap(),
                json!({"class": "kitty", "title": "shell"})
            );
            // The very first publication of each channel is the real thing, not an empty one.
            for channel in [
                "hyprland.workspaces",
                "hyprland.clients",
                "hyprland.monitors",
            ] {
                assert_eq!(bus.on(channel).len(), 1, "{channel}");
            }

            // One event cut in two, with a comma in the title, which belongs to the title.
            fake.send(b"activewindow>>firefox,Mozi").await;
            sleep(Duration::from_millis(30)).await;
            assert_eq!(
                bus.on("hyprland.active_window").len(),
                1,
                "half a line is not an event"
            );
            fake.send(b"lla, Firefox\nactivewindow>>firefox,Mozilla, Firefox\n")
                .await;
            bus.until("the title", |bus| {
                bus.on("hyprland.active_window").len() == 2
            })
            .await;
            assert_eq!(
                bus.last("hyprland.active_window").unwrap(),
                json!({"class": "firefox", "title": "Mozilla, Firefox"})
            );
            // The same value again, one line later, was not published twice.
            bus.quiet().await;
            assert_eq!(bus.on("hyprland.active_window").len(), 2);
            assert_eq!(bus.on("hyprland.workspaces").len(), 1);

            drop(bus.stop);
            assert!(service.await.unwrap().is_ok());
            drop(fake);
        });
    }

    #[test]
    fn a_burst_of_events_that_need_the_state_makes_one_refresh() {
        local_test(async || {
            let base = TempDir::new("burst");
            let fake = Fake::start(&base.path().join("hypr"), "sig");
            let (mut bus, service) = start(env(&base), test_config());
            bus.until("the first snapshots", |bus| {
                bus.last("hyprland.clients").is_some()
            })
            .await;
            bus.quiet().await;
            let before = fake.count("j/clients");
            assert_eq!(before, 1);

            fake.reply(
                "j/clients",
                r#"[{"address":"0xaa","class":"kitty","title":"renamed","workspace":{"id":1,"name":"1"},"monitor":0}]"#,
            );
            let mut burst = Vec::new();
            for _ in 0..30 {
                burst.extend_from_slice(b"windowtitlev2>>0xaa,renamed\n");
            }
            fake.send(&burst).await;
            bus.until("the new title", |bus| {
                bus.last("hyprland.clients")
                    .is_some_and(|clients| clients["clients"][0]["title"] == "renamed")
            })
            .await;
            bus.quiet().await;
            assert_eq!(
                fake.count("j/clients"),
                before + 1,
                "thirty events, one question"
            );
            assert_eq!(bus.on("hyprland.clients").len(), 2);

            drop(bus.stop);
            assert!(service.await.unwrap().is_ok());
        });
    }

    #[test]
    fn a_lost_connection_empties_the_channels_and_a_new_one_hydrates_again() {
        local_test(async || {
            let base = TempDir::new("reconnect");
            let fake = Fake::start(&base.path().join("hypr"), "sig");
            let (mut bus, service) = start(env(&base), test_config());
            bus.until("the first snapshots", |bus| {
                bus.last("hyprland.monitors").is_some()
            })
            .await;
            bus.until("the event socket", |_| fake.event_clients() == 1)
                .await;

            // Hyprland ends the stream and has something else to say when we come back.
            fake.reply(
                "j/workspaces",
                r#"[{"id":7,"name":"7","monitor":"DP-1","windows":0}]"#,
            );
            fake.reply(
                "j/monitors",
                r#"[{"id":0,"name":"DP-1","activeWorkspace":{"id":7,"name":"7"},"focused":true}]"#,
            );
            fake.close_events();

            bus.until("the empty snapshots", |bus| {
                bus.on("hyprland.workspaces")
                    .iter()
                    .any(|v| v["workspaces"] == json!([]))
            })
            .await;
            assert_eq!(
                bus.last("hyprland.active_window").unwrap(),
                json!({"class": "", "title": ""})
            );
            assert_eq!(
                bus.on("hyprland.clients")
                    .iter()
                    .filter(|v| v["clients"] == json!([]))
                    .count(),
                1
            );

            bus.until("the new state", |bus| {
                bus.last("hyprland.active_workspace")
                    .is_some_and(|ws| ws["name"] == "7")
            })
            .await;
            assert_eq!(
                name_of(
                    &bus.last("hyprland.workspaces").unwrap()["workspaces"][0],
                    "id"
                ),
                7
            );
            // And it listens again.
            bus.until("the event socket", |_| fake.event_clients() == 1)
                .await;
            fake.send(b"activewindow>>kitty,after\n").await;
            bus.until("an event after the reconnect", |bus| {
                bus.last("hyprland.active_window")
                    .is_some_and(|w| w["title"] == "after")
            })
            .await;

            drop(bus.stop);
            assert!(service.await.unwrap().is_ok());
        });
    }

    #[test]
    fn waits_for_hyprland_without_timers_and_connects_when_it_appears() {
        local_test(async || {
            let base = TempDir::new("appears");
            let hypr = base.path().join("hypr");
            std::fs::create_dir_all(&hypr).unwrap();
            let (mut bus, service) = start(env(&base), test_config());

            // Nothing there: empty snapshots, once.
            bus.until("the empty snapshots", |bus| {
                bus.last("hyprland.monitors").is_some()
            })
            .await;
            // Three attempts of about 10 to 40 ms are spent; it now waits on the directory.
            sleep(Duration::from_millis(400)).await;
            assert_eq!(bus.on("hyprland.monitors").len(), 1);

            // Hyprland starts; the new directory in `hypr` is the only thing that wakes us.
            let fake = Fake::start(&hypr, "sig");
            bus.until("the real state", |bus| {
                bus.last("hyprland.workspaces")
                    .is_some_and(|ws| ws["workspaces"] != json!([]))
            })
            .await;

            drop(bus.stop);
            assert!(service.await.unwrap().is_ok());
            drop(fake);
        });
    }

    #[test]
    fn follows_a_hyprland_that_came_back_with_another_signature() {
        local_test(async || {
            let base = TempDir::new("successor");
            let hypr = base.path().join("hypr");
            let old = Fake::start(&hypr, "sig");
            let (mut bus, service) = start(env(&base), test_config());
            bus.until("the first snapshots", |bus| {
                bus.last("hyprland.monitors").is_some()
            })
            .await;

            drop(old);
            bus.until("the empty snapshots", |bus| {
                bus.last("hyprland.workspaces")
                    .is_some_and(|ws| ws["workspaces"] == json!([]))
            })
            .await;
            let new = Fake::start(&hypr, "sig2");
            new.reply(
                "j/workspaces",
                r#"[{"id":9,"name":"9","monitor":"DP-1","windows":0}]"#,
            );
            bus.until("the new instance", |bus| {
                bus.last("hyprland.workspaces")
                    .is_some_and(|ws| ws["workspaces"][0]["id"] == 9)
            })
            .await;

            drop(bus.stop);
            assert!(service.await.unwrap().is_ok());
        });
    }

    #[test]
    fn a_wedged_compositor_blocks_neither_events_nor_stopping() {
        local_test(async || {
            let base = TempDir::new("wedged");
            let fake = Fake::start(&base.path().join("hypr"), "sig");
            let (mut bus, service) = start(env(&base), test_config());
            bus.until("the first snapshots", |bus| {
                bus.last("hyprland.clients").is_some()
            })
            .await;
            bus.until("the event socket", |_| fake.event_clients() == 1)
                .await;

            // Requests now hang. An event that wants one starts it...
            fake.set_hang(true);
            fake.send(b"windowtitlev2>>0xaa,x\n").await;
            sleep(Duration::from_millis(60)).await;
            assert!(
                fake.count("j/clients") >= 2,
                "the refresh was sent and is waiting"
            );

            // ...and events that don't need one are still served at once.
            fake.send(b"activewindow>>kitty,still alive\n").await;
            bus.until("an event during the wedge", |bus| {
                bus.last("hyprland.active_window")
                    .is_some_and(|w| w["title"] == "still alive")
            })
            .await;

            // Stopping doesn't wait for the answer either.
            let stopped = std::time::Instant::now();
            drop(bus.stop);
            let result = timeout(Duration::from_millis(200), service).await;
            assert!(
                result.is_ok(),
                "the service did not stop with a request outstanding"
            );
            assert!(stopped.elapsed() < Duration::from_millis(200));
            drop(bus.commands);
        });
    }

    #[test]
    fn without_a_signature_it_publishes_empty_snapshots_and_stays_up() {
        local_test(async || {
            let env = Env {
                signature: None,
                bases: Vec::new(),
            };
            let (mut bus, service) = start(env, test_config());
            bus.until("the empty snapshots", |bus| {
                bus.last("hyprland.active_window").is_some()
            })
            .await;
            for channel in [
                "hyprland.workspaces",
                "hyprland.active_workspace",
                "hyprland.clients",
                "hyprland.monitors",
                "hyprland.active_window",
            ] {
                assert_eq!(bus.on(channel).len(), 1, "{channel}");
            }
            bus.quiet().await;
            assert!(!service.is_finished());
            drop(bus.stop);
            assert!(service.await.unwrap().is_ok());
        });
    }
}
