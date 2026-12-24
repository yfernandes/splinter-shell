//! The plugin supervisor: starts, restarts and stops the packages of the config
//! (`docs/plugins.md` → Lifecycle).
//!
//! [`Plugins`] lives on the main thread next to the broker. It owns the pure SPP session
//! ([`PluginHost`]) and every decision: what runs, when to restart, what a call gets. The
//! processes, their pipes and the timers are on the services thread, in [`process`]. The two
//! halves talk over channels that hold a bounded amount.
//!
//! # Wiring
//!
//! ```text
//! let (mut plugins, wakeups) = Plugins::new()?;     // insert `wakeups` in the loop, do nothing in it
//! plugins.apply(&loaded, &mut services, &mut broker); // at startup and after each reload
//! loop {
//!     // dispatch, then:
//!     plugins.receive();                            // what the processes sent
//!     plugins.sync(&mut broker);                    // first in `pump_bus`'s `settle`
//!     plugins.forward(&transition);                 // each one the broker drains
//! }
//! plugins.shutdown(&mut broker);                    // before `Services::shutdown`
//! ```
//!
//! `tests/plugins.rs` drives it that way without a compositor. Without plugins nothing is
//! registered on the services thread and no timer exists.
//!
//! # Reload
//!
//! [`Plugins::apply`] stores what should run, and [`Plugins::reconcile`] moves towards it each time
//! a process ends. Nothing starts while anything that has to go is still there, because a package
//! id can move to another alias. A reload that arrives in the middle just changes the target.

mod process;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::time::{Duration, Instant, SystemTime};

use calloop::ping::{Ping, PingSource, make_ping};
use serde_json::{Map, Value};
use splinter_ipc::broker::Broker;
use splinter_ipc::interest::Transition;
use splinter_ipc::plugin::host::{CallId, StopReason};
use splinter_ipc::plugin::{
    Action, Capability, CloseReason, Code, ConnId, HostInfo, InstanceToken, Limits, Message,
    PluginDirs, PluginHost, PluginPackage, PluginPolicy, Provide, SppError, Time, Visibility,
};
use splinter_services::runtime::{Backoff, Service, Services};
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::config::load::Loaded;
use crate::config::packages::{self, PluginLaunch, PluginPlan};
pub use process::Grace;
use process::{Event, Events, Launch, Request};

/// The one capability the host implements. Policy allows exactly what the host has.
const SYSTEM_LOG: (&str, u32) = ("system.log", 1);

/// Most events handled per turn, so that a plugin that never stops talking can't hold up drawing.
const EVENTS_PER_TURN: usize = 128;

/// A service that was ready for this long starts its backoff over.
const HEALTHY: Duration = Duration::from_secs(30);

/// What [`Plugins::shutdown`] waits beyond the grace periods, for reaping and leftovers.
const SHUTDOWN_MARGIN: Duration = Duration::from_secs(3);

/// The longest `system.log` message that is logged whole, in characters.
const MAX_LOG_TEXT: usize = 8 * 1024;

/// Provisional numbers, configurable for tests.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub limits: Limits,
    pub grace: Grace,
}

/// 1 s doubling to 30 s, for as long as it takes.
fn backoff() -> Backoff {
    Backoff::new(Duration::from_secs(1), Duration::from_secs(30), u32::MAX)
}

/// One plugin of the config.
struct Slot {
    launch: PluginLaunch,
    backoff: Backoff,
    state: State,
    /// Set once it has to go. It is removed when its process is gone.
    leaving: Option<StopReason>,
}

enum State {
    /// Not running, and not going to by itself.
    Down,
    /// Restarts at this time.
    Waiting(Time),
    Live(Instance),
}

struct Instance {
    token: InstanceToken,
    conn: ConnId,
    /// To stdin. `None` once it is closed.
    batches: Option<UnboundedSender<Vec<Message>>>,
    /// The last batch was written, so the next may go.
    idle: bool,
    ready: Option<Time>,
    /// The host ended the session.
    closed: Option<CloseReason>,
}

