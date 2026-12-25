//! `state.get` and `subscribe`: the bus as a script sees it. `command` is in [`super::command`].
//! Spec: `docs/sdk.md` → Lua, `docs/architecture.md` → Process and threads.
//!
//! # Two halves
//!
//! The broker is on the main thread and the VMs are on the Lua thread. A script's side is a
//! [`Context`] per VM, which sends [`FromLua`] messages; they wake the main loop. The main thread's
//! side is a [`Bus`], which turns them into broker calls and puts events in the thread's
//! [`Mailbox`]. The main thread never waits for the other one; the script waits for the
//! answer to `state.get` or `command`.
//!
//! # Subscriptions
//!
//! Each `subscribe` is a broker client of its own. That way the broker replays the cached values
//! to the new callback only, and counts interest like for any other client. What a file subscribes
//! to while it runs is only written down. It takes effect when its config is adopted, all at once
//! and before the old generation's clients go, so a channel that both watch stays watched.
//!
//! # Slow callbacks
//!
//! The mailbox keeps the latest value per callback and channel. Ephemeral events have no latest
//! value: up to [`TRANSIENT_QUEUE`] wait, the same number as for any slow bus client. Past that the
//! oldest go, a warning says how many, and callbacks on `bus.dropped` get the count.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use calloop::channel::Sender;
use mlua::{Function, Lua};
use serde_json::{Value, json};
use splinter_ipc::broker::{Broker, ClientId, Delivery, Outbound, TRANSIENT_QUEUE, matches};
use splinter_ipc::channel;
use splinter_ipc::envelope::ErrorCode;
use splinter_ipc::schema;

use super::command::{Commander, Reply};
use super::convert::from_json;
use super::sandbox::{Clock, Failure, Vm};

/// How long one callback may run. Waiting for the main thread doesn't count, up to
/// [`WAITING_ALLOWANCE`].
pub const CALLBACK_BUDGET: Duration = Duration::from_secs(1);

/// How much waiting one callback gets on top of its budget. Without a limit, a loop that asks the
/// bus something in every round would never be stopped.
pub const WAITING_ALLOWANCE: Duration = Duration::from_secs(10);

/// How long a script waits for the main thread's answer.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// The most subscriptions of one VM. There is no unsubscribe, so a callback that subscribes every
/// time it runs would otherwise add up.
const MAX_SUBSCRIPTIONS: usize = 256;

/// The channel that says how many events a client missed.
const DROPPED: &str = "bus.dropped";

/// Channel roots a script can't touch: passwords, and who asks for them. The broker itself has no
/// rules per client, so this is Lua's own. Watching `polkit.*` would also make the shell the
/// session's polkit agent without a dialog, and unanswered requests can lock the account.
const PRIVATE_ROOTS: [&str; 3] = ["auth", "polkit", "greetd"];

/// Identifies a subscription in the whole process, so that an event for a replaced VM finds nobody.
type SubId = u64;

/// Checks that a script may use channels under this root.
pub fn check_root(channel: &str) -> Result<(), String> {
    let root = channel.split('.').next().unwrap_or_default();
    if PRIVATE_ROOTS.contains(&root) {
        return Err(format!(
            "`{root}.*` handles passwords and is not available in Lua"
        ));
    }
    Ok(())
}

/// Checks what `subscribe` (`pattern` true) or `state.get` was given, before the main thread hears
/// of it: while the file runs at startup nobody could answer, and here the error has a line.
fn check_events(name: &str, pattern: bool) -> Result<(), String> {
    let valid = if pattern {
        channel::is_valid_subscription(name)
    } else {
        channel::is_valid_channel(name)
    };
    if !valid {
        // Not repeated: arguments in the wrong order could put anything here.
        return Err("this is not a valid channel name".to_owned());
    }
    check_root(name)?;
    if schema::is_known_subscription(name) || is_declared_later(name) {
        return Ok(());
    }
    if schema::is_command_channel(name) {
        return Err(format!("`{name}` is a command, not an event"));
    }
    Err(format!("unknown event channel `{name}`"))
}

