//! The services thread, and the main-thread side that connects it to the broker.
//!
//! [`Services::spawn`] starts one thread with one current-thread tokio runtime. Services run
//! there as tasks, or on a thread of their own when they bring their own loop
//! ([`Service::on_thread`]). They never touch the broker: everything they send crosses one
//! `calloop::channel` and is applied on the main thread by [`Services::apply`].
//!
//! # Writing a service
//!
//! A module exposes one function that declares the service, and one `async fn` that runs it.
//! Each state channel is declared with the payload that means "unavailable". Ephemeral channels,
//! which report things that happen, have none: see [`Service::ephemeral`].
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use splinter_ipc::schema::brightness::{BrightnessSetArgs, BrightnessSetReply, BrightnessState};
//! use splinter_ipc::schema::system::SystemCpu;
//! use splinter_services::ctx::{Commands, ServiceCtx, ServiceResult};
//! use splinter_services::runtime::{Backoff, Service};
//!
//! // A service that answers commands.
//! pub fn brightness() -> Service {
//!     let unavailable = BrightnessState { value: 0.0, raw: 0, max: 0, device: String::new() };
//!     Service::new("brightness", run_brightness)
//!         .event("brightness.screen", &unavailable)
//!         .command("brightness.set")
//!         .restart(Backoff::default())
//! }
//!
//! async fn run_brightness(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
//!     // Connect to the backend and publish the first snapshot here. `?` on an error marks the
//!     // channels unavailable and restarts the service with backoff.
//!     while let Some(command) = commands.recv().await {
//!         match command.args::<BrightnessSetArgs>() {
//!             Ok(args) => {
//!                 let reply = BrightnessSetReply { ok: true, value: Some(args.value), error: None };
//!                 ctx.reply(command, &reply);
//!             }
//!             Err(err) => ctx.fail(command, err),
//!         }
//!     }
//!     Ok(()) // Asked to stop: clean up and return.
//! }
//!
//! // A service that polls, but only while someone watches.
//! pub fn sysstat() -> Service {
//!     Service::new("sysstat", |ctx, _commands| run_sysstat(ctx))
//!         .event("system.cpu", &SystemCpu { percent: 0.0 })
//! }
//!
//! async fn run_sysstat(ctx: ServiceCtx) -> ServiceResult {
//!     let mut last = None;
//!     loop {
//!         ctx.on_first_subscriber().await?;
//!         let mut tick = tokio::time::interval(Duration::from_secs(2));
//!         loop {
//!             tokio::select! {
//!                 biased; // Don't poll once more after the last unsubscribe.
//!                 result = ctx.on_last_unsubscriber() => {
//!                     result?;
//!                     break;
//!                 }
//!                 _ = tick.tick() => {
//!                     let now = SystemCpu { percent: 12.5 };
//!                     if last != Some(now) {
//!                         ctx.publish("system.cpu", &now);
//!                         last = Some(now);
//!                     }
//!                 }
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! Rules for a service:
//!
//! - **Never block the services thread.** Every service there stops while one blocks, and a
//!   blocking call can't be cancelled. Use async I/O, or `tokio::task::spawn_blocking` for sqlite,
//!   image work and PAM.
//! - **Return when asked to stop**: when [`Commands::recv`] gives `None`, an `on_*` method gives
//!   `Err(Stopped)`, or [`ServiceCtx::stopped`] resolves. Await one of them in every `select!`
//!   that can wait for long, including while reconnecting.
//! - **Own your subtasks.** Futures don't have to be `Send`, so `spawn_local` works. Spawn into a
//!   `tokio::task::JoinSet` held by the service, so they die with it, and check its results: tokio
//!   catches a subtask's panic and the runtime doesn't see it.
//! - A backend that is simply **not there** isn't a failure. Publish the unavailable snapshot and
//!   wait for a signal that it arrived. Don't return `Err`, which would retry on a timer.
//!
//! # Wiring the main loop
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use calloop::EventLoop;
//! use calloop::channel::Event;
//! use splinter_ipc::broker::Broker;
//! use splinter_services::runtime::{Service, Services};
//!
//! struct State {
//!     broker: Broker,
//!     services: Services,
//! }
//!
//! impl State {
//!     // After anything that may change subscriptions: a handled envelope, a disconnect.
//!     fn forward_transitions(&mut self) {
//!         while let Some(transition) = self.broker.drain_transition() {
//!             if !self.services.forward(&transition) {
//!                 // Not a channel of these services: main-thread services look at it here.
//!             }
//!         }
//!     }
//! }
//!
//! # fn declared() -> Vec<Service> { Vec::new() }
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
//!     let (services, messages) = Services::spawn()?;
//!     let mut state = State { broker: Broker::new(), services };
//!     for service in declared() {
//!         state.services.register(&mut state.broker, service)?;
//!     }
//!     event_loop.handle().insert_source(messages, |event, _, state| {
//!         if let Event::Msg(message) = event {
//!             state.services.apply(&mut state.broker, message);
//!         }
//!     })?;
//!     event_loop.run(None, &mut state, |_| { /* deliver Broker::drain_one */ })?;
//!     let State { mut broker, services } = state;
//!     services.shutdown(&mut broker, Duration::from_secs(1));
//!     Ok(())
//! }
//! ```
//!
//! Commands need no wiring: [`Services::register`] installs their handlers in the broker.
//!
//! # Lifecycle and ordering
//!
//! The main thread decides everything, in the order messages arrive on the one channel. Each start
//! of a service is a numbered _run_, and every message carries its run.
//!
//! 1. **Before the first run has started**, commands are held and delivered once it has. Subscriber
//!    changes are kept as state, so the run starts knowing whether it is watched.
//! 2. **While running**, commands arrive in order and each gets exactly one answer. A service can
//!    have 256 unanswered commands, counting the held ones; more fail at once.
//! 3. **When a run fails** (a panic or an `Err`), it is logged. Its unanswered commands are failed,
//!    then its state channels get their unavailable payloads. Anything it published earlier is already
//!    applied; anything it still sends, from a leftover task or thread, is ignored. So the
//!    unavailable payload stays until a new run publishes.
//! 4. **While it is down**, waiting to restart or for good, commands fail at once. They are not held,
//!    because the wait can outlast the caller's timeout.
//! 5. **A restart** is a new run: rule 1 applies for subscribers, so a client that stayed subscribed
//!    is seen. A service restarts only if it was declared with [`Service::restart`].
//! 6. **A run that returns `Ok`** has finished: its last values stay, unanswered and later commands
//!    fail, and it isn't restarted.
//! 7. **On shutdown** unanswered commands fail first, then services are asked to stop. What they send
//!    from then on is ignored. A command it had already taken may still be carried out.
//!
//! Events are **not** bounded. The services thread must not block on the main thread, and dropping
//! an event could lose the last snapshot, which nothing would send again. So a service has to keep
//! its own rate down: publish only on change, and coalesce bursts.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::future::Future;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc as std_mpsc;
use std::thread;
use std::time::Duration;

use calloop::channel::{Channel, Sender, channel};
use serde::Serialize;
use serde_json::Value;
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::interest::{Edge, OwnerWatch, Transition};
use splinter_ipc::schema;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{JoinSet, LocalSet};
use tokio::time::{Instant, timeout};

use crate::ctx::{
    Command, Commands, Inbox, MessageKind, Origin, ServiceCtx, ServiceMessage, ServiceResult,
    ToService, internal, stopped,
};

// Panic isolation needs unwinding.
#[cfg(not(panic = "unwind"))]
compile_error!(
    "splinter-services needs panic = \"unwind\": a service panic must not end the shell"
);

/// Grace period when [`Services`] is dropped without [`Services::shutdown`].
const DROP_GRACE: Duration = Duration::from_secs(1);

/// How much longer than the grace period the main thread waits for the services thread itself.
const THREAD_MARGIN: Duration = Duration::from_millis(250);

/// Most commands a service can leave unanswered. More than this means it is stuck.
const MAX_PENDING: usize = 256;

/// Shortest run that can count as healthy and start a restart backoff over. Without a floor, a
/// short longest delay would let a service that always fails restart for ever.
const HEALTHY_RUN: Duration = Duration::from_secs(30);

/// How long a thread that refused a message gets to return by itself.
const ENDING: Duration = Duration::from_millis(100);

/// Growing delays between retries, up to a number of attempts.
///
/// The limit is there so that something permanently broken doesn't wake the machine for ever.
/// Used by the runtime for [`Service::restart`], and by services to reconnect to a backend.
#[derive(Debug, Clone)]
pub struct Backoff {
    first: Duration,
    max: Duration,
    attempts: u32,
    used: u32,
    /// End of a [`wait`](Self::wait) that hasn't completed.
    deadline: Option<Instant>,
}

impl Default for Backoff {
    /// 500 ms doubling up to 30 s, 10 attempts: about two and a half minutes in all.
    fn default() -> Self {
        Self::new(Duration::from_millis(500), Duration::from_secs(30), 10)
    }
}

impl Backoff {
    /// Creates a backoff that starts at `first`, doubles up to `max`, and allows `attempts` delays.
    pub const fn new(first: Duration, max: Duration, attempts: u32) -> Self {
        Self {
            first,
            max,
            attempts,
            used: 0,
            deadline: None,
        }
    }

    /// Returns the next delay, or `None` when the attempts are used up.
    pub fn next_delay(&mut self) -> Option<Duration> {
        if self.used == self.attempts {
            return None;
        }
        let factor = 2_u32.saturating_pow(self.used);
        self.used += 1;
        Some(self.first.saturating_mul(factor).min(self.max))
    }