/// Main-thread side of the plugins. See the [module docs](self).
pub struct Plugins {
    host: PluginHost,
    options: Options,
    /// By alias.
    slots: BTreeMap<String, Slot>,
    /// What should run, by alias.
    target: PluginPlan,
    /// Every alias in the config, disabled ones included.
    configured: BTreeSet<String>,
    requests: UnboundedSender<Request>,
    events: UnboundedReceiver<Event>,
    /// The other ends, until the first plugin needs the service.
    service: Option<(UnboundedReceiver<Request>, Events)>,
    ping: Ping,
    started: Instant,
    /// Unix time at `started`. Session time counts from the epoch, so that `since` in
    /// `bus.service.<alias>` means something to a client, but advances with the monotonic clock.
    epoch: Duration,
    alarm: Option<Time>,
    next_token: u64,
    sleeping: bool,
}

impl Plugins {
    /// An empty supervisor, and the source that wakes the main loop for it.
    pub fn new() -> io::Result<(Self, PingSource)> {
        Self::with_options(Options::default())
    }

    /// Like [`new`](Self::new) with other limits and delays.
    pub fn with_options(options: Options) -> io::Result<(Self, PingSource)> {
        let (ping, source) = make_ping()?;
        let (requests, requests_rx) = unbounded_channel();
        let (events_tx, events) = unbounded_channel();
        let info = HostInfo {
            name: "splinter".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            locale: ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .filter_map(|name| std::env::var(name).ok())
                .find(|value| !value.is_empty())
                .and_then(|value| locale(&value)),
            supports: supported(),
        };
        let plugins = Self {
            host: PluginHost::new(info, options.limits.clone()),
            options,
            slots: BTreeMap::new(),
            target: PluginPlan::new(),
            configured: BTreeSet::new(),
            requests,
            events,
            service: Some((
                requests_rx,
                Events {
                    queue: events_tx,
                    ping: ping.clone(),
                },
            )),
            ping,
            started: Instant::now(),
            epoch: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default(),
            alarm: None,
            next_token: 0,
            sleeping: false,
        };
        Ok((plugins, source))
    }

    fn now(&self) -> Time {
        self.epoch + self.started.elapsed()
    }

    /// Makes the plugins of `loaded` the ones that run: at startup and after a reload.
    ///
    /// Plugins that didn't change keep running, and ones with only new settings get them in
    /// `plugin.<id>.config`. Call [`sync`](Self::sync) afterwards.
    pub fn apply(&mut self, loaded: &Loaded, services: &mut Services, broker: &mut Broker) {
        if !loaded.plugins.is_empty()
            && let Some((requests, events)) = self.service.take()
        {
            let mut ends = Some((requests, events));
            let service = Service::new("plugins", move |ctx, _commands| {
                let ends = ends.take();
                async move {
                    let (requests, events) = ends.ok_or("the plugin supervisor runs once")?;
                    process::run(ctx, requests, events).await
                }
            });
            if let Err(err) = services.register(broker, service) {
                tracing::error!("plugins can't run: {err}");
            }
        }
        self.set_target(
            loaded.plugins.clone(),
            loaded.config.plugins.keys().cloned().collect(),
            self.now(),
        );
    }

    /// Handles what the processes sent, up to a limit per turn.
    pub fn receive(&mut self) {
        self.receive_at(self.now());
    }

    fn receive_at(&mut self, now: Time) {
        for _ in 0..EVENTS_PER_TURN {
            match self.events.try_recv() {
                Ok(event) => self.on_event(event, now),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return self.abandon(now),
            }
        }
        // Go on in the next turn.
        self.ping.ping();
    }

    /// Moves everything between the plugins and `broker`, then sets the timer for what is next.
    ///
    /// Call it after anything that may have used the broker. Without plugins it does nothing.
    pub fn sync(&mut self, broker: &mut Broker) {
        self.sync_at(broker, self.now());
    }

    fn sync_at(&mut self, broker: &mut Broker, now: Time) {
        if !self.slots.is_empty() {
            self.follow_sleep(broker);
        }
        loop {
            self.host.sync(broker, now);
            let mut acted = false;
            while let Some(action) = self.host.drain_action() {
                self.act(action);
                acted = true;
            }
            if !acted {
                break;
            }
        }
        self.flush();
        self.set_alarm();
    }

