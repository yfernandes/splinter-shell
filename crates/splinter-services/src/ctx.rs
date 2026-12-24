//! What a service holds: its [`ServiceCtx`], its [`Commands`] and the messages behind them.
//!
//! Nothing here needs a tokio runtime. A service on its own thread gets the same [`ServiceCtx`]
//! and receives [`ToService`] through whatever channel its loop reads; see
//! [`Service::on_thread`](crate::runtime::Service::on_thread).

use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use calloop::channel::Sender;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use splinter_ipc::broker::RequestId;
use splinter_ipc::secret::wipe_value;
use splinter_ipc::{ErrorCode, ErrorPayload, schema};
use tokio::sync::{mpsc, watch};

/// How a service ends. `Err` counts as a failure, exactly like a panic, unless the service was
/// asked to stop.
pub type ServiceResult = Result<(), Box<dyn Error + Send + Sync>>;

/// The service was asked to stop. Return it with `?`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped;

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("service asked to stop")
    }
}

impl Error for Stopped {}

/// The main thread's end of a run's queue. Sending never blocks.
pub(crate) enum Inbox {
    /// Read by the service itself, through [`Commands`].
    Task(mpsc::UnboundedSender<Command>),
    /// Read by the supervisor, which passes each message on to the service's own thread.
    Thread(mpsc::UnboundedSender<ToService>),
}

impl Inbox {
    /// Queues a command. Returns `false` if the run can no longer take one.
    pub(crate) fn command(&self, command: Command) -> bool {
        match self {
            Self::Task(queue) => queue.send(command).is_ok(),
            Self::Thread(queue) => queue.send(ToService::Command(command)).is_ok(),
        }
    }

    /// Queues a change of the watched state. A task sees it through its [`ServiceCtx`].
    pub(crate) fn watched(&self, watched: bool) {
        if let Self::Thread(queue) = self {
            // Fails when the run is ending; the next one gets the state when it starts.
            let _ = queue.send(ToService::Watched(watched));
        }
    }
}

/// A message from the services to the main thread.
///
/// Opaque: pass it to [`Services::apply`](crate::runtime::Services::apply).
pub struct ServiceMessage {
    pub(crate) origin: Arc<Origin>,
    pub(crate) kind: MessageKind,
}

pub(crate) enum MessageKind {
    /// A run is about to start. Sent before any service code runs, so it comes first.
    Started(Inbox),
    Publish(String, Value),
    Reply(RequestId, Result<Value, ErrorPayload>),
    /// The run ended. `failed` is false when the service returned `Ok`.
    Ended {
        failed: bool,
    },
}

impl fmt::Debug for ServiceMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.kind {
            MessageKind::Started(_) => "started",
            MessageKind::Publish(..) => "publish",
            MessageKind::Reply(..) => "reply",
            MessageKind::Ended { .. } => "ended",
        };
        f.debug_struct("ServiceMessage")
            .field("service", &self.origin.service)
            .field("run", &self.origin.run)
            .field("kind", &kind)
            .finish()
    }
}

/// One run of one service, and the way back to the main thread.
///
/// Every message carries it, so the main thread can drop what a dead run still sends. Shared
/// through an `Arc` because dropping a calloop `Sender` wakes the main loop.
pub(crate) struct Origin {
    pub(crate) service: usize,
    pub(crate) run: u64,
    pub(crate) out: Sender<ServiceMessage>,
    /// Set when the run is over, for whatever it left behind.
    pub(crate) over: AtomicBool,
}

impl Origin {
    pub(crate) fn new(service: usize, run: u64, out: Sender<ServiceMessage>) -> Arc<Self> {
        Arc::new(Self {
            service,
            run,
            out,
            over: AtomicBool::new(false),
        })
    }

    pub(crate) fn send(self: &Arc<Self>, kind: MessageKind) {
        // Fails only once the main loop is gone, and then nobody is left to tell.
        let _ = self.out.send(ServiceMessage {
            origin: Arc::clone(self),
            kind,
        });
    }
}

/// A service's handle to the bus. Cheap to clone and usable from any thread.
///
/// It belongs to one run of the service: once that run has failed, whatever a leftover clone
/// sends is ignored.
///
/// The subscriber methods report the current **state**, not a queue of edges. A service that
/// starts, or restarts, while its channels are watched sees that at once, and a quick
/// unsubscribe and resubscribe may go unnoticed.
#[derive(Clone)]
pub struct ServiceCtx {
    origin: Arc<Origin>,
    /// Whether any of the service's channels is watched, or all that it needs: see
    /// [`Service::watched_when_all`](crate::runtime::Service::watched_when_all). The sender being
    /// gone means stop.
    watched: watch::Receiver<bool>,
}