    /// Sleeps for the next delay. Returns `false` at once when the attempts are used up.
    ///
    /// Needs the services thread. A service must also watch for the stop signal and its commands
    /// meanwhile, so use this in a `tokio::select!`. If another branch wins, the next call goes on
    /// with the same delay and uses no further attempt.
    pub async fn wait(&mut self) -> bool {
        let deadline = match self.deadline {
            Some(deadline) => deadline,
            None => match self.next_delay() {
                Some(delay) => *self.deadline.insert(Instant::now() + delay),
                None => return false,
            },
        };
        tokio::time::sleep_until(deadline).await;
        self.deadline = None;
        true
    }

    /// Starts over from the first delay. Call it once the retried thing works again.
    pub fn reset(&mut self) {
        self.used = 0;
        self.deadline = None;
    }
}

type TaskFuture = Pin<Box<dyn Future<Output = ServiceResult>>>;
type DeliverFn = Box<dyn FnMut(ToService) -> Result<(), ToService>>;
type ThreadBody = Box<dyn FnOnce(ServiceCtx) -> ServiceResult + Send>;

enum Start {
    Task(Box<dyn FnMut(ServiceCtx, Commands) -> TaskFuture + Send>),
    Thread(Box<dyn FnMut() -> (DeliverFn, ThreadBody) + Send>),
}

/// A service's declaration: its name, channels, commands and how to run it.
pub struct Service {
    name: &'static str,
    /// Channels and their unavailable payloads, which ephemeral ones don't have.
    events: Vec<(String, Option<Result<Value, serde_json::Error>>)>,
    commands: Vec<String>,
    /// Channels that all have to be watched. Empty: any channel will do.
    needs: Vec<String>,
    restart: Option<Backoff>,
    start: Start,
}

impl Service {
    /// Declares a service that runs as a task on the services thread.
    ///
    /// `run` is called on that thread, once per run. Its future doesn't have to be `Send`.
    pub fn new<F, Fut>(name: &'static str, mut run: F) -> Self
    where
        F: FnMut(ServiceCtx, Commands) -> Fut + Send + 'static,
        Fut: Future<Output = ServiceResult> + 'static,
    {
        Self::with_start(
            name,
            Start::Task(Box::new(move |ctx, commands| Box::pin(run(ctx, commands)))),
        )
    }

    /// Declares a service with a loop of its own, such as PipeWire's, on its own thread.
    ///
    /// `connect` is called once per run and returns the two halves: a function that puts a
    /// [`ToService`] on the loop's channel, and the body to run on the new thread. The first one
    /// hands the message back if the loop is gone. The body must return after
    /// [`ToService::Stop`]; [`ServiceCtx::is_stopped`] tells it too. The first half is dropped
    /// right after `Stop`, so a loop that ends when its channel closes also ends if `Stop` is lost.
    ///
    /// Messages are delivered in order, on the services thread. A receiver that makes delivery wait
    /// therefore delays the other services, but not drawing or input. `pipewire::channel` does
    /// this: it holds its lock while the receiver's callback runs, so keep that callback short.
    ///
    /// ```
    /// use splinter_services::ctx::{ServiceCtx, ServiceResult, ToService};
    /// use splinter_services::runtime::Service;
    ///
    /// fn audio() -> Service {
    ///     Service::on_thread("audio", || {
    ///         let (sender, receiver) = pipewire::channel::channel();
    ///         (move |message| sender.send(message), move |ctx| run(ctx, receiver))
    ///     })
    /// }
    ///
    /// fn run(ctx: ServiceCtx, receiver: pipewire::channel::Receiver<ToService>) -> ServiceResult {
    ///     // Create the MainLoop here and attach `receiver` to it.
    ///     Ok(())
    /// }
    /// # audio();
    /// ```
    ///
    /// A panic while delivering fails the run like a panic in the body. The next run waits until the
    /// old body has returned, so two never run at once.
    ///
    /// Panics are caught only if they can unwind to the body. **A panic inside a callback that C
    /// calls, such as a PipeWire listener, aborts the whole process**, so those must not panic.
    pub fn on_thread<C, D, B>(name: &'static str, mut connect: C) -> Self
    where
        C: FnMut() -> (D, B) + Send + 'static,
        D: FnMut(ToService) -> Result<(), ToService> + 'static,
        B: FnOnce(ServiceCtx) -> ServiceResult + Send + 'static,
    {
        Self::with_start(
            name,
            Start::Thread(Box::new(move || {
                let (deliver, body) = connect();
                (Box::new(deliver), Box::new(body))
            })),
        )
    }

    fn with_start(name: &'static str, start: Start) -> Self {
        Self {
            name,
            events: Vec::new(),
            commands: Vec::new(),
            needs: Vec::new(),
            restart: None,
            start,
        }
    }

    /// Declares a state channel and the payload that means it is unavailable.
    ///
    /// The runtime publishes `unavailable` when the service fails. The service publishes the same
    /// thing itself when only its backend is missing.
    #[must_use]
    pub fn event<T: Serialize + ?Sized>(mut self, channel: &str, unavailable: &T) -> Self {
        self.events
            .push((channel.to_owned(), Some(serde_json::to_value(unavailable))));
        self
    }

    /// Declares a channel the schema marks as ephemeral, such as `notifications.posted`.
    ///
    /// Nothing is published on it when the service fails: that would look like a real event.
    #[must_use]
    pub fn ephemeral(mut self, channel: &str) -> Self {
        self.events.push((channel.to_owned(), None));
        self
    }

    /// Declares a command the service answers.
    #[must_use]
    pub fn command(mut self, channel: &str) -> Self {
        self.commands.push(channel.to_owned());
        self
    }

    /// Makes the service count as watched only while every one of `channels` is, instead of any of
    /// its channels. For a service that takes something over from other programs, which must not
    /// happen for a client that shows only a part. They have to be declared too.
    #[must_use]
    pub fn watched_when_all(mut self, channels: &[&str]) -> Self {
        self.needs = channels.iter().map(|&name| name.to_owned()).collect();
        self
    }

    /// Restarts the service after a failure. Without this, a failed service stays down.
    ///
    /// The backoff starts over after a run that lasted at least 30 seconds and at least its longest
    /// delay.
    #[must_use]
    pub fn restart(mut self, backoff: Backoff) -> Self {
        self.restart = Some(backoff);
        self
    }
}

impl fmt::Debug for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Service")
            .field("name", &self.name)
            .field("events", &self.events)
            .field("commands", &self.commands)
            .field("restart", &self.restart)
            .finish_non_exhaustive()
    }
}

/// A service's declaration was rejected. Nothing was registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterError {
    /// Name of the rejected service.
    pub service: &'static str,
    /// What is wrong with it.
    pub message: String,
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "service '{}': {}", self.service, self.message)
    }
}

impl std::error::Error for RegisterError {}

/// How the main thread reaches the current run of a service.
enum Link {
    /// The first run hasn't started; commands wait here.
    Starting(Vec<Command>),
    Up(Inbox),
    Down,
}

/// Main-thread state of one service.
struct Slot {
    name: &'static str,
    events: Vec<(String, Option<Value>)>,
    /// See [`Service::watched_when_all`].
    needs: Vec<String>,
    link: Link,
    /// The current run, or the last one when down.
    origin: Arc<Origin>,
    /// Commands accepted by the current run and not answered yet, at most [`MAX_PENDING`].
    pending: BTreeSet<RequestId>,
    /// Dropping it asks the service to stop.
    watched: watch::Sender<bool>,
}

impl Slot {
    fn command(&mut self, channel: &str, request: RequestId, args: &Value) -> Outcome {
        if self.pending.len() >= MAX_PENDING {
            let message = format!("service '{}' has too many unanswered commands", self.name);
            return Outcome::Fail(internal(message));
        }
        let command = Command::new(channel, args, request, Arc::clone(&self.origin));
        let accepted = match &mut self.link {
            Link::Starting(held) => {
                held.push(command);
                true
            }
            Link::Up(inbox) => inbox.command(command),
            Link::Down => false,
        };
        if accepted {
            self.pending.insert(request);
            Outcome::Pending
        } else {
            // The dropped command also reports itself unanswered; `apply` ignores that because the
            // request isn't pending.
            Outcome::Fail(internal(format!("service '{}' is not running", self.name)))
        }
    }

    fn is_live(&self, run: u64) -> bool {
        self.origin.run == run && !matches!(self.link, Link::Down)
    }
}

/// Main-thread side of the services: applies what they send to the broker, and forwards commands
/// and subscriber changes to them.
///
/// See the [module docs](self) for the wiring.
pub struct Services {
    control: mpsc::UnboundedSender<Control>,
    out: Sender<ServiceMessage>,
    slots: Vec<Rc<RefCell<Slot>>>,
    /// Event channel to index in `slots`.
    owners: BTreeMap<String, usize>,
    commands: BTreeSet<String>,
    watched_channels: BTreeSet<String>,
    owner_watch: OwnerWatch,
    /// Reports whether every service stopped in time, once the runtime is gone.
    done: Option<std_mpsc::Receiver<bool>>,
}

impl Services {
    /// Starts the services thread.
    ///
    /// Insert the returned channel into the main loop and pass its messages to
    /// [`apply`](Self::apply). The new thread inherits the caller's signal mask, so block the
    /// signals the main loop handles before calling this.
    pub fn spawn() -> io::Result<(Self, Channel<ServiceMessage>)> {
        let (mut services, messages, worker) = Self::parts();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (done_tx, done) = std_mpsc::channel();
        thread::Builder::new()
            .name(String::from("services"))
            .spawn(move || {
                let local = LocalSet::new();
                let clean = local.block_on(&runtime, worker.run());
                // Drops the services that ignored the stop signal.
                drop(local);
                // Doesn't wait for `spawn_blocking` work.
                runtime.shutdown_background();
                let _ = done_tx.send(clean);
            })?;
        services.done = Some(done);
        Ok((services, messages))
    }