/// Whether plugins make channels like this one when they start, which is after `shell.lua` ran.
fn is_declared_later(name: &str) -> bool {
    channel::is_plugin_channel(name) || name.starts_with("bus.service.")
}

// --- the Lua thread's side ---------------------------------------------------------------------

/// A message to the main thread.
pub struct FromLua {
    /// Which Lua thread. One that was abandoned may still send.
    pub(super) thread: u64,
    pub(super) kind: Kind,
}

pub(super) enum Kind {
    /// A new generation runs, with these subscriptions. The ones before are over.
    Adopted(Vec<(SubId, String)>),
    /// A callback subscribed.
    Subscribe(SubId, String),
    /// `state.get`.
    Get {
        channel: String,
        answer: mpsc::Sender<Option<Value>>,
    },
    /// `command`.
    Command {
        channel: String,
        args: Value,
        reply: mpsc::Sender<Reply>,
    },
}

/// The Lua thread's way to the main thread.
#[derive(Clone)]
pub struct Port {
    pub(super) thread: u64,
    pub(super) to_main: Sender<FromLua>,
    /// Whether the main loop takes messages. At startup it doesn't: it waits for the script.
    pub(super) answering: Arc<AtomicBool>,
    /// A reload waits for the thread, so the callback that runs should come to its end.
    pub(super) hurry: Arc<AtomicBool>,
}

impl Port {
    pub fn send(&self, kind: Kind) {
        // Fails only when the shell is on its way out.
        let _ = self.to_main.send(FromLua {
            thread: self.thread,
            kind,
        });
    }

    #[cfg(test)]
    pub fn detached() -> Self {
        Self {
            thread: 0,
            to_main: calloop::channel::channel().0,
            answering: Arc::default(),
            hurry: Arc::default(),
        }
    }
}

/// Whether the VM's file is still being run for its config, or its callbacks are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Config,
    Callbacks,
}

struct Subscription {
    pattern: String,
    callback: Function,
    /// Of the `subscribe` call.
    line: Option<usize>,
}

/// What the bus functions of one VM share.
pub struct Context {
    pub(super) port: Port,
    pub(super) phase: Cell<Phase>,
    pub(super) clock: Rc<Clock>,
    /// The Lua file, for the log.
    path: std::path::PathBuf,
    subscriptions: RefCell<BTreeMap<SubId, Subscription>>,
}

/// Why there was no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Unanswered {
    Late,
    /// The main thread dropped the question.
    Gone,
}

impl Context {
    pub fn new(path: &std::path::Path, port: Port, clock: Rc<Clock>) -> Self {
        Self {
            port,
            phase: Cell::new(Phase::Config),
            clock,
            path: path.to_owned(),
            subscriptions: RefCell::default(),
        }
    }

    /// Sends a question to the main thread and waits for the answer. A callback's time limit
    /// stands still meanwhile.
    pub fn ask<T>(
        &self,
        timeout: Duration,
        question: impl FnOnce(mpsc::Sender<T>) -> Kind,
    ) -> Result<T, Unanswered> {
        // Asking in a loop would otherwise put a waiting reload off.
        let hurry = self.port.hurry.load(Ordering::Acquire);
        let (answer, answers) = mpsc::channel();
        let asked = Instant::now();
        self.port.send(question(answer));
        let result = answers.recv_timeout(timeout).map_err(|err| match err {
            mpsc::RecvTimeoutError::Timeout => Unanswered::Late,
            mpsc::RecvTimeoutError::Disconnected => Unanswered::Gone,
        });
        if !hurry {
            self.clock.pause(asked.elapsed());
        }
        result
    }

    fn get(&self, channel: &str) -> Result<Option<Value>, String> {
        check_events(channel, false)?;
        // At startup nothing has been published yet, so this is also the truth.
        if !self.port.answering.load(Ordering::Acquire) {
            return Ok(None);
        }
        let timeout = match self.phase.get() {
            Phase::Callbacks => ANSWER_TIMEOUT,
            Phase::Config => ANSWER_TIMEOUT.min(self.clock.left()),
        };
        self.ask(timeout, |answer| Kind::Get {
            channel: channel.to_owned(),
            answer,
        })
        .map_err(|_| "the shell did not answer".to_owned())
    }