    /// Passes on a drained broker transition, like `Services::forward`. The host keeps count of
    /// who is watched. Telling a service about it needs an extension that doesn't exist yet.
    pub fn forward(&mut self, transition: &Transition) {
        if let Some(demand) = self.host.demand(transition)
            && let Some(edge) = demand.plugin_edge
        {
            tracing::debug!(plugin = %demand.plugin, "{edge:?} watcher");
        }
    }

    /// Stops every plugin and waits for that, at most the two grace periods and a little more.
    ///
    /// Blocks, so call it once the loop is over and before `Services::shutdown`. Services still
    /// get `stop` and answers to their cleanup calls.
    pub fn shutdown(&mut self, broker: &mut Broker) {
        self.target.clear();
        let now = self.now();
        for alias in self.slots.keys().cloned().collect::<Vec<_>>() {
            // One that is already leaving keeps its earlier deadline.
            if self.slots[&alias].leaving.is_none() {
                self.leave(&alias, StopReason::Shutdown, now);
            }
        }
        self.sync_at(broker, now);
        if self.slots.is_empty() {
            return;
        }
        let grace = self.options.grace;
        let deadline = Instant::now() + grace.term + grace.kill + SHUTDOWN_MARGIN;
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
        {
            Ok(runtime) => runtime,
            Err(err) => return tracing::error!("can't wait for the plugins to stop: {err}"),
        };
        while !self.slots.is_empty() {
            let next = runtime.block_on(async {
                tokio::time::timeout_at(deadline.into(), self.events.recv()).await
            });
            let now = self.now();
            match next {
                Ok(Some(event)) => self.on_event(event, now),
                Ok(None) => self.abandon(now),
                Err(_) => {
                    let names: Vec<&str> = self.slots.keys().map(String::as_str).collect();
                    tracing::error!("plugins that did not stop: {}", names.join(", "));
                    return;
                }
            }
            self.sync_at(broker, now);
        }
    }

    // ---- what should run --------------------------------------------------------------------

    fn set_target(&mut self, target: PluginPlan, configured: BTreeSet<String>, now: Time) {
        self.target = target;
        self.configured = configured;
        self.reconcile(now);
    }

    /// One step from what runs to what should run.
    fn reconcile(&mut self, now: Time) {
        let mut leaving = Vec::new();
        for (alias, slot) in &mut self.slots {
            if slot.leaving.is_some() {
                continue;
            }
            match self.target.get(alias) {
                Some(launch) if slot.launch.same_but_settings(launch) => {
                    if slot.launch.settings != launch.settings {
                        slot.launch.settings = launch.settings.clone();
                        self.host.set_config(&launch.id, Some(config(launch)));
                    }
                }
                Some(_) => leaving.push((alias.clone(), StopReason::Reload)),
                None if self.configured.contains(alias) => {
                    leaving.push((alias.clone(), StopReason::Disable));
                }
                None => leaving.push((alias.clone(), StopReason::Uninstall)),
            }
        }
        for (alias, reason) in leaving {
            self.leave(&alias, reason, now);
        }
        // An id can move between aliases, so everything that goes is gone first.
        if self.slots.values().any(|slot| slot.leaving.is_some()) {
            return;
        }
        let new: Vec<(String, PluginLaunch)> = self
            .target
            .iter()
            .filter(|(alias, _)| !self.slots.contains_key(*alias))
            .map(|(alias, launch)| (alias.clone(), launch.clone()))
            .collect();
        for (alias, launch) in new {
            self.add(alias, launch, now);
        }
    }

    fn add(&mut self, alias: String, launch: PluginLaunch, now: Time) {
        match self.host.add_plugin(package(&alias, &launch)) {
            Ok(registered) if !registered.unprojected.is_empty() => tracing::warn!(
                plugin = %launch.id,
                "{} public keys aren't valid channel names, so only other plugins can use them",
                registered.unprojected.len()
            ),
            Ok(_) => {}
            Err(err) => {
                // Dropped from the target, or it would be tried again after every exit.
                self.target.remove(&alias);
                return tracing::error!(plugin = %launch.id, "not started: {err}");
            }
        }
        self.host.set_config(&launch.id, Some(config(&launch)));
        self.slots.insert(
            alias.clone(),
            Slot {
                launch,
                backoff: backoff(),
                state: State::Down,
                leaving: None,
            },
        );
        self.start(&alias, now);
    }