impl ServiceCtx {
    pub(crate) fn new(origin: Arc<Origin>, watched: watch::Receiver<bool>) -> Self {
        Self { origin, watched }
    }

    /// Publishes a whole snapshot on one of the service's declared event channels.
    ///
    /// Publish only when the value changed. An undeclared channel or a payload that doesn't fit
    /// the schema is logged and dropped.
    pub fn publish<T: Serialize + ?Sized>(&self, channel: &str, payload: &T) {
        match serde_json::to_value(payload) {
            Ok(value) => self
                .origin
                .send(MessageKind::Publish(channel.to_owned(), value)),
            Err(err) => tracing::error!("serializing an event for '{channel}': {err}"),
        }
    }

    /// Answers `command` with its reply payload.
    ///
    /// An action that didn't work is still a reply, with `ok: false`; see [`fail`](Self::fail).
    pub fn reply<T: Serialize + ?Sized>(&self, command: Command, payload: &T) {
        let result = serde_json::to_value(payload).map_err(|err| internal(err.to_string()));
        command.answer(result);
    }

    /// Answers `command` with a bus error, for a command that couldn't be processed at all.
    pub fn fail(&self, command: Command, error: ErrorPayload) {
        command.answer(Err(error));
    }

    /// Waits until at least one of the service's channels is watched.
    pub async fn on_first_subscriber(&self) -> Result<(), Stopped> {
        self.wait_watched(true).await
    }

    /// Waits until none of the service's channels is watched.
    pub async fn on_last_unsubscriber(&self) -> Result<(), Stopped> {
        self.wait_watched(false).await
    }

    /// Waits until the service is asked to stop.
    pub async fn stopped(&self) {
        stopped(&mut self.watched.clone()).await;
    }

    /// Returns whether the service was asked to stop, or this run of it is already over.
    ///
    /// For a loop on its own thread, as a second way to notice [`ToService::Stop`] in case the
    /// loop's channel fails. Check it whenever the loop wakes up anyway; don't wake up for it.
    pub fn is_stopped(&self) -> bool {
        self.origin.over.load(Ordering::Acquire) || self.watched.has_changed().is_err()
    }

    /// The watched state as something to follow. Unlike the methods above, it also tells when the
    /// channels were left and watched again before the service looked.
    pub fn follow_watched(&self) -> Watched {
        Watched(self.watched.clone())
    }

    async fn wait_watched(&self, wanted: bool) -> Result<(), Stopped> {
        let mut watched = self.watched.clone();
        // `wait_for` accepts a matching value even when the sender is gone.
        if self.is_stopped() {
            return Err(Stopped);
        }
        match watched.wait_for(|now| *now == wanted).await {
            Ok(_) => Ok(()),
            Err(_) => Err(Stopped),
        }
    }
}

/// See [`ServiceCtx::follow_watched`].
pub struct Watched(watch::Receiver<bool>);

impl Watched {
    /// Whether any of the service's channels is watched now.
    pub fn now(&self) -> bool {
        *self.0.borrow()
    }

    /// Like [`now`](Self::now), and [`changed`](Self::changed) only tells what comes after.
    pub fn catch_up(&mut self) -> bool {
        *self.0.borrow_and_update()
    }

    /// Waits for a change and returns the state after it. `true` twice in a row means that there was a
    /// moment without a subscriber in between. Cancel safe.
    pub async fn changed(&mut self) -> Result<bool, Stopped> {
        self.0.changed().await.map_err(|_| Stopped)?;
        Ok(*self.0.borrow_and_update())
    }
}

pub(crate) async fn stopped(watched: &mut watch::Receiver<bool>) {
    while watched.changed().await.is_ok() {}
}

/// Commands addressed to a service on the services thread, in the order they were sent.
pub struct Commands {
    queue: mpsc::UnboundedReceiver<Command>,
    watched: watch::Receiver<bool>,
}

impl Commands {
    pub(crate) fn new(
        queue: mpsc::UnboundedReceiver<Command>,
        watched: watch::Receiver<bool>,
    ) -> Self {
        Self { queue, watched }
    }

    /// Returns the next command, or `None` once the service is asked to stop.
    ///
    /// Each command gets at most one answer, but stopping isn't atomic with this queue: the main
    /// thread fails the unanswered commands and then gives the stop signal. A call that sees the
    /// signal returns `None` even if commands are queued. A command returned just before that may
    /// still be carried out although its caller was told that it failed; the late answer is
    /// ignored.
    ///
    /// Safe to use in `tokio::select!`.
    pub async fn recv(&mut self) -> Option<Command> {
        tokio::select! {
            biased;
            () = stopped(&mut self.watched) => None,
            command = self.queue.recv() => command,
        }
    }
}