    fn parts() -> (Self, Channel<ServiceMessage>, Worker) {
        let (control, control_rx) = mpsc::unbounded_channel();
        let (out, messages) = channel();
        let services = Self {
            control,
            out,
            slots: Vec::new(),
            owners: BTreeMap::new(),
            commands: BTreeSet::new(),
            watched_channels: BTreeSet::new(),
            owner_watch: OwnerWatch::new(),
            done: None,
        };
        (
            services,
            messages,
            Worker {
                control: control_rx,
            },
        )
    }

    /// Checks a service's declaration, installs its command handlers in `broker` and starts it.
    ///
    /// Every channel must be in the schema, every unavailable payload must fit it, and no other
    /// service may have the same name, channel or command. Clients may already be subscribed.
    pub fn register(&mut self, broker: &mut Broker, service: Service) -> Result<(), RegisterError> {
        let Service {
            name,
            events,
            commands,
            needs,
            restart,
            start,
        } = service;
        let error = |message: String| RegisterError {
            service: name,
            message,
        };

        let mut seen = BTreeSet::new();
        let mut checked = Vec::with_capacity(events.len());
        for (channel, unavailable) in events {
            let unavailable = unavailable
                .transpose()
                .map_err(|err| error(format!("unavailable payload of '{channel}': {err}")))?;
            match &unavailable {
                Some(_) if schema::is_ephemeral(&channel) => {
                    return Err(error(format!(
                        "'{channel}' is ephemeral, so it has no unavailable payload"
                    )));
                }
                Some(payload) => {
                    schema::validate_event(&channel, payload).map_err(|err| error(err.message))?;
                }
                None if !schema::is_ephemeral(&channel) => {
                    return Err(error(format!("'{channel}' is not an ephemeral event")));
                }
                None => {}
            }
            if self.owners.contains_key(&channel) || !seen.insert(channel.clone()) {
                return Err(error(format!("event '{channel}' is already declared")));
            }
            checked.push((channel, unavailable));
        }
        if let Some(channel) = needs.iter().find(|name| !seen.contains(*name)) {
            return Err(error(format!("'{channel}' is needed but not declared")));
        }
        for channel in &commands {
            if !schema::is_command_channel(channel) {
                return Err(error(format!("'{channel}' is not a command in the schema")));
            }
            if self.commands.contains(channel) || !seen.insert(channel.clone()) {
                return Err(error(format!("command '{channel}' is already declared")));
            }
        }
        if self.slots.iter().any(|slot| slot.borrow().name == name) {
            return Err(error(String::from("the name is already taken")));
        }
        if self.control.is_closed() {
            return Err(error(String::from("the services thread is not running")));
        }

        let index = self.slots.len();
        let origin = Origin::new(index, 1, self.out.clone());
        let (watched, watched_rx) = watch::channel(false);
        let slot = Rc::new(RefCell::new(Slot {
            name,
            events: checked,
            needs,
            link: Link::Starting(Vec::new()),
            origin: Arc::clone(&origin),
            pending: BTreeSet::new(),
            watched,
        }));

        for channel in commands {
            let target: Weak<RefCell<Slot>> = Rc::downgrade(&slot);
            let command = channel.clone();
            broker
                .register_command(
                    &channel,
                    Box::new(move |request, args| match target.upgrade() {
                        Some(slot) => slot.borrow_mut().command(&command, request, args),
                        None => Outcome::Fail(internal("services are shut down")),
                    }),
                )
                .map_err(|err| error(err.message))?;
            self.commands.insert(channel);
        }

        let channels: Vec<String> = slot
            .borrow()
            .events
            .iter()
            .map(|(channel, _)| channel.clone())
            .collect();
        self.slots.push(slot);
        for channel in channels {
            self.owners.insert(channel.clone(), index);
            // Transitions from before now may have been drained already. If they are still queued,
            // `forward` skips the ones this accounts for.
            if broker.watchers(&channel) > 0 {
                self.forward(&Transition {
                    channel,
                    edge: Edge::First,
                });
            }
        }

        let _ = self.control.send(Control::Start(Supervisor {
            name,
            start,
            restart,
            origin,
            watched: watched_rx,
        }));
        Ok(())
    }

    /// Passes a drained broker transition to the service owning the channel.
    ///
    /// Returns `false` if none of these services owns it, so the caller can offer it to services
    /// that live on the main thread.
    pub fn forward(&mut self, transition: &Transition) -> bool {
        let Some(&index) = self.owners.get(&transition.channel) else {
            return false;
        };
        let changed = match transition.edge {
            Edge::First => self.watched_channels.insert(transition.channel.clone()),
            Edge::Last => self.watched_channels.remove(&transition.channel),
        };
        if !changed {
            return true;
        }
        let slot = self.slots[index].borrow();
        let any = self.owner_watch.apply(slot.name, transition.edge);
        let change = if slot.needs.is_empty() {
            any.map(|edge| edge == Edge::First)
        } else {
            let mut needs = slot.needs.iter();
            let all = needs.all(|channel| self.watched_channels.contains(channel));
            (all != *slot.watched.borrow()).then_some(all)
        };
        if let Some(watched) = change {
            slot.watched.send_replace(watched);
            if let Link::Up(inbox) = &slot.link {
                inbox.watched(watched);
            }
        }
        true
    }

    /// Applies one message from the services to the broker.
    pub fn apply(&mut self, broker: &mut Broker, message: ServiceMessage) {
        let ServiceMessage { origin, kind } = message;
        let Some(slot) = self.slots.get(origin.service) else {
            return;
        };
        let mut slot = slot.borrow_mut();
        let slot = &mut *slot;

        if let MessageKind::Started(inbox) = kind {
            slot.origin = origin;
            if *slot.watched.borrow() {
                inbox.watched(true);
            }
            if let Link::Starting(held) = &mut slot.link {
                for command in held.drain(..) {
                    // If the run is already over, its `Ended` fails the command.
                    inbox.command(command);
                }
            }
            slot.link = Link::Up(inbox);
            return;
        }
        if !slot.is_live(origin.run) {
            tracing::debug!("ignored a message from an ended run of '{}'", slot.name);
            return;
        }

        match kind {
            MessageKind::Started(_) => {}
            MessageKind::Publish(channel, payload) => {
                if !slot.events.iter().any(|(declared, _)| *declared == channel) {
                    tracing::error!("service '{}' didn't declare '{channel}'", slot.name);
                } else if let Err(err) = broker.publish(&channel, payload) {
                    tracing::error!("service '{}': {err}", slot.name);
                }
            }
            MessageKind::Reply(request, result) => {
                if slot.pending.remove(&request) {
                    broker.complete(request, result);
                }
            }
            MessageKind::Ended { failed } => {
                slot.link = Link::Down;
                let reason = if failed { "failed" } else { "has finished" };
                let error = internal(format!("service '{}' {reason}", slot.name));
                for request in std::mem::take(&mut slot.pending) {
                    broker.complete(request, Err(error.clone()));
                }
                if failed {
                    for (channel, unavailable) in &slot.events {
                        let Some(unavailable) = unavailable else {
                            continue;
                        };
                        // A service that keeps failing doesn't repeat itself.
                        if broker.last_value(channel) == Some(unavailable) {
                            continue;
                        }
                        if let Err(err) = broker.publish(channel, unavailable.clone()) {
                            tracing::error!("service '{}': {err}", slot.name);
                        }
                    }
                }
            }
        }
    }

    /// Stops every service and the services thread, waiting at most a little longer than `grace`.
    ///
    /// Unanswered commands are failed first, so drain the broker once more afterwards. Services
    /// that haven't returned after `grace` are dropped; a thread of their own is left behind and
    /// ends with the process. So is the services thread itself if a service blocks it.
    ///
    /// Returns whether everything stopped in time.
    pub fn shutdown(mut self, broker: &mut Broker, grace: Duration) -> bool {
        self.stop(broker, grace);
        let Some(done) = self.done.take() else {
            return true;
        };
        // The thread isn't joined: thread-local destructors run after `done` and could block.
        match done.recv_timeout(grace.saturating_add(THREAD_MARGIN)) {
            Ok(clean) => clean,
            Err(std_mpsc::RecvTimeoutError::Timeout) => {
                tracing::error!("the services thread didn't stop: a service is blocking it");
                false
            }
            Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                tracing::error!("the services thread panicked");
                false
            }
        }
    }

    fn stop(&mut self, broker: &mut Broker, grace: Duration) {
        // Dropping a slot drops its `watched` sender, which is the stop signal.
        for slot in self.slots.drain(..) {
            let pending = std::mem::take(&mut slot.borrow_mut().pending);
            for request in pending {
                broker.complete(request, Err(internal("services are shutting down")));
            }
        }
        let _ = self.control.send(Control::Shutdown(grace));
    }
}

impl fmt::Debug for Services {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.slots.iter().map(|slot| slot.borrow().name).collect();
        f.debug_struct("Services")
            .field("services", &names)
            .finish_non_exhaustive()
    }
}

enum Control {
    Start(Supervisor),
    Shutdown(Duration),
}

/// Runs on the services thread and owns every supervisor.
struct Worker {
    control: mpsc::UnboundedReceiver<Control>,
}