    fn subscribe(
        &self,
        pattern: &str,
        callback: Function,
        line: Option<usize>,
    ) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        check_events(pattern, true)?;
        let mut subscriptions = self.subscriptions.borrow_mut();
        if subscriptions.len() >= MAX_SUBSCRIPTIONS {
            return Err(format!(
                "too many subscriptions (the limit is {MAX_SUBSCRIPTIONS} per file)"
            ));
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if self.phase.get() == Phase::Callbacks {
            self.port.send(Kind::Subscribe(id, pattern.to_owned()));
        }
        subscriptions.insert(
            id,
            Subscription {
                pattern: pattern.to_owned(),
                callback,
                line,
            },
        );
        Ok(())
    }

    /// The VM's config is the running one: its callbacks may run from now on. Returns what it
    /// subscribed to.
    pub fn activate(&self) -> Vec<(SubId, String)> {
        self.phase.set(Phase::Callbacks);
        let subscriptions = self.subscriptions.borrow();
        subscriptions
            .iter()
            .map(|(id, sub)| (*id, sub.pattern.clone()))
            .collect()
    }

    /// Lets go of the callbacks, before the VM they live in is closed.
    pub fn clear(&self) {
        self.subscriptions.take();
    }

    fn matching(&self, channel: &str) -> Vec<SubId> {
        let subscriptions = self.subscriptions.borrow();
        subscriptions
            .iter()
            .filter(|(_, sub)| matches(&sub.pattern, channel))
            .map(|(id, _)| *id)
            .collect()
    }
}

/// Adds the native halves of `state.get` and `subscribe`. The sandbox prelude wraps them; like
/// `toml()` they return an error as a message, which Lua raises as a string with a line.
pub fn install(lua: &Lua, context: &Rc<Context>) -> mlua::Result<()> {
    let globals = lua.globals();
    let bus = context.clone();
    globals.set(
        "__get",
        lua.create_function(move |lua, channel: mlua::LuaString| {
            let result = text(&channel)
                .and_then(|channel| bus.get(&channel))
                .and_then(|value| from_json(lua, &value.unwrap_or(Value::Null)));
            Ok(split(result))
        })?,
    )?;
    let bus = context.clone();
    globals.set(
        "__subscribe",
        lua.create_function(
            move |lua, (channel, callback): (mlua::LuaString, Function)| {
                // Level 2: the script's line, past the Lua wrapper.
                let line = lua.inspect_stack(2, |frame| frame.current_line()).flatten();
                Ok(text(&channel)
                    .and_then(|pattern| bus.subscribe(&pattern, callback, line))
                    .err())
            },
        )?,
    )?;
    Ok(())
}

/// A channel name from a script.
pub fn text(name: &mlua::LuaString) -> Result<String, String> {
    name.to_str()
        .map(|name| name.to_string())
        .map_err(|_| "this is not a valid channel name".to_owned())
}

/// A result as the two values the prelude expects: the value, or `nil` and a message.
pub fn split(result: Result<mlua::Value, String>) -> (mlua::Value, Option<String>) {
    match result {
        Ok(value) => (value, None),
        Err(message) => (mlua::Value::Nil, Some(message)),
    }
}

