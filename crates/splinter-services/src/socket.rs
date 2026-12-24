//! The bus on a Unix socket: newline-delimited envelope v1, for `splinter-shell ctl` and other
//! native clients.
//!
//! Spec: `docs/architecture.md` → The bus.
//!
//! # Threads
//!
//! The broker stays on the main thread. [`serve`] returns three parts:
//!
//! - a [`Service`] for the services thread, which accepts connections and does all the socket
//!   I/O: reading and splitting lines, parsing them, writing;
//! - a [`calloop::channel::Channel`] of [`SocketEvent`]s for the main loop, which wakes only when
//!   a client connects, sends a line or goes away;
//! - [`Clients`], the main thread's side. [`Clients::apply`] feeds an event to the broker and
//!   [`Clients::deliver`] sends what the broker queued for a client. Pass the latter to
//!   `App::pump_bus` as `others`.
//!
//! # Slow clients
//!
//! Each client has a bounded queue of [`OUTBOUND_QUEUE`] lines, which the main thread fills
//! without blocking. A client that stops reading fills it; [`Clients::deliver`] then drops the
//! client's end, the connection closes and the broker forgets the client when the connection task
//! reports it gone. Nothing waits for the client.
//!
//! Plugins' transient events are counted apart and never cost a client its connection: the oldest
//! are dropped, and a `bus.dropped` event says how many.
//!
//! The socket gets mode 0600 inside a directory made 0700. Clients are not authenticated beyond
//! that, and `identify` is the broker's business: it grants nothing.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener as StdListener, UnixStream as StdStream};
use std::path::{Path, PathBuf};

use calloop::channel::{Channel, Sender, channel};
use serde_json::Value;
use splinter_ipc::broker::{Broker, ClientId, Delivery, Outbound};
use splinter_ipc::envelope::describe_json_error;
use splinter_ipc::secret::{wipe_bytes, wipe_value};
use splinter_ipc::{Envelope, ErrorCode, ErrorPayload, MessageType};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

pub use crate::outbox::LINES as OUTBOUND_QUEUE;
use crate::outbox::{Outbox, Outgoing, Refused, outbox};
use crate::runtime::Service;

/// The longest line a client may send, newline excluded.
const MAX_LINE: usize = 1 << 20;
/// The most bytes of error replies that may wait to be written to a client that doesn't read.
const MAX_PENDING_WRITE: usize = 1 << 20;
const READ_CHUNK: usize = 16 * 1024;

/// What the connection tasks tell the main thread, in the order it happened for each connection.
pub struct SocketEvent(Event);

enum Event {
    Open { token: u64, handle: Handle },
    Message { token: u64, envelope: Envelope },
    Closed { token: u64 },
}

/// The main thread's hold on one connection. Dropping it closes the connection.
struct Handle {
    queue: Outbox,
    _close: oneshot::Sender<()>,
}

/// Claims `path` and returns what runs the server.
///
/// Creates the parent directory (0700) if needed, replaces a stale socket file, and fails with
/// [`io::ErrorKind::AddrInUse`] if something still accepts connections there. The service runs
/// once and doesn't restart. Dropping [`Clients`] removes the socket file.
pub fn serve(path: &Path) -> io::Result<(Service, Clients, Channel<SocketEvent>)> {
    let listener = claim(path)?;
    let (events, channel) = channel();
    let mut listener = Some(listener);
    let service = Service::new("ipc-socket", move |ctx, _commands| {
        let listener = listener.take();
        let events = events.clone();
        async move {
            let Some(listener) = listener else {
                return Err("the socket server runs once".into());
            };
            let listener = UnixListener::from_std(listener)?;
            tokio::select! {
                () = ctx.stopped() => {}
                () = accept_loop(listener, events) => {}
            }
            Ok(())
        }
    });
    let clients = Clients {
        path: path.to_owned(),
        connections: HashMap::new(),
        by_client: HashMap::new(),
    };
    Ok((service, clients, channel))
}

/// Binds the socket at `path`, 0600, replacing a stale file.
fn claim(path: &Path) -> io::Result<StdListener> {
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => match StdStream::connect(path) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("another instance is listening on {}", path.display()),
                ));
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                ) =>
            {
                fs::remove_file(path)?;
            }
            Err(err) => return Err(err),
        },
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} exists and is not a socket", path.display()),
            ));
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    // Bound under another name and renamed, so the socket never exists with looser permissions.
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let _ = fs::remove_file(&temp);
    let listener = StdListener::bind(&temp)?;
    let finish = || -> io::Result<()> {
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        fs::rename(&temp, path)
    };
    if let Err(err) = finish() {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(listener)
}