impl Worker {
    /// Runs until shutdown. Returns whether every service stopped within the grace period.
    async fn run(mut self) -> bool {
        let mut supervisors = JoinSet::new();
        let mut names = HashMap::new();
        let grace = loop {
            match self.control.recv().await {
                Some(Control::Start(supervisor)) => {
                    let name = supervisor.name;
                    names.insert(supervisors.spawn_local(supervisor.run()).id(), name);
                }
                Some(Control::Shutdown(grace)) => break grace,
                None => break DROP_GRACE,
            }
        };
        let all_stopped = async {
            while let Some(result) = supervisors.join_next_with_id().await {
                let id = result.map_or_else(|err| err.id(), |(id, ())| id);
                names.remove(&id);
            }
        };
        if tokio::time::timeout(grace, all_stopped).await.is_ok() {
            return true;
        }
        let stuck: Vec<&str> = names.into_values().collect();
        tracing::warn!(
            "services that ignored the stop signal: {}",
            stuck.join(", ")
        );
        false
    }
}

/// Runs one service, and restarts it when asked to.
struct Supervisor {
    name: &'static str,
    start: Start,
    restart: Option<Backoff>,
    /// The run about to start.
    origin: Arc<Origin>,
    watched: watch::Receiver<bool>,
}

impl Supervisor {
    async fn run(mut self) {
        while self.watched.has_changed().is_ok() {
            let started = Instant::now();
            let Run { result, body } = self.run_once().await;
            let lasted = started.elapsed();
            self.origin.over.store(true, Ordering::Release);
            let stopping = self.watched.has_changed().is_err();
            match &result {
                Ok(()) if stopping => {}
                Ok(()) => tracing::info!("service '{}' finished", self.name),
                Err(Failure::Panic(reason)) => {
                    tracing::error!("service '{}' panicked: {reason}", self.name);
                }
                // Usually `Stopped`, passed on with `?`.
                Err(Failure::Error(reason)) if stopping => {
                    tracing::debug!("service '{}' stopped: {reason}", self.name);
                }
                Err(Failure::Error(reason)) => {
                    tracing::error!("service '{}' failed: {reason}", self.name);
                }
            }
            let failed = result.is_err();
            if !stopping {
                self.origin.send(MessageKind::Ended { failed });
            }
            if let Some(body) = body {
                // Shutdown bounds this; until then the service just stays down.
                let _ = body.await;
            }

            let Some(backoff) = self.restart.as_mut().filter(|_| failed && !stopping) else {
                return;
            };
            if lasted >= backoff.max.max(HEALTHY_RUN) {
                backoff.reset();
            }
            tokio::select! {
                biased;
                () = stopped(&mut self.watched) => return,
                more = backoff.wait() => if !more {
                    tracing::error!("service '{}' keeps failing, giving up", self.name);
                    return;
                }
            }
            self.origin = Origin::new(
                self.origin.service,
                self.origin.run + 1,
                self.origin.out.clone(),
            );
        }
    }

    async fn run_once(&mut self) -> Run {
        let ctx = ServiceCtx::new(Arc::clone(&self.origin), self.watched.clone());
        match &mut self.start {
            Start::Task(run) => {
                let (sender, queue) = mpsc::unbounded_channel();
                self.origin.send(MessageKind::Started(Inbox::Task(sender)));
                let commands = Commands::new(queue, self.watched.clone());
                let future = match catch_unwind(AssertUnwindSafe(|| run(ctx, commands))) {
                    Ok(future) => future,
                    Err(panic) => return Run::ended(Err(Failure::panic(&*panic))),
                };
                // A task of its own, because tokio catches its panic.
                Run::ended(match tokio::task::spawn_local(future).await {
                    Ok(result) => result.map_err(Failure::error),
                    Err(err) => Err(match err.try_into_panic() {
                        Ok(panic) => Failure::panic(&*panic),
                        Err(err) => Failure::error(err),
                    }),
                })
            }
            Start::Thread(connect) => {
                let (sender, queue) = mpsc::unbounded_channel();
                self.origin
                    .send(MessageKind::Started(Inbox::Thread(sender)));
                let (deliver, body) = match catch_unwind(AssertUnwindSafe(connect)) {
                    Ok(halves) => halves,
                    Err(panic) => return Run::ended(Err(Failure::panic(&*panic))),
                };
                let (ended_tx, ended) = oneshot::channel();
                let spawned = thread::Builder::new()
                    .name(self.name.to_owned())
                    .spawn(move || {
                        let result = catch_unwind(AssertUnwindSafe(|| body(ctx)));
                        let _ = ended_tx.send(match result {
                            Ok(result) => result.map_err(Failure::error),
                            Err(panic) => Err(Failure::panic(&*panic)),
                        });
                    });
                match spawned {
                    Ok(_) => self.feed_thread(queue, deliver, ended).await,
                    Err(err) => Run::ended(Err(Failure::error(err))),
                }
            }
        }
    }

    /// Passes messages on to a service's own thread until its body returns.
    async fn feed_thread(
        &mut self,
        mut queue: mpsc::UnboundedReceiver<ToService>,
        mut deliver: DeliverFn,
        mut ended: BodyEnd,
    ) -> Run {
        let name = self.name;
        let mut deliver = move |message| {
            catch_unwind(AssertUnwindSafe(|| deliver(message)))
                .map_err(|panic| Failure::panic(&*panic))
        };
        let log_stop = |outcome: Result<Result<(), ToService>, Failure>| match outcome {
            Ok(Ok(())) => {}
            Ok(Err(_)) => tracing::warn!("service '{name}' didn't take the stop message"),
            Err(Failure::Panic(reason) | Failure::Error(reason)) => {
                tracing::warn!("giving the stop message to '{name}' panicked: {reason}");
            }
        };
        loop {
            tokio::select! {
                biased;
                result = &mut ended => {
                    return Run::ended(result.unwrap_or_else(|err| Err(Failure::error(err))));
                }
                // Commands still queued have been failed already, so they are skipped.
                () = stopped(&mut self.watched) => {
                    log_stop(deliver(ToService::Stop));
                    // Closes the service's channel, which ends a loop that missed the message.
                    drop(deliver);
                    let result = ended.await;
                    return Run::ended(result.unwrap_or_else(|err| Err(Failure::error(err))));
                }
                Some(message) = queue.recv() => match deliver(message) {
                    Ok(Ok(())) => {}
                    Ok(Err(message)) => {
                        tracing::warn!("service '{name}' didn't take a message");
                        match message {
                            ToService::Command(command) => {
                                let reason = format!("service '{name}' is unreachable");
                                command.answer(Err(internal(reason)));
                            }
                            // Nobody repeats it, so the service would never learn it is watched.
                            // Usually the loop is just ending: prefer the body's own result.
                            ToService::Watched(_) | ToService::Stop => {
                                if let Ok(result) = timeout(ENDING, &mut ended).await {
                                    return Run::ended(
                                        result.unwrap_or_else(|err| Err(Failure::error(err))),
                                    );
                                }
                                self.origin.over.store(true, Ordering::Release);
                                log_stop(deliver(ToService::Stop));
                                return Run {
                                    result: Err(Failure::error("it takes no messages")),
                                    body: Some(ended),
                                };
                            }
                        }
                    }
                    Err(failure) => {
                        // Set first, so that the message or `is_stopped` ends the body.
                        self.origin.over.store(true, Ordering::Release);
                        log_stop(deliver(ToService::Stop));
                        return Run { result: Err(failure), body: Some(ended) };
                    }
                }
            }
        }
    }
}

/// Resolves when the body of a service on its own thread has returned.
type BodyEnd = oneshot::Receiver<Result<(), Failure>>;

/// How a run ended.
struct Run {
    result: Result<(), Failure>,
    /// Set if the run failed while its thread was still going.
    body: Option<BodyEnd>,
}

impl Run {
    fn ended(result: Result<(), Failure>) -> Self {
        Self { result, body: None }
    }
}

/// Why a run failed, as text for the log.
enum Failure {
    Panic(String),
    Error(String),
}

impl Failure {
    fn panic(payload: &(dyn Any + Send)) -> Self {
        let message = payload
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned());
        Self::Panic(message.unwrap_or_else(|| String::from("no message")))
    }

    fn error(err: impl fmt::Display) -> Self {
        Self::Error(err.to_string())
    }
}

/// A broker and services on one thread with paused time, for testing services without waiting.
#[cfg(test)]
pub(crate) mod testing {
    use std::time::Duration;

    use calloop::channel::Channel;
    use serde_json::Value;
    use splinter_ipc::broker::{Broker, ClientId};
    use splinter_ipc::{Envelope, MessageType};
    use tokio::task::{JoinHandle, LocalSet};

    use super::{Service, Services};
    use crate::ctx::ServiceMessage;

    pub(crate) struct Harness {
        pub(crate) broker: Broker,
        pub(crate) services: Services,
        pub(crate) client: ClientId,
        messages: Channel<ServiceMessage>,
        worker: JoinHandle<bool>,
    }