/// Runs the callback of subscription `id`, if it is one of `vm`'s. The error is one line for the
/// log; the subscription stays either way.
pub fn call(vm: &Vm, id: SubId, channel: &str, payload: &Value) -> Option<Result<(), String>> {
    // A clone, so that the callback can subscribe.
    let (callback, pattern, line) = {
        let subscriptions = vm.bus.subscriptions.borrow();
        let sub = subscriptions.get(&id)?;
        (sub.callback.clone(), sub.pattern.clone(), sub.line)
    };
    let ran = vm.with_budget(CALLBACK_BUDGET, WAITING_ALLOWANCE, |lua| {
        let value = from_json(lua, payload).map_err(mlua::Error::runtime)?;
        callback.call::<()>((value, channel))
    });
    let Err(failure) = ran else {
        return Some(Ok(()));
    };
    let path = &vm.bus.path;
    let pattern = channel::for_diagnostics(&pattern);
    let line = line.unwrap_or_default();
    Some(Err(match failure {
        Failure::TimedOut => format!(
            "{}:{line}: the callback for `{pattern}` ran for longer than {CALLBACK_BUDGET:?} and \
             was stopped",
            path.display()
        ),
        Failure::Error(message) => format!(
            "{} (in the callback for `{pattern}`, subscribed on line {line})",
            super::thread::qualify(&message, path)
        ),
    }))
}

/// Runs the callback that is next in `mailbox`, if there is one.
pub fn deliver_next(vms: &[Vm], mailbox: &Mailbox) {
    let run = |id, channel: &str, payload: &Value| {
        if let Some(Err(message)) = vms.iter().find_map(|vm| call(vm, id, channel, payload)) {
            tracing::error!("lua: {message}");
        }
    };
    match mailbox.pop() {
        Some(Next::Event(event)) => run(event.sub, &event.channel, &event.payload),
        Some(Next::Dropped(count)) => {
            tracing::warn!(
                "lua: {count} events were dropped because the callbacks don't keep up with them"
            );
            for id in vms.iter().flat_map(|vm| vm.bus.matching(DROPPED)) {
                run(id, DROPPED, &json!({ "count": count }));
            }
        }
        None => {}
    }
}

// --- between the threads -----------------------------------------------------------------------

/// An event for one callback.
pub struct Event {
    pub sub: SubId,
    pub channel: String,
    pub payload: Value,
    /// It says that something happened, so a later one doesn't replace it.
    pub ephemeral: bool,
}

pub enum Next {
    Event(Event),
    /// This many ephemeral events are missing here.
    Dropped(u64),
}

/// The events that wait for the Lua thread. The lock is held only to add or take one, never while
/// a callback runs.
#[derive(Default)]
pub struct Mailbox(Mutex<Queue>);

#[derive(Default)]
struct Queue {
    events: VecDeque<Event>,
    ephemeral: usize,
    dropped: u64,
    /// The thread has been told and hasn't looked yet.
    told: bool,
}

impl Mailbox {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        // Nothing panics halfway through a change.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds an event. Returns whether the thread has to be told.
    pub fn push(&self, mut event: Event) -> bool {
        let mut oldest = None;
        let mut queue = self.lock();
        if event.ephemeral {
            if queue.ephemeral >= TRANSIENT_QUEUE {
                let at = queue.events.iter().position(|waiting| waiting.ephemeral);
                oldest = at.and_then(|at| queue.events.remove(at));
                queue.dropped += 1;
            } else {
                queue.ephemeral += 1;
            }
            queue.events.push_back(event);
        } else {
            let same = queue.events.iter_mut().find(|waiting| {
                !waiting.ephemeral && waiting.sub == event.sub && waiting.channel == event.channel
            });
            match same {
                // In the old one's place, so that a busy channel isn't put off forever.
                Some(waiting) => std::mem::swap(&mut waiting.payload, &mut event.payload),
                None => queue.events.push_back(event),
            }
        }
        let tell = !std::mem::replace(&mut queue.told, true);
        drop(queue);
        drop(oldest);
        tell
    }

    /// Counts events that were lost before they got here. Returns whether to tell the thread.
    pub fn add_dropped(&self, count: u64) -> bool {
        let mut queue = self.lock();
        queue.dropped += count;
        !std::mem::replace(&mut queue.told, true)
    }

    /// The thread is awake: the next event has to tell it again.
    pub fn seen(&self) {
        self.lock().told = false;
    }

    pub fn is_empty(&self) -> bool {
        let queue = self.lock();
        queue.events.is_empty() && queue.dropped == 0
    }