/// A command waiting for its answer.
///
/// Answer it with [`ServiceCtx::reply`] or [`ServiceCtx::fail`], which consume it. Dropping it
/// unanswered fails it, so the caller never waits for its timeout.
pub struct Command {
    channel: String,
    args: Value,
    /// Whether `args` hold a password or the like: never shown, wiped on drop.
    secret: bool,
    request: RequestId,
    /// `None` once answered.
    origin: Option<Arc<Origin>>,
}

impl Command {
    pub(crate) fn new(
        channel: &str,
        args: &Value,
        request: RequestId,
        origin: Arc<Origin>,
    ) -> Self {
        Self {
            channel: channel.to_owned(),
            args: args.clone(),
            secret: schema::is_secret_command(channel),
            request,
            origin: Some(origin),
        }
    }

    /// The command channel, for example `brightness.set`.
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// Decodes the arguments. The broker has already checked them against the schema, so this
    /// fails only when `T` isn't the command's argument type.
    pub fn args<T: DeserializeOwned>(&self) -> Result<T, ErrorPayload> {
        T::deserialize(&self.args).map_err(|err| ErrorPayload {
            code: ErrorCode::InvalidPayload,
            // serde quotes the value it rejects.
            message: if self.secret {
                format!("arguments of '{}' rejected", self.channel)
            } else {
                format!("arguments of '{}': {err}", self.channel)
            },
        })
    }

    pub(crate) fn answer(mut self, result: Result<Value, ErrorPayload>) {
        if let Some(origin) = self.origin.take() {
            origin.send(MessageKind::Reply(self.request, result));
        }
    }
}

impl Drop for Command {
    fn drop(&mut self) {
        if self.secret {
            wipe_value(&mut self.args);
        }
        if let Some(origin) = self.origin.take() {
            let message = format!("'{}' was dropped without an answer", self.channel);
            origin.send(MessageKind::Reply(self.request, Err(internal(message))));
        }
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("Command");
        out.field("channel", &self.channel)
            .field("request", &self.request);
        if self.secret {
            out.finish_non_exhaustive()
        } else {
            out.field("args", &self.args).finish()
        }
    }
}

/// What a service on its own thread receives.
///
/// A service on the services thread never sees these: it reads [`Commands`] and awaits the
/// [`ServiceCtx`] instead.
#[derive(Debug)]
pub enum ToService {
    /// A command to answer.
    Command(Command),
    /// Whether any of the service's channels is watched. Until the first one, none is.
    Watched(bool),
    /// Leave the loop and return.
    Stop,
}

pub(crate) fn internal(message: impl Into<String>) -> ErrorPayload {
    ErrorPayload {
        code: ErrorCode::Internal,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use splinter_ipc::schema::auth::AuthRespondArgs;

    use super::*;

    #[tokio::test]
    async fn a_quick_resubscription_is_noticed() {
        let (watched, receiver) = watch::channel(true);
        let mut follower = Watched(receiver);
        watched.send_replace(false);
        watched.send_replace(true);
        assert_eq!(follower.changed().await, Ok(true));
        assert!(follower.now());
        drop(watched);
        assert_eq!(follower.changed().await, Err(Stopped));
    }

    #[test]
    fn a_secret_command_shows_nothing_of_its_arguments() {
        let (out, _messages) = calloop::channel::channel();
        // Any id will do; only the broker makes them.
        let mut broker = splinter_ipc::broker::Broker::new();
        let made = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let commands = made.clone();
        broker
            .register_command(
                "auth.respond",
                Box::new(move |request, args| {
                    let origin = Origin::new(0, 1, out.clone());
                    let command = Command::new("auth.respond", args, request, origin);
                    commands.borrow_mut().push(command);
                    splinter_ipc::broker::Outcome::Pending
                }),
            )
            .unwrap();
        let client = broker.connect();
        let mut envelope = splinter_ipc::Envelope::new(splinter_ipc::MessageType::Command);
        envelope.id = Some("1".into());
        envelope.channel = Some("auth.respond".into());
        envelope.payload = json!({ "conversation_id": "a", "prompt_id": 0, "response": "hunter2" });
        broker.handle(client, envelope).unwrap();

        let command = made.borrow_mut().pop().unwrap();
        assert!(!format!("{command:?}").contains("hunter2"));
        // serde would quote the value.
        let err = command.args::<u32>().unwrap_err();
        assert!(!err.message.contains("hunter2"), "{}", err.message);
        // The broker wiping its copy leaves this one alone.
        let args = command.args::<AuthRespondArgs>().unwrap();
        assert_eq!(args.response.as_deref(), Some("hunter2"));
    }
}