    /// Runs `test` on a paused tokio clock, next to the services it registers.
    pub(crate) fn run(test: impl AsyncFnOnce(Harness)) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        LocalSet::new().block_on(&runtime, async {
            let (services, messages, worker) = Services::parts();
            let mut broker = Broker::new();
            let client = broker.connect();
            test(Harness {
                broker,
                services,
                client,
                messages,
                worker: tokio::task::spawn_local(worker.run()),
            })
            .await;
        });
    }

    impl Harness {
        pub(crate) fn register(&mut self, service: Service) {
            self.services.register(&mut self.broker, service).unwrap();
        }

        /// Lets every service run until it waits, and applies what they sent. Time stands still.
        pub(crate) async fn settle(&mut self) {
            for _ in 0..50 {
                self.forward();
                while let Ok(message) = self.messages.try_recv() {
                    self.services.apply(&mut self.broker, message);
                }
                tokio::task::yield_now().await;
            }
        }

        /// Moves the clock, then settles.
        pub(crate) async fn advance(&mut self, by: Duration) {
            tokio::time::advance(by).await;
            self.settle().await;
        }

        pub(crate) fn subscribe(&mut self, pattern: &str) {
            self.broker.subscribe(self.client, pattern).unwrap();
            self.forward();
        }

        pub(crate) fn unsubscribe(&mut self, pattern: &str) {
            self.broker.unsubscribe(self.client, pattern).unwrap();
            self.forward();
        }

        fn forward(&mut self) {
            while let Some(transition) = self.broker.drain_transition() {
                self.services.forward(&transition);
            }
        }

        pub(crate) fn command(&mut self, id: &str, channel: &str, args: Value) {
            self.broker
                .handle(self.client, command(id, channel, args))
                .unwrap();
        }

        /// Everything the client received since the last call.
        pub(crate) fn received(&mut self) -> Vec<Envelope> {
            std::iter::from_fn(|| self.broker.drain_one())
                .map(|out| out.envelope)
                .collect()
        }

        /// Stops the services and returns whether they all did within `grace`.
        pub(crate) async fn stop(mut self, grace: Duration) -> (bool, Broker) {
            self.services.stop(&mut self.broker, grace);
            (self.worker.await.unwrap(), self.broker)
        }
    }

    pub(crate) fn command(id: &str, channel: &str, args: Value) -> Envelope {
        let mut envelope = Envelope::new(MessageType::Command);
        envelope.id = Some(id.to_owned());
        envelope.channel = Some(channel.to_owned());
        envelope.payload = args;
        envelope
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, mpsc as std_mpsc};
    use std::time::Duration;

    use calloop::EventLoop;
    use calloop::channel::Event;
    use serde_json::{Value, json};
    use splinter_ipc::broker::{Broker, ClientId};
    use splinter_ipc::schema::brightness::{BrightnessSetArgs, BrightnessSetReply};
    use splinter_ipc::schema::system::SystemCpu;
    use splinter_ipc::{Envelope, MessageType};
    use tokio::sync::Notify;
    use tokio::time::Instant;

    use super::testing::{self, Harness};
    use super::{Backoff, Service, Services};
    use crate::ctx::{Commands, ServiceCtx, ServiceResult, ToService};

    const CPU: &str = "system.cpu";
    const SCREEN: &str = "brightness.screen";
    const SET: &str = "brightness.set";
    const GRACE: Duration = Duration::from_secs(1);

    fn cpu(percent: f64) -> SystemCpu {
        SystemCpu { percent }
    }

    fn screen(value: f64) -> Value {
        json!({ "value": value, "raw": 0, "max": 100, "device": "fake" })
    }

    fn unavailable() -> Value {
        json!({ "value": 0.0, "raw": 0, "max": 0, "device": "" })
    }

    fn ok_reply(value: f64) -> BrightnessSetReply {
        BrightnessSetReply {
            ok: true,
            value: Some(value),
            error: None,
        }
    }

    /// Publishes, answers `brightness.set` by publishing the new value, and panics on 0.13.
    async fn fake(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
        ctx.publish(SCREEN, &screen(0.5));
        while let Some(command) = commands.recv().await {
            let args: BrightnessSetArgs = command.args().unwrap();
            assert!((args.value - 0.13).abs() > f64::EPSILON, "unlucky");
            ctx.publish(SCREEN, &screen(args.value));
            ctx.reply(command, &ok_reply(args.value));
        }
        Ok(())
    }

    fn fake_service() -> Service {
        Service::new("fake", fake)
            .event(SCREEN, &unavailable())
            .command(SET)
    }

    /// Publishes 1.0 on `system.cpu` and waits to be stopped.
    fn idle_service() -> Service {
        Service::new("idle", |ctx, _commands| async move {
            ctx.publish(CPU, &cpu(1.0));
            ctx.stopped().await;
            Ok(())
        })
        .event(CPU, &cpu(0.0))
    }

    /// The kind and id of every reply and error, in order.
    fn answers(envelopes: &[Envelope]) -> Vec<(MessageType, String)> {
        envelopes
            .iter()
            .filter(|envelope| envelope.kind != MessageType::Event)
            .map(|envelope| (envelope.kind, envelope.id.clone().unwrap()))
            .collect()
    }

    fn error_message(envelope: &Envelope) -> &str {
        assert_eq!(envelope.payload["code"], "internal");
        envelope.payload["message"].as_str().unwrap()
    }

    fn error(id: &str) -> (MessageType, String) {
        (MessageType::Error, id.to_owned())
    }

    fn reply(id: &str) -> (MessageType, String) {
        (MessageType::Reply, id.to_owned())
    }

    // On real threads, through a real event loop.

    struct Main {
        broker: Broker,
        services: Services,
        client: ClientId,
        received: Vec<Envelope>,
    }

    struct Live {
        event_loop: EventLoop<'static, Main>,
        main: Main,
    }

    impl Live {
        fn spawn() -> Self {
            let event_loop: EventLoop<'static, Main> = EventLoop::try_new().unwrap();
            let (services, messages) = Services::spawn().unwrap();
            event_loop
                .handle()
                .insert_source(messages, |event, _, main: &mut Main| {
                    if let Event::Msg(message) = event {
                        main.services.apply(&mut main.broker, message);
                    }
                })
                .unwrap();
            let mut broker = Broker::new();
            let client = broker.connect();
            Self {
                event_loop,
                main: Main {
                    broker,
                    services,
                    client,
                    received: Vec::new(),
                },
            }
        }

        fn register(&mut self, service: Service) {
            self.main
                .services
                .register(&mut self.main.broker, service)
                .unwrap();
        }

        fn command(&mut self, id: &str, value: f64) {
            self.main
                .broker
                .handle(
                    self.main.client,
                    testing::command(id, SET, json!({ "value": value })),
                )
                .unwrap();
        }

        /// Runs the loop until `done`. The timeout only bounds a failing test.
        fn until(&mut self, done: impl Fn(&Main) -> bool) {
            loop {
                while let Some(out) = self.main.broker.drain_one() {
                    self.main.received.push(out.envelope);
                }
                if done(&self.main) {
                    return;
                }
                let before = std::time::Instant::now();
                let timeout = Duration::from_secs(10);
                self.event_loop
                    .dispatch(Some(timeout), &mut self.main)
                    .unwrap();
                assert!(before.elapsed() < timeout, "nothing happened");
            }
        }

        fn shutdown(self, grace: Duration) -> (bool, Broker) {
            let Main {
                mut broker,
                services,
                ..
            } = self.main;
            (services.shutdown(&mut broker, grace), broker)
        }
    }

    #[test]
    fn a_service_publishes_answers_and_stops_cleanly_on_its_thread() {
        let mut live = Live::spawn();
        let (cleaned_up, cleanup) = std_mpsc::channel();
        live.register(
            Service::new("fake", move |ctx, commands| {
                let cleaned_up = cleaned_up.clone();
                async move {
                    assert_eq!(std::thread::current().name(), Some("services"));
                    fake(ctx, commands).await?;
                    tokio::task::yield_now().await;
                    cleaned_up.send(()).unwrap();
                    Ok(())
                }
            })
            .event(SCREEN, &unavailable())
            .command(SET),
        );
        live.main
            .broker
            .subscribe(live.main.client, SCREEN)
            .unwrap();
        live.command("a", 0.7);
        live.until(|main| !answers(&main.received).is_empty());

        let payloads: Vec<&Value> = live.main.received.iter().map(|e| &e.payload).collect();
        assert_eq!(payloads[..2], [&screen(0.5), &screen(0.7)]);
        assert_eq!(answers(&live.main.received), [reply("a")]);

        let (clean, broker) = live.shutdown(Duration::from_secs(10));
        assert!(clean);
        cleanup.try_recv().unwrap();
        // Stopping isn't failing.
        assert_eq!(broker.last_value(SCREEN), Some(&screen(0.7)));
    }

    #[test]
    fn a_blocked_services_thread_does_not_hang_shutdown() {
        let mut live = Live::spawn();
        let (release, blocked) = std_mpsc::channel::<()>();
        let blocked = Mutex::new(Some(blocked));
        live.register(
            Service::new("blocker", move |ctx, _commands| {
                let blocked = blocked.lock().unwrap().take().unwrap();
                async move {
                    ctx.publish(CPU, &cpu(1.0));
                    let _ = blocked.recv();
                    Ok(())
                }
            })
            .event(CPU, &cpu(0.0)),
        );
        live.until(|main| main.broker.last_value(CPU).is_some());
        assert!(!live.shutdown(Duration::ZERO).0);
        drop(release);
    }

    /// Runs on its own thread, reading a std channel. Panics when told to set 0.
    fn threaded_service(seen: std_mpsc::Sender<String>) -> Service {
        Service::on_thread("threaded", move || {
            let (sender, receiver) = std_mpsc::channel();
            let seen = seen.clone();
            let deliver = move |message| sender.send(message).map_err(|err| err.0);
            let body = move |ctx: ServiceCtx| {
                assert_eq!(std::thread::current().name(), Some("threaded"));
                ctx.publish(SCREEN, &screen(0.5));
                for message in receiver {
                    match message {
                        ToService::Command(command) => {
                            let args: BrightnessSetArgs = command.args().unwrap();
                            assert!(args.value > 0.0, "zero");
                            ctx.reply(command, &ok_reply(args.value));
                        }
                        ToService::Watched(watched) => {
                            seen.send(format!("watched {watched}")).unwrap();
                        }
                        ToService::Stop => {
                            seen.send(String::from("stop")).unwrap();
                            return Ok(());
                        }
                    }
                }
                Err("channel closed".into())
            };
            (deliver, body)
        })
        .event(SCREEN, &unavailable())
        .command(SET)
        .restart(Backoff::new(Duration::ZERO, GRACE, 1))
    }

    #[test]
    fn a_service_on_its_own_thread_gets_the_same_treatment() {
        let mut live = Live::spawn();
        let (seen_tx, seen) = std_mpsc::channel();
        live.main
            .broker
            .subscribe(live.main.client, SCREEN)
            .unwrap();
        live.register(threaded_service(seen_tx));
        live.command("a", 0.7);
        live.command("crash", 0.0);
        live.command("queued", 0.7);
        live.until(|main| answers(&main.received).len() == 3);
        assert_eq!(
            answers(&live.main.received),
            [reply("a"), error("crash"), error("queued")]
        );

        // The second run publishes again after the unavailable payload.
        live.until(|main| {
            main.received
                .last()
                .is_some_and(|e| e.payload == screen(0.5))
                && main.received.iter().any(|e| e.payload == unavailable())
        });
        live.command("b", 0.7);
        live.until(|main| answers(&main.received).len() == 4);
        assert_eq!(answers(&live.main.received)[3], reply("b"));

        assert!(live.shutdown(Duration::from_secs(10)).0);
        let seen: Vec<String> = seen.try_iter().collect();
        assert_eq!(seen, ["watched true", "watched true", "stop"]);
    }

    #[test]
    fn the_pipewire_channel_fits_the_delivery_seam() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::on_thread("audio", || {
                    let (sender, receiver) = pipewire::channel::channel::<ToService>();
                    (
                        move |message| sender.send(message),
                        move |_ctx| {
                            drop(receiver);
                            Ok(())
                        },
                    )
                })
                .command(SET),
            );
        });
    }

    // On one thread with paused time.

    #[test]
    fn a_failure_publishes_nothing_on_ephemeral_channels() {
        testing::run(async |mut h: Harness| {
            const CLOSED: &str = "notifications.closed";
            let closed = json!({ "id": 7, "reason": "expired" });
            let event = closed.clone();
            h.subscribe(CLOSED);
            h.subscribe(SCREEN);
            h.register(
                Service::new("new", move |ctx, _commands| {
                    ctx.publish(CLOSED, &event);
                    async { Err("backend lost".into()) }
                })
                .ephemeral(CLOSED)
                .event(SCREEN, &unavailable()),
            );
            h.settle().await;
            let payloads: Vec<Value> = h.received().into_iter().map(|e| e.payload).collect();
            assert_eq!(payloads, [closed, unavailable()]);
        });
    }

    #[test]
    fn a_panic_marks_channels_unavailable_and_spares_the_others() {
        testing::run(async |mut h: Harness| {
            h.register(fake_service());
            h.register(idle_service());
            h.subscribe(SCREEN);
            h.settle().await;
            h.received();

            h.command("crash", SET, json!({ "value": 0.13 }));
            h.command("queued", SET, json!({ "value": 0.2 }));
            h.settle().await;
            let received = h.received();
            // Errors first, then the unavailable payload.
            assert_eq!(answers(&received[..2]), [error("crash"), error("queued")]);
            assert_eq!(received[2].payload, unavailable());
            assert_eq!(received.len(), 3);

            // It has no restart, so it stays down and fails commands at once.
            h.command("late", SET, json!({ "value": 0.2 }));
            let received = h.received();
            assert_eq!(answers(&received), [error("late")]);
            assert_eq!(error_message(&received[0]), "service 'fake' is not running");
            h.settle().await;
            assert_eq!(h.received(), []);

            assert_eq!(h.broker.last_value(CPU), Some(&json!({ "percent": 1.0 })));
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn panics_before_the_first_await_and_errors_count_as_failures() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::new("early", |_ctx, _commands| {
                    if true {
                        panic!("early");
                    }
                    async { Ok(()) }
                })
                .event(CPU, &cpu(0.0)),
            );
            h.register(
                Service::new("error", |_ctx, _commands| async {
                    Err("no backend".into())
                })
                .event(SCREEN, &unavailable())
                .command(SET),
            );
            h.command("held", SET, json!({ "value": 0.2 }));
            h.settle().await;
            assert_eq!(h.broker.last_value(CPU), Some(&json!({ "percent": 0.0 })));
            assert_eq!(h.broker.last_value(SCREEN), Some(&unavailable()));
            assert_eq!(answers(&h.received()), [error("held")]);
        });
    }

    #[test]
    fn a_finished_service_keeps_its_values_and_fails_commands() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::new("once", |ctx, _commands| async move {
                    ctx.publish(SCREEN, &screen(0.5));
                    Ok(())
                })
                .event(SCREEN, &unavailable())
                .command(SET)
                .restart(Backoff::default()),
            );
            h.settle().await;
            h.advance(Duration::from_secs(60)).await;
            assert_eq!(h.broker.last_value(SCREEN), Some(&screen(0.5)));
            h.command("a", SET, json!({ "value": 0.2 }));
            assert_eq!(answers(&h.received()), [error("a")]);
        });
    }

    #[test]
    fn what_a_dead_run_still_sends_is_ignored() {
        testing::run(async |mut h: Harness| {
            let release = Arc::new(Notify::new());
            let released = Arc::clone(&release);
            h.register(
                Service::new("leaky", move |ctx, mut commands| {
                    let released = Arc::clone(&released);
                    async move {
                        let command = commands.recv().await.unwrap();
                        ctx.publish(SCREEN, &screen(0.4));
                        tokio::task::spawn_local(async move {
                            released.notified().await;
                            ctx.publish(SCREEN, &screen(0.9));
                            ctx.reply(command, &ok_reply(0.9));
                        });
                        panic!("leaving a task behind");
                    }
                })
                .event(SCREEN, &unavailable())
                .command(SET),
            );
            h.subscribe(SCREEN);
            h.command("a", SET, json!({ "value": 0.2 }));
            h.settle().await;
            let received = h.received();
            assert_eq!(received[0].payload, screen(0.4));
            assert_eq!(answers(&received), [error("a")]);
            assert_eq!(error_message(&received[1]), "service 'leaky' failed");
            assert_eq!(received[2].payload, unavailable());

            release.notify_one();
            h.settle().await;
            assert_eq!(h.received(), []);
            assert_eq!(h.broker.last_value(SCREEN), Some(&unavailable()));
        });
    }

    #[test]
    fn a_dropped_command_is_failed_once() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::new("rude", |_ctx, mut commands| async move {
                    while let Some(command) = commands.recv().await {
                        drop(command);
                    }
                    Ok(())
                })
                .command(SET),
            );
            h.command("a", SET, json!({ "value": 0.2 }));
            h.settle().await;
            let received = h.received();
            assert_eq!(answers(&received), [error("a")]);
            assert_eq!(
                error_message(&received[0]),
                "'brightness.set' was dropped without an answer"
            );
        });
    }

    #[test]
    fn a_service_cannot_publish_what_it_did_not_declare() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::new("wrong", |ctx, _commands| async move {
                    ctx.publish(CPU, &cpu(1.0));
                    ctx.publish(SCREEN, &json!({ "value": "no" }));
                    ctx.stopped().await;
                    Ok(())
                })
                .event(SCREEN, &unavailable()),
            );
            h.settle().await;
            assert_eq!(h.broker.last_value(CPU), None);
            assert_eq!(h.broker.last_value(SCREEN), None);
        });
    }

    #[test]
    fn bad_declarations_fail_at_registration() {
        testing::run(async |mut h: Harness| {
            let base = || Service::new("new", |_ctx, _commands| async { Ok(()) });
            h.register(fake_service());
            for (service, expected) in [
                (base().event("system.nope", &json!({})), "unknown event"),
                (
                    base().event("brightness.*", &unavailable()),
                    "unknown event",
                ),
                (base().event(CPU, &json!({})), "invalid payload"),
                (base().event(SET, &json!({})), "not an event"),
                (base().event(SCREEN, &unavailable()), "already declared"),
                (base().ephemeral("brightness.keyboard"), "not an ephemeral"),
                (base().ephemeral("notifications.nope"), "not an ephemeral"),
                (
                    base().event("notifications.closed", &json!({ "id": 0, "reason": "" })),
                    "is ephemeral",
                ),
                (
                    base().event(CPU, &cpu(0.0)).event(CPU, &cpu(0.0)),
                    "already declared",
                ),
                (base().command(SCREEN), "not a command"),
                (base().command(SET), "already declared"),
                (Service::new("fake", fake), "name is already taken"),
            ] {
                let err = h.services.register(&mut h.broker, service).unwrap_err();
                assert!(err.message.contains(expected), "{err}");
            }
            // Nothing was kept from the rejected ones.
            h.register(idle_service());
        });
    }

    /// Two channels; publishes on `system.cpu` once a second while either is watched.
    fn polling_service(polls: Arc<AtomicU32>) -> Service {
        Service::new("polling", move |ctx, mut commands| {
            let polls = Arc::clone(&polls);
            async move {
                loop {
                    tokio::select! {
                        watched = ctx.on_first_subscriber() => watched?,
                        Some(_) = commands.recv() => panic!("told to"),
                    }
                    let mut tick = tokio::time::interval(Duration::from_secs(1));
                    loop {
                        tokio::select! {
                            unwatched = ctx.on_last_unsubscriber() => {
                                unwatched?;
                                break;
                            }
                            Some(_) = commands.recv() => panic!("told to"),
                            _ = tick.tick() => {
                                polls.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
        })
        .event(CPU, &cpu(0.0))
        .event(SCREEN, &unavailable())
        .command(SET)
        .restart(Backoff::new(Duration::from_secs(4), GRACE * 60, 3))
    }

    #[test]
    fn polls_only_while_any_of_its_channels_is_watched() {
        testing::run(async |mut h: Harness| {
            let polls = Arc::new(AtomicU32::new(0));
            let count = || polls.load(Ordering::Relaxed);
            h.register(polling_service(Arc::clone(&polls)));
            h.settle().await;
            h.advance(Duration::from_secs(5)).await;
            assert_eq!(count(), 0);

            h.subscribe(CPU);
            h.settle().await;
            assert_eq!(count(), 1);
            h.subscribe(SCREEN);
            h.unsubscribe(CPU);
            h.advance(Duration::from_secs(1)).await;
            assert_eq!(count(), 2);

            h.unsubscribe(SCREEN);
            h.settle().await;
            h.advance(Duration::from_secs(5)).await;
            assert_eq!(count(), 2);
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn a_service_can_need_all_of_some_channels() {
        testing::run(async |mut h: Harness| {
            let polls = Arc::new(AtomicU32::new(0));
            let count = || polls.load(Ordering::Relaxed);
            h.register(polling_service(Arc::clone(&polls)).watched_when_all(&[CPU, SCREEN]));
            h.subscribe(CPU);
            h.settle().await;
            h.advance(Duration::from_secs(5)).await;
            assert_eq!(count(), 0);

            h.subscribe(SCREEN);
            h.settle().await;
            assert_eq!(count(), 1);
            h.unsubscribe(CPU);
            h.settle().await;
            h.advance(Duration::from_secs(5)).await;
            assert_eq!(count(), 1);
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn subscribers_from_before_registration_are_seen_once() {
        testing::run(async |mut h: Harness| {
            let polls = Arc::new(AtomicU32::new(0));
            // One transition already drained, the other still queued in the broker.
            h.subscribe(SCREEN);
            h.broker.subscribe(h.client, CPU).unwrap();
            h.register(polling_service(Arc::clone(&polls)));
            h.settle().await;
            assert_eq!(polls.load(Ordering::Relaxed), 1);

            // Had one been counted twice, the service would still poll.
            h.unsubscribe(SCREEN);
            h.unsubscribe(CPU);
            h.settle().await;
            h.advance(Duration::from_secs(5)).await;
            assert_eq!(polls.load(Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn a_restarted_service_learns_who_watches_it_now() {
        testing::run(async |mut h: Harness| {
            let polls = Arc::new(AtomicU32::new(0));
            let count = || polls.load(Ordering::Relaxed);
            h.register(polling_service(Arc::clone(&polls)));
            h.subscribe(CPU);
            h.settle().await;
            assert_eq!(count(), 1);

            // Still subscribed when it comes back.
            h.command("a", SET, json!({ "value": 0.2 }));
            h.settle().await;
            h.command("down", SET, json!({ "value": 0.2 }));
            assert_eq!(answers(&h.received()), [error("a"), error("down")]);
            h.advance(Duration::from_millis(3999)).await;
            assert_eq!(count(), 1);
            h.advance(Duration::from_millis(1)).await;
            assert_eq!(count(), 2);

            // Unsubscribed while it was down.
            h.command("b", SET, json!({ "value": 0.2 }));
            h.settle().await;
            h.unsubscribe(CPU);
            h.advance(Duration::from_secs(8)).await;
            h.advance(Duration::from_secs(5)).await;
            assert_eq!(count(), 2);

            // Running again: a new subscriber reaches it.
            h.subscribe(SCREEN);
            h.settle().await;
            assert_eq!(count(), 3);
        });
    }

    #[test]
    fn shutdown_fails_pending_commands_and_drops_services_that_ignore_it() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::new("stubborn", |_ctx, mut commands| async move {
                    let _command = commands.recv().await;
                    std::future::pending().await
                })
                .command(SET),
            );
            h.register(idle_service());
            h.settle().await;
            h.command("held", SET, json!({ "value": 0.2 }));
            h.settle().await;
            h.command("queued", SET, json!({ "value": 0.2 }));

            let started = Instant::now();
            let client = h.client;
            let (clean, mut broker) = h.stop(GRACE).await;
            assert!(!clean);
            assert_eq!(started.elapsed(), GRACE);

            broker
                .handle(
                    client,
                    testing::command("late", SET, json!({ "value": 0.2 })),
                )
                .unwrap();
            let received: Vec<Envelope> = std::iter::from_fn(|| broker.drain_one())
                .map(|out| out.envelope)
                .collect();
            assert_eq!(
                answers(&received),
                [error("held"), error("queued"), error("late")]
            );
            // Stopping isn't failing.
            assert_eq!(broker.last_value(CPU), Some(&json!({ "percent": 1.0 })));
        });
    }

    #[test]
    fn shutdown_does_not_wait_for_a_restart() {
        testing::run(async |mut h: Harness| {
            h.register(
                Service::new("failing", |_ctx, _commands| async { Err("no".into()) })
                    .restart(Backoff::default()),
            );
            h.settle().await;
            let started = Instant::now();
            assert!(h.stop(GRACE).await.0);
            assert_eq!(started.elapsed(), Duration::ZERO);
        });
    }

    #[test]
    fn restarts_back_off_reset_after_a_long_run_and_give_up() {
        testing::run(async |mut h: Harness| {
            let starts = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&starts);
            let begun = Instant::now();
            h.register(
                Service::new("flaky", move |_ctx, _commands| {
                    let run = {
                        let mut log = log.lock().unwrap();
                        log.push(begun.elapsed().as_secs());
                        log.len()
                    };
                    async move {
                        // The third run is long enough to count as healthy.
                        if run == 3 {
                            tokio::time::sleep(Duration::from_secs(30)).await;
                        }
                        Err("flaky".into())
                    }
                })
                .restart(Backoff::new(
                    Duration::from_secs(1),
                    Duration::from_secs(4),
                    3,
                )),
            );
            for _ in 0..90 {
                h.settle().await;
                h.advance(Duration::from_secs(1)).await;
            }
            // 1 s, 2 s, then a 30 s run and the delays start over: 1 s, 2 s, 4 s.
            assert_eq!(*starts.lock().unwrap(), [0, 1, 3, 34, 36, 40]);
        });
    }

    #[test]
    fn a_service_that_always_fails_reaches_the_limit_without_delays() {
        testing::run(async |mut h: Harness| {
            let starts = Arc::new(AtomicU32::new(0));
            let count = Arc::clone(&starts);
            h.register(
                Service::new("broken", move |_ctx, _commands| {
                    count.fetch_add(1, Ordering::Relaxed);
                    async { Err("broken".into()) }
                })
                .restart(Backoff::new(Duration::ZERO, Duration::ZERO, 3)),
            );
            for _ in 0..20 {
                h.advance(Duration::from_millis(10)).await;
            }
            assert_eq!(starts.load(Ordering::Relaxed), 4);
        });
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_backoff_wait_goes_on_where_it_was() {
        let mut backoff = Backoff::new(Duration::from_secs(4), Duration::from_secs(8), 2);
        let started = Instant::now();
        for _ in 0..3 {
            let wait = tokio::time::timeout(Duration::from_secs(1), backoff.wait());
            assert!(wait.await.is_err());
        }
        assert!(backoff.wait().await);
        assert_eq!(started.elapsed(), Duration::from_secs(4));
        assert!(backoff.wait().await);
        assert_eq!(started.elapsed(), Duration::from_secs(12));
        assert!(!backoff.wait().await);
    }

    #[test]
    fn every_restart_is_announced_even_if_its_factory_panics() {
        testing::run(async |mut h: Harness| {
            let once = || Backoff::new(Duration::ZERO, Duration::ZERO, 1);
            h.register(
                Service::new("task", |_ctx, _commands| {
                    if true {
                        panic!("factory");
                    }
                    async { Ok(()) }
                })
                .restart(once()),
            );
            h.register(
                Service::on_thread("thread", || {
                    if true {
                        panic!("connect");
                    }
                    (|_message| Ok(()), |_ctx| Ok(()))
                })
                .restart(once()),
            );
            h.settle().await;
            h.advance(Duration::from_millis(10)).await;
            for slot in &h.services.slots {
                let slot = slot.borrow();
                assert_eq!(slot.origin.run, 2, "{}", slot.name);
                assert!(matches!(slot.link, super::Link::Down));
            }
        });
    }

    #[test]
    fn unanswered_commands_are_bounded_and_released_by_answers() {
        testing::run(async |mut h: Harness| {
            let answer = Arc::new(Notify::new());
            let go = Arc::clone(&answer);
            h.register(
                Service::new("slow", move |ctx, mut commands| {
                    let go = Arc::clone(&go);
                    async move {
                        loop {
                            go.notified().await;
                            let Some(command) = commands.recv().await else {
                                return Ok(());
                            };
                            ctx.reply(command, &ok_reply(0.2));
                        }
                    }
                })
                .command(SET),
            );
            let args = || json!({ "value": 0.2 });
            // Half before it started, half after.
            for i in 0..super::MAX_PENDING {
                if i == super::MAX_PENDING / 2 {
                    assert_eq!(h.received(), []);
                    h.settle().await;
                }
                h.command(&format!("c{i}"), SET, args());
            }
            assert_eq!(h.received(), []);
            h.command("over", SET, args());
            let received = h.received();
            assert_eq!(answers(&received), [error("over")]);
            assert_eq!(
                error_message(&received[0]),
                "service 'slow' has too many unanswered commands"
            );

            answer.notify_one();
            h.settle().await;
            assert_eq!(answers(&h.received()), [reply("c0")]);
            h.command("fits", SET, args());
            assert_eq!(h.received(), []);
            h.command("over again", SET, args());
            assert_eq!(answers(&h.received()), [error("over again")]);
        });
    }

    #[test]
    fn commands_held_before_the_start_are_bounded_too() {
        testing::run(async |mut h: Harness| {
            h.register(fake_service());
            for i in 0..=super::MAX_PENDING {
                h.command(&format!("c{i}"), SET, json!({ "value": 0.2 }));
            }
            assert_eq!(answers(&h.received()), [error("c256")]);
        });
    }

    #[test]
    fn a_slow_receiver_does_not_block_the_main_thread() {
        let mut live = Live::spawn();
        let (entered_tx, entered) = std_mpsc::channel();
        let (release, released) = std_mpsc::channel::<()>();
        let released = Mutex::new(Some(released));
        live.register(
            Service::on_thread("slow", move || {
                let (sender, receiver) = std_mpsc::channel();
                let (entered, released) = (entered_tx.clone(), released.lock().unwrap().take());
                let mut released = released;
                let deliver = move |message| {
                    if let Some(released) = released.take() {
                        entered
                            .send(std::thread::current().name().map(str::to_owned))
                            .unwrap();
                        let _ = released.recv();
                    }
                    sender.send(message).map_err(|err| err.0)
                };
                let body = move |ctx: ServiceCtx| {
                    ctx.publish(SCREEN, &screen(0.5));
                    for message in receiver {
                        match message {
                            ToService::Command(command) => ctx.reply(command, &ok_reply(0.2)),
                            ToService::Watched(_) => {}
                            ToService::Stop => break,
                        }
                    }
                    Ok(())
                };
                (deliver, body)
            })
            .event(SCREEN, &unavailable())
            .command(SET),
        );
        live.until(|main| main.broker.last_value(SCREEN).is_some());
        live.command("a", 0.2);
        // Delivery is stuck on the services thread...
        assert_eq!(entered.recv().unwrap().as_deref(), Some("services"));
        // ...and the main thread still gets here, with the order kept.
        live.command("b", 0.2);
        live.command("c", 0.2);
        release.send(()).unwrap();
        live.until(|main| answers(&main.received).len() == 3);
        assert_eq!(
            answers(&live.main.received),
            [reply("a"), reply("b"), reply("c")]
        );
        assert!(live.shutdown(Duration::from_secs(10)).0);
    }

    #[test]
    fn a_panic_while_delivering_fails_the_run_and_waits_for_its_thread() {
        let mut live = Live::spawn();
        let running = Arc::new(AtomicU32::new(0));
        let (stop_seen, stops) = std_mpsc::channel();
        let (finish, may_finish) = std_mpsc::channel::<()>();
        let may_finish = Arc::new(Mutex::new(may_finish));
        live.register(
            Service::on_thread("audio", move || {
                let (wake, woken) = std_mpsc::channel::<()>();
                let running = Arc::clone(&running);
                let stop_seen = stop_seen.clone();
                let may_finish = Arc::clone(&may_finish);
                // Keeps the channel open, so that only `is_stopped` ends the loop.
                let keep_open = wake.clone();
                let deliver = move |message| match message {
                    ToService::Command(_) => panic!("deliver"),
                    ToService::Watched(_) => Ok(()),
                    // Refused, so that only `is_stopped` tells the body.
                    ToService::Stop => {
                        wake.send(()).unwrap();
                        Err(ToService::Stop)
                    }
                };
                let body = move |ctx: ServiceCtx| {
                    assert_eq!(running.fetch_add(1, Ordering::SeqCst), 0, "two at once");
                    assert!(!ctx.is_stopped());
                    ctx.publish(SCREEN, &screen(0.5));
                    for () in woken {
                        if ctx.is_stopped() {
                            break;
                        }
                    }
                    drop(keep_open);
                    may_finish.lock().unwrap().recv().unwrap();
                    ctx.publish(SCREEN, &screen(0.9));
                    running.fetch_sub(1, Ordering::SeqCst);
                    stop_seen.send(()).unwrap();
                    Ok(())
                };
                (deliver, body)
            })
            .event(SCREEN, &unavailable())
            .command(SET)
            .restart(Backoff::new(Duration::ZERO, Duration::ZERO, 1)),
        );
        live.main
            .broker
            .subscribe(live.main.client, SCREEN)
            .unwrap();
        live.until(|main| main.broker.last_value(SCREEN).is_some());
        live.command("a", 0.2);
        let events = |main: &Main| -> Vec<Value> {
            main.received
                .iter()
                .filter(|envelope| envelope.kind == MessageType::Event)
                .map(|envelope| envelope.payload.clone())
                .collect()
        };
        // Unavailable at once, although the old body is still there.
        live.until(|main| events(main).len() == 2);
        // A chance for a second run to start too early, which the body would notice.
        let begun = std::time::Instant::now();
        while begun.elapsed() < Duration::from_millis(50) {
            live.event_loop
                .dispatch(Some(Duration::from_millis(10)), &mut live.main)
                .unwrap();
        }
        finish.send(()).unwrap();
        live.until(|main| events(main).len() == 3);
        assert_eq!(answers(&live.main.received), [error("a")]);
        assert_eq!(
            events(&live.main),
            [screen(0.5), unavailable(), screen(0.5)]
        );
        // The second run is stopped by shutdown, again only through `is_stopped`.
        finish.send(()).unwrap();
        assert!(live.shutdown(Duration::from_secs(10)).0);
        assert_eq!(stops.try_iter().count(), 2);
    }

    /// Nothing wakes the body but its channel closing.
    #[test]
    fn a_lost_stop_message_still_ends_a_loop_that_waits_on_its_channel() {
        let mut live = Live::spawn();
        live.register(
            Service::on_thread("audio", || {
                let (sender, receiver) = std_mpsc::channel();
                let deliver = move |message| match message {
                    ToService::Stop => Err(ToService::Stop),
                    other => sender.send(other).map_err(|err| err.0),
                };
                let body = move |ctx: ServiceCtx| {
                    ctx.publish(SCREEN, &screen(0.5));
                    for _ in receiver {}
                    Ok(())
                };
                (deliver, body)
            })
            .event(SCREEN, &unavailable()),
        );
        live.until(|main| main.broker.last_value(SCREEN).is_some());
        assert!(live.shutdown(Duration::from_secs(10)).0);
    }

    #[test]
    fn a_service_that_refuses_to_hear_it_is_watched_restarts() {
        let mut live = Live::spawn();
        live.main
            .broker
            .subscribe(live.main.client, SCREEN)
            .unwrap();
        let mut runs = 0;
        live.register(
            Service::on_thread("audio", move || {
                runs += 1;
                let refuses = runs == 1;
                let (sender, receiver) = std_mpsc::channel();
                let deliver = move |message| match message {
                    ToService::Watched(_) if refuses => Err(message),
                    other => sender.send(other).map_err(|err| err.0),
                };
                let body = move |ctx: ServiceCtx| {
                    for message in receiver {
                        match message {
                            ToService::Watched(true) => ctx.publish(SCREEN, &screen(0.5)),
                            ToService::Stop => break,
                            _ => {}
                        }
                    }
                    Ok(())
                };
                (deliver, body)
            })
            .event(SCREEN, &unavailable())
            .restart(Backoff::new(Duration::ZERO, Duration::ZERO, 1)),
        );
        let available = serde_json::to_value(screen(0.5)).unwrap();
        live.until(|main| main.broker.last_value(SCREEN) == Some(&available));
        assert!(live.shutdown(Duration::from_secs(10)).0);
    }

    #[test]
    fn a_blocking_thread_local_destructor_does_not_hang_shutdown() {
        struct Blocks(std_mpsc::Receiver<()>, std_mpsc::Sender<()>);
        impl Drop for Blocks {
            fn drop(&mut self) {
                // The timeout only bounds a failing test.
                let _ = self.0.recv_timeout(Duration::from_secs(5));
                let _ = self.1.send(());
            }
        }
        thread_local!(static BLOCKS: RefCell<Option<Blocks>> = const { RefCell::new(None) });

        let mut live = Live::spawn();
        let (release, released) = std_mpsc::channel();
        let (dropped_tx, dropped) = std_mpsc::channel();
        let blocks = Mutex::new(Some(Blocks(released, dropped_tx)));
        live.register(
            Service::new("local", move |ctx, _commands| {
                BLOCKS.set(blocks.lock().unwrap().take());
                async move {
                    ctx.publish(CPU, &cpu(1.0));
                    ctx.stopped().await;
                    Ok(())
                }
            })
            .event(CPU, &cpu(0.0)),
        );
        live.until(|main| main.broker.last_value(CPU).is_some());
        assert!(live.shutdown(Duration::from_secs(10)).0);
        assert!(dropped.try_recv().is_err(), "shutdown waited for it");
        release.send(()).unwrap();
        dropped.recv().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn backoff_doubles_up_to_its_limit() {
        let mut backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(3), 5);
        let mut waited = Vec::new();
        loop {
            let started = Instant::now();
            if !backoff.wait().await {
                assert_eq!(started.elapsed(), Duration::ZERO);
                break;
            }
            waited.push(started.elapsed().as_millis());
        }
        assert_eq!(waited, [500, 1000, 2000, 3000, 3000]);

        backoff.reset();
        assert_eq!(backoff.next_delay(), Some(Duration::from_millis(500)));

        let mut endless = Backoff::new(Duration::from_secs(1), Duration::from_secs(9), u32::MAX);
        let last = (0..100).map(|_| endless.next_delay()).last();
        assert_eq!(last, Some(Some(Duration::from_secs(9))));
    }
}