    fn start(&mut self, alias: &str, now: Time) {
        let Some(slot) = self.slots.get_mut(alias) else {
            return;
        };
        let launch = &slot.launch;
        self.next_token += 1;
        let token = InstanceToken(self.next_token);
        let conn = match self.host.open(&launch.id, token, now) {
            Ok(conn) => conn,
            Err(err) => {
                slot.state = State::Down;
                return tracing::error!(plugin = %launch.id, "not started: {err:?}");
            }
        };
        let (batches, batches_rx) = unbounded_channel();
        let request = Launch {
            token,
            id: launch.id.clone(),
            entry: launch.entry.clone(),
            package_dir: launch.package_dir.clone(),
            dirs: [launch.data_dir.clone(), launch.cache_dir.clone()],
            max_line: self.options.limits.max_line,
            grace: self.options.grace,
        };
        // If this fails the service is gone, and `receive` notices that.
        let _ = self.requests.send(Request::Launch(request, batches_rx));
        slot.state = State::Live(Instance {
            token,
            conn,
            batches: Some(batches),
            idle: true,
            ready: None,
            closed: None,
        });
    }

    /// Asks a plugin to stop for good, or removes it at once if it isn't running.
    fn leave(&mut self, alias: &str, reason: StopReason, now: Time) {
        let Some(slot) = self.slots.get_mut(alias) else {
            return;
        };
        slot.leaving = Some(reason);
        if let State::Live(instance) = &slot.state {
            self.host.request_stop(instance.conn, reason, now);
            let _ = self.requests.send(Request::End {
                token: instance.token,
                grace: self.options.grace.term,
            });
        } else {
            self.remove(alias);
        }
    }

    fn remove(&mut self, alias: &str) {
        if let Some(slot) = self.slots.remove(alias)
            && let Err(err) = self.host.remove_plugin(&slot.launch.id)
        {
            tracing::error!(plugin = %slot.launch.id, "removing it: {err:?}");
        }
    }

    // ---- what happens -----------------------------------------------------------------------

    fn find(&mut self, token: InstanceToken) -> Option<(&str, &mut Slot)> {
        self.slots
            .iter_mut()
            .find(|(_, slot)| matches!(&slot.state, State::Live(live) if live.token == token))
            .map(|(alias, slot)| (alias.as_str(), slot))
    }

    fn on_event(&mut self, event: Event, now: Time) {
        match event {
            Event::Line {
                token,
                line,
                permit,
            } => {
                let Some((_, slot)) = self.find(token) else {
                    return;
                };
                let leaving = slot.leaving;
                let State::Live(instance) = &slot.state else {
                    return;
                };
                let (conn, was_ready) = (instance.conn, instance.ready.is_some());
                self.host.receive_decoded(conn, line, now);
                drop(permit);
                if let Some(reason) = leaving {
                    // `stop` can't come before `welcome`, so a service that was asked to leave
                    // during its handshake gets it now. Otherwise this does nothing.
                    self.host.request_stop(conn, reason, now);
                }
                if !was_ready
                    && self.host.is_running(conn)
                    && let Some((_, slot)) = self.find(token)
                {
                    tracing::info!(plugin = %slot.launch.id, "running");
                    if let State::Live(instance) = &mut slot.state {
                        instance.ready = Some(now);
                    }
                }
            }
            Event::Idle(token) => {
                if let Some((_, slot)) = self.find(token)
                    && let State::Live(instance) = &mut slot.state
                {
                    instance.idle = true;
                }
            }
            Event::Exited { token, how } => self.on_exit(token, &how, now),
            Event::Alarm => {
                self.alarm = None;
                self.host.tick(now);
                let due: Vec<String> = self
                    .slots
                    .iter()
                    .filter(|(_, slot)| matches!(slot.state, State::Waiting(at) if at <= now))
                    .map(|(alias, _)| alias.clone())
                    .collect();
                for alias in due {
                    self.start(&alias, now);
                }
            }
        }
    }