    pub fn pop(&self) -> Option<Next> {
        let mut queue = self.lock();
        // The oldest are the ones that went, so the gap is in front of what is left.
        if queue.dropped > 0 {
            return Some(Next::Dropped(std::mem::take(&mut queue.dropped)));
        }
        let event = queue.events.pop_front()?;
        if event.ephemeral {
            queue.ephemeral -= 1;
        }
        Some(Next::Event(event))
    }
}

// --- the main thread's side --------------------------------------------------------------------

/// The broker clients of the running generation, and the one that sends commands.
#[derive(Default)]
pub struct Bus {
    clients: BTreeMap<ClientId, SubId>,
    /// Subscriptions to channels that no plugin has declared yet.
    undeclared: Vec<(ClientId, String)>,
    /// Clients of a thread that was let go, to disconnect when the broker is at hand.
    leaving: Vec<ClientId>,
    pub commander: Commander,
}

impl Bus {
    /// The thread is gone or let go, and its subscriptions with it.
    pub fn reset(&mut self) {
        self.undeclared.clear();
        self.leaving
            .extend(std::mem::take(&mut self.clients).into_keys());
        self.leaving.extend(self.commander.reset());
    }

    /// Disconnects what [`reset`](Self::reset) left behind.
    pub fn sweep(&mut self, broker: &mut Broker) {
        for client in self.leaving.drain(..) {
            broker.disconnect(client);
        }
    }

    pub fn apply(&mut self, broker: &mut Broker, kind: Kind) {
        match kind {
            Kind::Adopted(subscriptions) => {
                let old = std::mem::take(&mut self.clients);
                self.undeclared.clear();
                // The new ones first: a channel both watch never loses its last watcher, so the
                // service behind it doesn't stop and start.
                for (id, pattern) in subscriptions {
                    self.subscribe(broker, id, pattern);
                }
                for client in old.into_keys() {
                    broker.disconnect(client);
                }
            }
            Kind::Subscribe(id, pattern) => self.subscribe(broker, id, pattern),
            Kind::Command {
                channel,
                args,
                reply,
            } => self.commander.send(broker, channel, args, reply),
            Kind::Get { channel, answer } => {
                // Fails if the script stopped waiting.
                let _ = answer.send(broker.last_value(&channel).cloned());
            }
        }
    }

    fn subscribe(&mut self, broker: &mut Broker, id: SubId, pattern: String) {
        let client = broker.connect();
        self.clients.insert(client, id);
        self.undeclared.push((client, pattern));
        self.retry(broker);
    }

    /// Subscribes to the channels that didn't exist before. Cheap when there are none, so it can
    /// run whenever a plugin may have declared one.
    pub fn retry(&mut self, broker: &mut Broker) {
        self.undeclared.retain(
            |(client, pattern)| match broker.subscribe(*client, pattern) {
                Ok(()) => false,
                Err(err) if err.code == ErrorCode::UnknownChannel => true,
                Err(err) => {
                    tracing::warn!("lua: a subscription was refused: {}", err.message);
                    false
                }
            },
        );
    }

    /// Puts an event in the mailbox, or gives a waiting script its reply. The result says whether
    /// the thread has to be told, or gives back what isn't for Lua.
    pub fn deliver(&mut self, outbound: Outbound, mailbox: &Mailbox) -> Result<bool, Outbound> {
        if self.commander.deliver(&outbound) {
            return Ok(false);
        }
        let Some(&sub) = self.clients.get(&outbound.client) else {
            return Err(outbound);
        };
        if let Delivery::Dropped(count) = outbound.delivery {
            return Ok(mailbox.add_dropped(count));
        }
        let Some(channel) = outbound.envelope.channel else {
            return Ok(false);
        };
        let ephemeral = outbound.delivery == Delivery::Transient || schema::is_ephemeral(&channel);
        Ok(mailbox.push(Event {
            sub,
            channel,
            payload: outbound.envelope.payload,
            ephemeral,
        }))
    }
}

#[cfg(test)]
mod tests;