async fn accept_loop(listener: UnixListener, events: Sender<SocketEvent>) {
    let mut connections = JoinSet::new();
    let mut next = 0_u64;
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    next += 1;
                    connections.spawn_local(connection(next, stream, events.clone()));
                }
                Err(err) => {
                    // Typically out of descriptors. Back off instead of spinning.
                    tracing::warn!("accepting an ipc client: {err}");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            },
            Some(done) = connections.join_next(), if !connections.is_empty() => {
                if let Err(err) = done {
                    tracing::warn!("an ipc connection task failed: {err}");
                }
            }
        }
    }
}

/// One client: reads lines, writes what the main thread queues, and reports to it.
async fn connection(token: u64, stream: UnixStream, events: Sender<SocketEvent>) {
    let (queue, outgoing) = outbox();
    let (close, closed) = oneshot::channel();
    let handle = Handle {
        queue,
        _close: close,
    };
    if events
        .send(SocketEvent(Event::Open { token, handle }))
        .is_err()
    {
        return;
    }
    let result = talk(token, &stream, &events, outgoing, closed).await;
    match result {
        Ok(()) => tracing::debug!(token, "ipc client left"),
        Err(err) => tracing::debug!(token, "ipc client dropped: {err}"),
    }
    let _ = events.send(SocketEvent(Event::Closed { token }));
}

/// What was read and not handled yet. Wiped as it is consumed, and here for whatever is left when
/// the connection ends in any way, because a line may carry a password.
///
/// The initial capacity keeps an ordinary line from being copied by a reallocation, which would
/// leave its old bytes behind.
struct Input(Vec<u8>);

impl Drop for Input {
    fn drop(&mut self) {
        wipe_bytes(&mut self.0);
    }
}

async fn talk(
    token: u64,
    stream: &UnixStream,
    events: &Sender<SocketEvent>,
    mut outgoing: Outgoing,
    mut closed: oneshot::Receiver<()>,
) -> io::Result<()> {
    let mut input = Input(Vec::with_capacity(READ_CHUNK));
    // What is being written: one queued line at a time, plus any error replies for bad lines.
    let mut pending: VecDeque<u8> = VecDeque::new();
    let mut chunk = vec![0_u8; READ_CHUNK];
    loop {
        tokio::select! {
            biased;
            // The main thread dropped the handle: slow client, or the broker let it go.
            _ = &mut closed => return Ok(()),
            ready = stream.writable(), if !pending.is_empty() => {
                ready?;
                let (front, _) = pending.as_slices();
                match stream.try_write(front) {
                    Ok(n) => drop(pending.drain(..n)),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                    Err(err) => return Err(err),
                }
            }
            // Takes the next line only once the last one is out, so the queue stays the bound.
            line = outgoing.recv(), if pending.is_empty() => match line {
                Some(line) => pending.extend(line.into_bytes()),
                None => return Ok(()),
            },
            ready = stream.readable() => {
                ready?;
                match stream.try_read(&mut chunk) {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        input.0.extend_from_slice(&chunk[..n]);
                        wipe_bytes(&mut chunk[..n]);
                        take_lines(token, &mut input.0, events, &mut pending)?;
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                    Err(err) => return Err(err),
                }
            }
        }
    }
}