    fn on_exit(&mut self, token: InstanceToken, how: &str, now: Time) {
        let Some((alias, slot)) = self.find(token) else {
            return;
        };
        let alias = alias.to_owned();
        let State::Live(instance) = std::mem::replace(&mut slot.state, State::Down) else {
            return;
        };
        let id = slot.launch.id.clone();
        if slot.leaving.is_some() {
            tracing::info!(plugin = %id, "stopped: {how}");
        } else if instance.closed.is_some_and(|reason| !reason.restartable()) {
            tracing::error!(
                plugin = %id,
                "its handshake was rejected, so it stays down until its package or config changes"
            );
        } else if !slot.launch.restart_on_exit {
            tracing::error!(plugin = %id, "ended: {how}. It stays down (restart_on_exit = false)");
        } else {
            if instance
                .ready
                .is_some_and(|at| now.saturating_sub(at) >= HEALTHY)
            {
                slot.backoff.reset();
            }
            let delay = slot.backoff.next_delay().unwrap_or(HEALTHY);
            slot.state = State::Waiting(now + delay);
            tracing::warn!(plugin = %id, "ended: {how}. Restarting in {} s", delay.as_secs());
        }
        let leaving = slot.leaving.is_some();
        self.host.disconnect(instance.conn, now);
        if leaving {
            self.remove(&alias);
            self.reconcile(now);
        }
    }

    /// The services thread or its plugin service is gone, and every process with it.
    fn abandon(&mut self, now: Time) {
        let mut lost = Vec::new();
        for (alias, slot) in &mut self.slots {
            match std::mem::replace(&mut slot.state, State::Down) {
                State::Down => continue,
                State::Waiting(_) => {}
                State::Live(instance) => self.host.disconnect(instance.conn, now),
            }
            lost.push((alias.clone(), slot.leaving.is_some()));
        }
        if !lost.is_empty() {
            tracing::error!("the plugin service is gone, so every plugin is down");
        }
        for (alias, leaving) in lost {
            if leaving {
                self.remove(&alias);
            }
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Close { conn, reason } => {
                let grace = self.options.grace.term;
                for slot in self.slots.values_mut() {
                    let State::Live(instance) = &mut slot.state else {
                        continue;
                    };
                    if instance.conn != conn {
                        continue;
                    }
                    tracing::error!(plugin = %slot.launch.id, "{}", describe(reason));
                    instance.closed = Some(reason);
                    let _ = self.requests.send(Request::End {
                        token: instance.token,
                        // A rejected service gets time to read why. The others didn't listen.
                        grace: if reason.restartable() {
                            Duration::ZERO
                        } else {
                            grace
                        },
                    });
                }
            }
            Action::HostCall {
                call,
                conn,
                key,
                payload,
            } => self.host_call(call, conn, &key, payload.as_ref()),
        }
    }

    fn host_call(&mut self, call: CallId, conn: ConnId, key: &str, payload: Option<&Value>) {
        // The host only lets calls to granted capabilities through.
        let result = match key {
            "system.log.write" => {
                let id = self.host.plugin_of(conn).unwrap_or_default();
                write_log(id, payload)
            }
            _ => Err(SppError::new(Code::NotFound, "no such command")),
        };
        self.host.complete_host_call(call, result.map(|()| None));
    }

    /// Hands every idle process what the host has for it.
    fn flush(&mut self) {
        for slot in self.slots.values_mut() {
            let State::Live(instance) = &mut slot.state else {
                continue;
            };
            if !instance.idle {
                continue;
            }
            let Some(batches) = &instance.batches else {
                continue;
            };
            let batch: Vec<Message> =
                std::iter::from_fn(|| self.host.next_outbound(instance.conn)).collect();
            if !batch.is_empty() {
                instance.idle = false;
                let _ = batches.send(batch);
            }
            if instance.closed.is_some() {
                // Nothing more will come, so stdin ends after the `reject`.
                instance.batches = None;
            }
        }
    }