/// Parses every complete line in `input`, leaving a partial one in place.
fn take_lines(
    token: u64,
    input: &mut Vec<u8>,
    events: &Sender<SocketEvent>,
    pending: &mut VecDeque<u8>,
) -> io::Result<()> {
    let mut start = 0;
    while let Some(offset) = input[start..].iter().position(|&byte| byte == b'\n') {
        let line = &input[start..start + offset];
        start += offset + 1;
        if line.len() > MAX_LINE {
            return Err(io::Error::other("line too long"));
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Envelope>(line) {
            Ok(envelope) => {
                let event = Event::Message { token, envelope };
                if events.send(SocketEvent(event)).is_err() {
                    return Err(io::Error::other("the main loop is gone"));
                }
            }
            Err(err) => {
                tracing::warn!(
                    token,
                    "ipc client sent a bad envelope: {}",
                    describe_json_error(&err)
                );
                // The broker never sees it, so answer here when the line says what to answer to.
                let id = serde_json::from_slice::<Value>(line)
                    .ok()
                    .and_then(|mut value| {
                        let id = value.get("id").and_then(Value::as_str).map(str::to_owned);
                        wipe_value(&mut value);
                        id
                    });
                if let Some(id) = id {
                    let reply = error_line(Some(id), None, ErrorCode::BadRequest, err.to_string());
                    pending.extend(reply.into_bytes());
                }
            }
        }
    }
    let rest = input.len() - start;
    input.copy_within(start.., 0);
    wipe_bytes(&mut input[rest..]);
    input.truncate(rest);
    if input.len() > MAX_LINE {
        return Err(io::Error::other("line too long"));
    }
    if pending.len() > MAX_PENDING_WRITE {
        return Err(io::Error::other("client doesn't read its replies"));
    }
    Ok(())
}

fn error_line(
    id: Option<String>,
    channel: Option<String>,
    code: ErrorCode,
    message: String,
) -> String {
    let mut envelope = Envelope::new(MessageType::Error);
    envelope.id = id;
    envelope.channel = channel;
    envelope.payload = serde_json::to_value(ErrorPayload { code, message }).unwrap_or(Value::Null);
    let mut line = envelope.encode_string().unwrap_or_default();
    line.push('\n');
    line
}

/// The main thread's side: the broker's clients that come from the socket.
pub struct Clients {
    path: PathBuf,
    connections: HashMap<u64, Connection>,
    by_client: HashMap<ClientId, u64>,
}

struct Connection {
    client: ClientId,
    /// `None` once the client was dropped for not reading; the task's `Closed` ends the entry.
    handle: Option<Handle>,
}

impl Clients {
    /// Applies one event to the broker: a new client, an envelope from one, or one leaving.
    ///
    /// Drain the broker afterwards, as after any other `Broker::handle`.
    pub fn apply(&mut self, broker: &mut Broker, event: SocketEvent) {
        match event.0 {
            Event::Open { token, handle } => {
                let client = broker.connect();
                self.by_client.insert(client, token);
                self.connections.insert(
                    token,
                    Connection {
                        client,
                        handle: Some(handle),
                    },
                );
            }
            Event::Message { token, envelope } => {
                let Some(connection) = self.connections.get_mut(&token) else {
                    return;
                };
                let client = connection.client;
                // Without an id there is nothing to address an error to.
                if let Err(err) = broker.handle(client, envelope) {
                    tracing::warn!(token, "ipc request refused: {}", err.message);
                }
            }
            Event::Closed { token } => {
                if let Some(connection) = self.connections.remove(&token) {
                    self.by_client.remove(&connection.client);
                    broker.disconnect(connection.client);
                }
            }
        }
    }

    /// Queues `outbound` for its client. Returns `false` if it isn't one of this server's.
    ///
    /// Never blocks. If the client's queue is full it is dropped: its connection closes and its
    /// subscriptions go once the task reports back through [`apply`](Self::apply).
    pub fn deliver(&mut self, outbound: &Outbound) -> bool {
        let Some(&token) = self.by_client.get(&outbound.client) else {
            return false;
        };
        let Some(connection) = self.connections.get_mut(&token) else {
            return false;
        };
        let Some(handle) = &connection.handle else {
            // Already dropped; the rest of what was queued for it is discarded.
            return true;
        };
        let line = match outbound.envelope.encode_string() {
            Ok(mut line) => {
                line.push('\n');
                line
            }
            Err(err) => {
                tracing::warn!(token, "not sending an invalid envelope: {err}");
                return true;
            }
        };
        let sent = match outbound.delivery {
            Delivery::Reliable => handle.queue.send(line),
            Delivery::Transient => handle.queue.send_transient(line),
            Delivery::Dropped(count) => handle.queue.send_dropped(count),
        };
        match sent {
            Ok(()) => {}
            Err(Refused::Full) => {
                tracing::warn!(token, "dropping an ipc client that doesn't read");
                connection.handle = None;
            }
            Err(Refused::Closed) => connection.handle = None,
        }
        true
    }

    /// How many clients are connected.
    pub fn len(&self) -> usize {
        self.connections.len()
    }

    /// Whether no client is connected.
    pub fn is_empty(&self) -> bool {
        self.connections.is_empty()
    }
}

impl Drop for Clients {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use calloop::EventLoop;
    use calloop::channel::Event as ChannelEvent;
    use serde_json::json;
    use splinter_ipc::broker::Outcome;

    use super::*;
    use crate::ctx::ServiceMessage;
    use crate::runtime::Services;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("splinter-socket-test-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn sock(&self) -> PathBuf {
            self.0.join("run").join("ipc.sock")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What the binary's main loop does with the socket, on a real services thread.
    struct Shell {
        event_loop: EventLoop<'static, Inbox>,
        inbox: Inbox,
        broker: Broker,
        clients: Clients,
        services: Option<Services>,
    }

    #[derive(Default)]
    struct Inbox {
        socket: VecDeque<SocketEvent>,
        services: VecDeque<ServiceMessage>,
    }

    impl Shell {
        fn start(path: &Path) -> Self {
            let (service, clients, events) = serve(path).unwrap();
            let mut broker = Broker::new();
            let (mut services, messages) = Services::spawn().unwrap();
            services.register(&mut broker, service).unwrap();
            let event_loop: EventLoop<'static, Inbox> = EventLoop::try_new().unwrap();
            let handle = event_loop.handle();
            handle
                .insert_source(events, |event, _, inbox| {
                    if let ChannelEvent::Msg(event) = event {
                        inbox.socket.push_back(event);
                    }
                })
                .unwrap();
            handle
                .insert_source(messages, |event, _, inbox| {
                    if let ChannelEvent::Msg(message) = event {
                        inbox.services.push_back(message);
                    }
                })
                .unwrap();
            Self {
                event_loop,
                inbox: Inbox::default(),
                broker,
                clients,
                services: Some(services),
            }
        }

        /// One turn of the main loop, waiting up to `timeout` for something to happen.
        fn turn(&mut self, timeout: Duration) {
            self.event_loop.dispatch(timeout, &mut self.inbox).unwrap();
            while let Some(message) = self.inbox.services.pop_front() {
                self.services
                    .as_mut()
                    .unwrap()
                    .apply(&mut self.broker, message);
            }
            while let Some(event) = self.inbox.socket.pop_front() {
                self.clients.apply(&mut self.broker, event);
            }
            while let Some(transition) = self.broker.drain_transition() {
                self.services.as_mut().unwrap().forward(&transition);
            }
            while let Some(outbound) = self.broker.drain_one() {
                assert!(self.clients.deliver(&outbound));
            }
        }

        fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done(self) {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                self.turn(Duration::from_millis(20));
            }
        }

        fn connect(&mut self, path: &Path) -> Client {
            let stream = UnixStream::connect(path).unwrap();
            stream.set_nonblocking(true).unwrap();
            let before = self.clients.len();
            self.until("the client to arrive", |s| s.clients.len() > before);
            Client {
                stream,
                buffer: Vec::new(),
            }
        }

        /// The next line the client receives, parsed.
        fn read(&mut self, client: &mut Client) -> Envelope {
            let mut line = None;
            self.until("a line", |_| {
                line = client.line();
                line.is_some()
            });
            Envelope::parse_str(&line.unwrap()).unwrap()
        }

        fn quiet(&mut self, client: &mut Client) {
            for _ in 0..5 {
                self.turn(Duration::from_millis(10));
            }
            assert_eq!(client.line(), None);
        }
    }

    impl Drop for Shell {
        fn drop(&mut self) {
            if let Some(services) = self.services.take() {
                services.shutdown(&mut self.broker, Duration::from_secs(1));
            }
        }
    }

    struct Client {
        stream: UnixStream,
        buffer: Vec<u8>,
    }

    impl Client {
        fn send(&mut self, text: &str) {
            self.stream.set_nonblocking(false).unwrap();
            self.stream.write_all(text.as_bytes()).unwrap();
            self.stream.set_nonblocking(true).unwrap();
        }

        fn line(&mut self) -> Option<String> {
            let mut chunk = [0_u8; 4096];
            loop {
                if let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = self.buffer.drain(..=end).collect();
                    return Some(String::from_utf8(line).unwrap().trim_end().to_owned());
                }
                match self.stream.read(&mut chunk) {
                    Ok(0) => return None,
                    Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => return None,
                    Err(err) => panic!("{err}"),
                }
            }
        }
    }

    fn publish_cpu(shell: &mut Shell, percent: f64) {
        shell
            .broker
            .publish("system.cpu", json!({ "percent": percent }))
            .unwrap();
    }

    #[test]
    fn the_socket_is_private_and_its_directory_is_made() {
        let dir = TempDir::new();
        let path = dir.sock();
        let shell = Shell::start(&path);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        drop(shell);
        assert!(!path.exists(), "the socket file is removed with the server");
    }

    #[test]
    fn a_stale_socket_is_replaced_and_a_live_one_is_an_error() {
        let dir = TempDir::new();
        let path = dir.sock();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A socket file nobody listens on, as a crash leaves it.
        drop(StdListener::bind(&path).unwrap());
        assert!(path.exists());
        let shell = Shell::start(&path);

        let err = serve(&path).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
        // The failed attempt left the running server's socket alone.
        assert!(path.exists());
        drop(shell);

        fs::write(&path, "not a socket").unwrap();
        let err = serve(&path).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), "not a socket");
    }

    #[test]
    fn subscribing_replays_the_cached_value_then_follows_updates() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        publish_cpu(&mut shell, 12.5);

        let mut client = shell.connect(&path);
        client.send("{\"v\":1,\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        let replay = shell.read(&mut client);
        assert_eq!(replay.kind, MessageType::Event);
        assert_eq!(replay.channel.as_deref(), Some("system.cpu"));
        assert_eq!(replay.payload, json!({ "percent": 12.5 }));

        publish_cpu(&mut shell, 40.0);
        shell.turn(Duration::ZERO);
        let update = shell.read(&mut client);
        assert_eq!(update.payload, json!({ "percent": 40.0 }));
    }

    #[test]
    fn a_command_gets_its_reply_with_the_same_id() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        shell
            .broker
            .register_command(
                "brightness.set",
                Box::new(|_, args| Outcome::Reply(json!({ "ok": true, "value": args["value"] }))),
            )
            .unwrap();

        let mut client = shell.connect(&path);
        client.send(
            "{\"v\":1,\"type\":\"command\",\"id\":\"c1\",\"channel\":\"brightness.set\",\
             \"payload\":{\"value\":0.5}}\n",
        );
        let reply = shell.read(&mut client);
        assert_eq!(reply.kind, MessageType::Reply);
        assert_eq!(reply.id.as_deref(), Some("c1"));
        assert_eq!(reply.payload["value"], json!(0.5));

        client.send("{\"type\":\"command\",\"id\":\"c2\",\"channel\":\"nope.nothing\"}\n");
        let error = shell.read(&mut client);
        assert_eq!(error.kind, MessageType::Error);
        assert_eq!(error.id.as_deref(), Some("c2"));
    }

    #[test]
    fn lines_split_across_writes_and_lines_sharing_a_write_both_work() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        publish_cpu(&mut shell, 1.0);
        let mut client = shell.connect(&path);

        client.send("{\"v\":1,\"type\":\"subscr");
        for _ in 0..3 {
            shell.turn(Duration::from_millis(10));
        }
        shell.quiet(&mut client);
        client.send("ibe\",\"channel\":\"system.cpu\"}");
        shell.quiet(&mut client);
        client.send("\n{\"type\":\"unsubscribe\",\"channel\":\"system.cpu\"}\n\n");
        let replay = shell.read(&mut client);
        assert_eq!(replay.payload, json!({ "percent": 1.0 }));
        shell.until("the unsubscribe", |s| s.broker.watchers("system.cpu") == 0);
    }

    #[test]
    fn a_line_that_is_not_an_envelope_is_answered_when_it_has_an_id() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        let mut client = shell.connect(&path);
        client.send("not json\n{\"id\":\"x\",\"type\":\"bogus\"}\n");
        let error = shell.read(&mut client);
        assert_eq!(error.kind, MessageType::Error);
        assert_eq!(error.id.as_deref(), Some("x"));
        // The connection survives.
        client.send("{\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        shell.until("the subscribe", |s| s.broker.watchers("system.cpu") == 1);
    }

    #[test]
    fn identify_grants_nothing() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        let mut client = shell.connect(&path);
        client.send(
            "{\"type\":\"identify\",\"id\":\"i1\",\"payload\":{\"name\":\"x\",\"channels\":[\"ext.x.y\"]}}\n",
        );
        let error = shell.read(&mut client);
        assert_eq!(error.kind, MessageType::Error);
        assert_eq!(error.id.as_deref(), Some("i1"));
        client.send("{\"type\":\"subscribe\",\"id\":\"s1\",\"channel\":\"ext.x.y\"}\n");
        let error = shell.read(&mut client);
        assert_eq!(error.kind, MessageType::Error);
        assert_eq!(error.id.as_deref(), Some("s1"));
    }

    #[test]
    fn two_clients_get_their_own_replies_and_shared_events() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        shell
            .broker
            .register_command(
                "brightness.set",
                Box::new(|_, _| Outcome::Reply(json!({ "ok": true }))),
            )
            .unwrap();
        let mut a = shell.connect(&path);
        let mut b = shell.connect(&path);
        a.send("{\"type\":\"subscribe\",\"channel\":\"system.*\"}\n");
        b.send("{\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        shell.until("both subscriptions", |s| {
            s.broker.watchers("system.cpu") == 2
        });

        a.send("{\"type\":\"command\",\"id\":\"a1\",\"channel\":\"brightness.set\",\"payload\":{\"value\":0.1}}\n");
        let reply = shell.read(&mut a);
        assert_eq!(reply.id.as_deref(), Some("a1"));
        shell.quiet(&mut b);

        publish_cpu(&mut shell, 7.0);
        shell.turn(Duration::ZERO);
        assert_eq!(shell.read(&mut a).payload, json!({ "percent": 7.0 }));
        assert_eq!(shell.read(&mut b).payload, json!({ "percent": 7.0 }));
    }

    #[test]
    fn a_disconnect_drops_the_subscriptions() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        let mut stays = shell.connect(&path);
        let mut leaves = shell.connect(&path);
        stays.send("{\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        leaves.send("{\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        shell.until("both subscriptions", |s| {
            s.broker.watchers("system.cpu") == 2
        });

        drop(leaves);
        shell.until("the disconnect", |s| s.broker.watchers("system.cpu") == 1);
        assert_eq!(shell.clients.len(), 1);
        drop(stays);
        shell.until("the last disconnect", |s| {
            s.broker.watchers("system.cpu") == 0 && s.clients.is_empty()
        });
    }

    #[test]
    fn a_client_that_misses_plugin_events_stays_and_is_told_how_many() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        shell
            .broker
            .declare_channel("ext-event.hello.tick", true)
            .unwrap();
        let mut slow = shell.connect(&path);
        slow.send("{\"type\":\"subscribe\",\"channel\":\"ext-event.hello.tick\"}\n");
        shell.until("the subscription", |s| {
            s.broker.watchers("ext-event.hello.tick") == 1
        });

        // More than the socket buffers and the queue hold, while the client doesn't read.
        let sent = 6_000_u64;
        let filler = "x".repeat(1024);
        for n in 0..sent {
            let payload = json!({ "n": n, "filler": filler });
            shell
                .broker
                .publish("ext-event.hello.tick", payload)
                .unwrap();
            shell.turn(Duration::ZERO);
        }
        assert_eq!(shell.clients.len(), 1, "it keeps its connection");

        // Every event either arrives in order or is counted.
        let (mut next, mut dropped) = (0, 0);
        while next < sent {
            let event = shell.read(&mut slow);
            if event.channel.as_deref() == Some("bus.dropped") {
                let count = event.payload["count"].as_u64().unwrap();
                dropped += count;
                next += count;
            } else {
                assert_eq!(event.payload["n"], json!(next));
                next += 1;
            }
        }
        assert!(dropped > 0);
    }

    #[test]
    fn a_client_that_stops_reading_is_dropped_without_stalling_the_broker() {
        let dir = TempDir::new();
        let path = dir.sock();
        let mut shell = Shell::start(&path);
        let mut slow = shell.connect(&path);
        let mut fast = shell.connect(&path);
        slow.send("{\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        fast.send("{\"type\":\"subscribe\",\"channel\":\"system.cpu\"}\n");
        shell.until("both subscriptions", |s| {
            s.broker.watchers("system.cpu") == 2
        });

        // Enough updates to fill the socket buffers, then the queue. `slow` never reads.
        let started = Instant::now();
        let mut sent = 0_u32;
        while shell.clients.len() == 2 && sent < 20_000 {
            sent += 1;
            publish_cpu(&mut shell, f64::from(sent));
            shell.turn(Duration::ZERO);
            while fast.line().is_some() {}
            if sent.is_multiple_of(64) {
                shell.turn(Duration::from_millis(1));
            }
        }
        shell.until("the slow client to be dropped", |s| s.clients.len() == 1);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the broker stalled"
        );
        assert_eq!(shell.broker.watchers("system.cpu"), 1);

        // The other client is unaffected.
        // Updates still queued for it arrive first, in order; the marker comes last.
        publish_cpu(&mut shell, -1.0);
        shell.turn(Duration::ZERO);
        loop {
            let update = shell.read(&mut fast);
            if update.payload == json!({ "percent": -1.0 }) {
                break;
            }
        }
    }
}