    /// Passes on `session.sleep`. The session service publishes it whether or not anyone
    /// subscribes, so reading the last value costs nothing and starts nothing.
    fn follow_sleep(&mut self, broker: &Broker) {
        let sleeping = broker
            .last_value("session.sleep")
            .and_then(|state| state.get("sleeping"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if sleeping != self.sleeping {
            self.sleeping = sleeping;
            if sleeping {
                self.host.suspend_all();
            } else {
                self.host.resume_all();
            }
        }
    }

    fn next_deadline(&self) -> Option<Time> {
        let restarts = self.slots.values().filter_map(|slot| match slot.state {
            State::Waiting(at) => Some(at),
            _ => None,
        });
        restarts.chain(self.host.next_deadline()).min()
    }

    fn set_alarm(&mut self) {
        let next = self.next_deadline();
        if next != self.alarm {
            self.alarm = next;
            let at = next.map(|at| self.started + at.saturating_sub(self.epoch));
            let _ = self.requests.send(Request::Alarm(at));
        }
    }
}

fn describe(reason: CloseReason) -> &'static str {
    match reason {
        CloseReason::Rejected => "rejected its hello, it doesn't match the package or the host",
        CloseReason::Protocol => "rejected it, its first line wasn't a hello",
        CloseReason::StartTimeout => "it wasn't ready in time, stopping it",
        CloseReason::Overloaded => "it doesn't read its messages, stopping it",
    }
}

fn supported() -> BTreeSet<Capability> {
    BTreeSet::from([Capability::new(SYSTEM_LOG.0, SYSTEM_LOG.1)])
}

fn config(launch: &PluginLaunch) -> Value {
    Value::Object(launch.settings.expose().clone())
}

/// `pt_BR.UTF-8` to `pt-BR`. The C locale is no locale.
fn locale(value: &str) -> Option<String> {
    let name = value.split(['.', '@']).next()?;
    (!matches!(name, "" | "C" | "POSIX")).then(|| name.replace('_', "-"))
}

/// The SPP session's description of a resolved package.
fn package(alias: &str, launch: &PluginLaunch) -> PluginPackage {
    let capabilities = |all: &[packages::Capability]| {
        all.iter()
            .map(|c| Capability::new(c.name.clone(), c.major))
            .collect()
    };
    let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
    PluginPackage {
        alias: alias.to_owned(),
        id: launch.id.clone(),
        // The only one `packages` accepts.
        spec: 1,
        requires: capabilities(&launch.requires),
        optional: capabilities(&launch.optional),
        provides: launch
            .provides
            .iter()
            .map(|provided| Provide {
                capability: provided.capability.to_string(),
                visibility: match provided.visibility {
                    packages::Visibility::Public => Visibility::Public,
                    packages::Visibility::Private => Visibility::Private,
                },
                sensitive: provided.sensitive,
                state: provided.state.clone(),
                commands: provided.commands.clone(),
                events: provided.events.clone(),
            })
            .collect(),
        policy: PluginPolicy { allow: supported() },
        dirs: PluginDirs {
            package: text(&launch.package_dir),
            data: text(&launch.data_dir),
            cache: text(&launch.cache_dir),
        },
    }
}

/// `system.log.write({level, msg, fields?})`.
fn write_log(id: &str, payload: Option<&Value>) -> Result<(), SppError> {
    let invalid = |message| Err(SppError::new(Code::Invalid, message));
    let Some(Value::Object(args)) = payload else {
        return invalid("expected {level, msg, fields?}");
    };
    let Some(msg) = args.get("msg").and_then(Value::as_str) else {
        return invalid("msg must be a string");
    };
    let fields = match args.get("fields") {
        None => String::new(),
        Some(Value::Object(fields)) => fields_text(fields),
        Some(_) => return invalid("fields must be an object"),
    };
    let text: String = process::printable(&format!("{msg}{fields}"))
        .chars()
        .take(MAX_LOG_TEXT)
        .collect();
    match args.get("level").and_then(Value::as_str) {
        Some("debug") => tracing::debug!(plugin = %id, "{text}"),
        Some("info") => tracing::info!(plugin = %id, "{text}"),
        Some("warn") => tracing::warn!(plugin = %id, "{text}"),
        Some("error") => tracing::error!(plugin = %id, "{text}"),
        _ => return invalid("level must be debug, info, warn or error"),
    }
    Ok(())
}

fn fields_text(fields: &Map<String, Value>) -> String {
    fields
        .iter()
        .map(|(key, value)| format!(" {key}={value}"))
        .collect()
}
