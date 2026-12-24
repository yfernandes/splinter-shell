//! greetd login conversation (`greetd.*`): the socket half. The state machine is [`reducer`].
//!
//! # Off without `$GREETD_SOCK`
//!
//! The variable is read once, when the service is declared ([`service`]). Without it the service
//! never connects and owns no timer: it publishes the idle state once and answers every command
//! with `ok: false` and a reason.
//!
//! # One connection per login
//!
//! The connection to greetd is opened by `greetd.authenticate` and not before, so a greeter that
//! never logs in holds no socket. It is dropped when anything goes wrong with it: the peer closed
//! it, sent a frame that is garbage or over [`MAX_FRAME`], stopped in the middle of a frame, or did
//! not answer within [`Config::reply`]. The reducer then returns to `idle` (see its
//! `SocketClosed`) and the next `authenticate` connects again. Nothing polls or reconnects on its
//! own. The only timer is the deadline for a reply that is owed, and it exists only while one is.
//!
//! The reading side runs as its own task so that a frame is read to its end, which a `select!`
//! over the codec's `read_exact` could not promise. The task reads the length first and refuses
//! frames over [`MAX_FRAME`] before allocating, because the codec would allocate whatever the
//! four bytes say (up to 4 GiB). The frame is then decoded by `greetd_ipc`'s codec.
//!
//! # The response is a password
//!
//! Where copies of `greetd.respond`'s `response` can exist, in order:
//!
//! 1. The bus: the client's JSON text and the broker's and [`Command`]'s `serde_json::Value`.
//!    **Not wiped, and outside this module** (`Command` keeps a clone of the arguments until it is
//!    answered, and `Value` has no wiping string).
//! 2. [`RespondArgs`] reads it straight from the `Value` into a [`Secret`] of exactly its size:
//!    no intermediate `String`. Wiped when dropped.
//! 3. The request frame is built into a second exact-size buffer (see [`response_body`]) that
//!    becomes a [`Secret`] too, and is written to the socket. Wiped when dropped. `greetd_ipc`'s
//!    `Request::write_to` is not used for it: it holds the text in a `String` and serialises into
//!    a growing `Vec`, which leaves unwiped copies behind. Only this one frame is built by hand;
//!    everything else, and all decoding, is the crate's.
//! 4. The kernel's socket buffers, which are not ours to wipe.
//!
//! Nothing is logged with a payload: log lines here are fixed text plus an enum name, errors carry
//! no text of the peer, and no `Debug` of a request, command or frame is ever formatted.
//!
//! # After `start`
//!
//! greetd expects the greeter to exit once `StartSession` succeeded, and then starts the session.
//! zig-shell's service did nothing about it: the `done` phase was published and the greeter UI was
//! left to quit (it has no other code path that does). This service does the same: it keeps
//! running in `done`, refuses further commands, and does not end the shell. A shell used as a
//! greeter has to close itself when `greetd.state` says `done` (a surface closing ends the run, see
//! `splinter::run`). Whether greetd waits for the exit before it starts the session or kills the
//! greeter itself is greetd's business; this service does not try to find out.

use std::ffi::OsString;
use std::future::pending;
use std::path::PathBuf;
use std::time::Duration;

use greetd_ipc::codec::TokioCodec;
use greetd_ipc::{Request, Response};
use serde::Deserialize;
use serde::de::{self, Deserializer, Visitor};
use splinter_ipc::schema::greetd::{
    GreetdAuthenticateArgs, GreetdReply, GreetdStartArgs, GreetdState,
};
use splinter_ipc::{ErrorCode, ErrorPayload};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};

use crate::auth::proto::{MAX_RESPONSE_TEXT, ProtoError, Secret};
use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::Service;

use reducer::{Command as Step, Effect, ErrorKind, Event, GreetdReducer, MessageKind, Reply};

pub mod reducer;

const STATE: &str = "greetd.state";
const AUTHENTICATE: &str = "greetd.authenticate";
const RESPOND: &str = "greetd.respond";
const START: &str = "greetd.start";
const CANCEL: &str = "greetd.cancel";

/// Longest frame accepted from greetd. Its messages are a prompt or a sentence.
const MAX_FRAME: usize = 64 * 1024;

const NO_SOCKET: &str = "greetd is not available: $GREETD_SOCK is not set";

/// Time limits.
#[derive(Debug, Clone, Copy)]
struct Config {
    /// Connecting to the socket.
    connect: Duration,
    /// Writing one request.
    write: Duration,
    /// From a request being sent (or the previous reply arriving) to the next reply, while one is
    /// owed. Long, because PAM may take its time (a fingerprint reader, a slow network home).
    reply: Duration,
}

const CONFIG: Config = Config {
    connect: Duration::from_secs(5),
    write: Duration::from_secs(5),
    reply: Duration::from_secs(60),
};

/// Declares the service. Reads `$GREETD_SOCK` now, once.
pub fn service() -> Service {
    service_at(std::env::var_os("GREETD_SOCK"))
}

/// The same with the socket given, for tests and for callers that read the environment themselves.
/// `None` and an empty path both mean off.
pub fn service_at(socket: Option<OsString>) -> Service {
    let socket = socket.filter(|path| !path.is_empty()).map(PathBuf::from);
    Service::new("greetd", move |ctx, commands| {
        let socket = socket.clone();
        async move {
            match socket {
                Some(socket) => Greetd::new(ctx, socket, CONFIG).run(commands).await,
                None => run_off(ctx, commands).await,
            }
        }
    })
    .event(STATE, &idle())
    .command(AUTHENTICATE)
    .command(RESPOND)
    .command(START)
    .command(CANCEL)
    // Never returns an error: every failure is a state, so there is nothing to restart.
}

fn idle() -> GreetdState {
    GreetdReducer::new().snapshot()
}

fn refused(reason: &str) -> GreetdReply {
    GreetdReply {
        ok: false,
        error: Some(reason.to_owned()),
    }
}

/// No socket: answers, and owns no timer and no connection.
async fn run_off(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    tracing::debug!("greetd: $GREETD_SOCK is not set, the service stays off");
    ctx.publish(STATE, &idle());
    while let Some(command) = commands.recv().await {
        ctx.reply(command, &refused(NO_SOCKET));
    }
    Ok(())
}

// --- Arguments. ---

/// Arguments of `greetd.respond`, with the response going into a [`Secret`] on its way in.
#[derive(Deserialize)]
struct RespondArgs {
    #[serde(default)]
    response: Option<Typed>,
}

/// A response text or the reason it was refused. Never prints, never carries text in an error.
struct Typed(Result<Secret, &'static str>);

impl<'de> Deserialize<'de> for Typed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;

        impl Visitor<'_> for Text {
            type Value = Typed;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Typed, E> {
                Ok(Typed(if text.len() > MAX_RESPONSE_TEXT {
                    Err("the response is too long")
                } else {
                    Secret::from_bytes(text.as_bytes())
                        .map_err(|_| "the response contains a NUL byte")
                }))
            }

            fn visit_string<E: de::Error>(self, text: String) -> Result<Typed, E> {
                // Taken over without a copy; refused texts are wiped by `Secret`'s drop.
                Ok(Typed(match Secret::from_string(text) {
                    Ok(secret) if secret.len() <= MAX_RESPONSE_TEXT => Ok(secret),
                    Ok(_) => Err("the response is too long"),
                    Err(_) => Err("the response contains a NUL byte"),
                }))
            }
        }

        deserializer.deserialize_str(Text)
    }
}

/// A command in the reducer's terms, plus the response that goes with it.
enum Parsed {
    Run(Step, Option<Secret>),
    /// Refused before the reducer saw it.
    Refuse(&'static str),
    /// The arguments are not those of the command. The broker checks them, so this is a bug.
    Invalid,
}

fn parse(command: &Command) -> Parsed {
    match command.channel() {
        AUTHENTICATE => match command.args::<GreetdAuthenticateArgs>() {
            Ok(args) => Parsed::Run(
                Step::Authenticate {
                    username: args.username,
                },
                None,
            ),
            Err(_) => Parsed::Invalid,
        },
        RESPOND => match command.args::<RespondArgs>() {
            Ok(RespondArgs { response: None }) => Parsed::Run(Step::Respond, None),
            Ok(RespondArgs {
                response: Some(Typed(Ok(secret))),
            }) => Parsed::Run(Step::Respond, Some(secret)),
            Ok(RespondArgs {
                response: Some(Typed(Err(reason))),
            }) => Parsed::Refuse(reason),
            Err(_) => Parsed::Invalid,
        },
        START => match command.args::<GreetdStartArgs>() {
            Ok(args) => Parsed::Run(
                Step::Start {
                    cmd: args.cmd,
                    env: args.env,
                },
                None,
            ),
            Err(_) => Parsed::Invalid,
        },
        CANCEL => Parsed::Run(Step::Cancel, None),
        _ => Parsed::Invalid,
    }
}

// --- The connection. ---

/// Why a connection ended. Names only, so it can be logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    Closed,
    Io,
    Garbage,
    Oversized,
    Timeout,
}

impl Lost {
    fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed by greetd",
            Self::Io => "i/o error",
            Self::Garbage => "undecodable frame",
            Self::Oversized => "frame over the limit",
            Self::Timeout => "no answer in time",
        }
    }
}

enum Inbound {
    Reply(Response),
    Lost(Lost),
}

struct Link {
    writer: OwnedWriteHalf,
    inbox: mpsc::UnboundedReceiver<Inbound>,
    /// Requests sent whose reply has not arrived. greetd answers each one, in order.
    pending: u32,
    /// When the next reply is due. Set only while `pending > 0`.
    deadline: Option<Instant>,
    /// The reader task. Aborted with the link.
    _reader: JoinSet<()>,
}

impl Link {
    fn new(stream: UnixStream) -> Self {
        let (reader, writer) = stream.into_split();
        let (out, inbox) = mpsc::unbounded_channel();
        let mut task = JoinSet::new();
        task.spawn_local(read_frames(reader, out));
        Self {
            writer,
            inbox,
            pending: 0,
            deadline: None,
            _reader: task,
        }
    }

    fn sent(&mut self, config: &Config) {
        if self.pending == 0 {
            self.deadline = Some(Instant::now() + config.reply);
        }
        self.pending += 1;
    }

    fn answered(&mut self, config: &Config) {
        self.pending = self.pending.saturating_sub(1);
        self.deadline = (self.pending > 0).then(|| Instant::now() + config.reply);
    }

    /// The next thing from greetd, or the deadline passing. Safe in `select!`.
    async fn next(&mut self) -> Inbound {
        let due = async {
            match self.deadline {
                Some(at) => sleep_until(at).await,
                None => pending().await,
            }
        };
        tokio::select! {
            inbound = self.inbox.recv() => inbound.unwrap_or(Inbound::Lost(Lost::Closed)),
            () = due => Inbound::Lost(Lost::Timeout),
        }
    }
}

/// Reads frames until the connection ends, and says why as the last thing it sends.
async fn read_frames(
    mut reader: tokio::net::unix::OwnedReadHalf,
    out: mpsc::UnboundedSender<Inbound>,
) {
    loop {
        let inbound = match read_frame(&mut reader).await {
            Ok(response) => Inbound::Reply(response),
            Err(lost) => Inbound::Lost(lost),
        };
        let last = matches!(inbound, Inbound::Lost(_));
        if out.send(inbound).is_err() || last {
            return;
        }
    }
}

async fn read_frame(reader: &mut tokio::net::unix::OwnedReadHalf) -> Result<Response, Lost> {
    let mut head = [0u8; 4];
    reader.read_exact(&mut head).await.map_err(lost_io)?;
    let len = u32::from_ne_bytes(head) as usize;
    if len > MAX_FRAME {
        return Err(Lost::Oversized);
    }
    // Head and body in one buffer, for the codec to decode.
    let mut frame = vec![0u8; 4 + len];
    frame[..4].copy_from_slice(&head);
    reader.read_exact(&mut frame[4..]).await.map_err(lost_io)?;
    Response::read_from(&mut &frame[..])
        .await
        .map_err(|_| Lost::Garbage)
}

fn lost_io(err: std::io::Error) -> Lost {
    match err.kind() {
        std::io::ErrorKind::UnexpectedEof => Lost::Closed,
        _ => Lost::Io,
    }
}

// --- The service. ---

struct Greetd {
    ctx: ServiceCtx,
    socket: PathBuf,
    config: Config,
    reducer: GreetdReducer,
    link: Option<Link>,
    /// What `greetd.state` last said.
    published: GreetdState,
}

impl Greetd {
    fn new(ctx: ServiceCtx, socket: PathBuf, config: Config) -> Self {
        let reducer = GreetdReducer::new();
        let published = reducer.snapshot();
        ctx.publish(STATE, &published);
        Self {
            ctx,
            socket,
            config,
            reducer,
            link: None,
            published,
        }
    }

    async fn run(mut self, mut commands: Commands) -> ServiceResult {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => self.command(command).await,
                    None => return Ok(()),
                },
                inbound = next_inbound(&mut self.link) => self.inbound(inbound).await,
            }
        }
    }

    /// One reply per command, whatever happens.
    async fn command(&mut self, command: Command) {
        let (step, response) = match parse(&command) {
            Parsed::Run(step, response) => (step, response),
            Parsed::Refuse(reason) => {
                self.ctx.reply(command, &refused(reason));
                return;
            }
            Parsed::Invalid => {
                let error = ErrorPayload {
                    code: ErrorCode::InvalidPayload,
                    message: "arguments rejected".to_owned(),
                };
                self.ctx.fail(command, error);
                return;
            }
        };
        let reply = self.handle(step, response).await;
        self.ctx.reply(command, &reply);
    }

    async fn handle(&mut self, step: Step, mut response: Option<Secret>) -> GreetdReply {
        let outcome = self.reducer.command(step);
        let mut reply = outcome.reply;
        if reply.ok {
            for effect in outcome.effects {
                if !self.send(effect, response.take()).await {
                    reply = refused("could not send the request to greetd");
                    break;
                }
            }
        }
        self.publish();
        reply
    }

    async fn inbound(&mut self, inbound: Inbound) {
        let event = match inbound {
            Inbound::Reply(response) => {
                if let Some(link) = &mut self.link {
                    link.answered(&self.config);
                }
                Event::Reply(reply_of(response))
            }
            Inbound::Lost(why) => {
                tracing::warn!("greetd: connection lost ({})", why.as_str());
                self.link = None;
                Event::SocketClosed
            }
        };
        for effect in self.reducer.event(event) {
            if !self.send(effect, None).await {
                break;
            }
        }
        self.publish();
    }

    fn publish(&mut self) {
        let now = self.reducer.snapshot();
        if now != self.published {
            self.ctx.publish(STATE, &now);
            self.published = now;
        }
    }

    /// Sends one effect. On failure the connection is dropped and the reducer told, so the state is
    /// already `idle` when this returns `false`.
    async fn send(&mut self, effect: Effect, response: Option<Secret>) -> bool {
        if self.link.is_none() && matches!(effect, Effect::CreateSession { .. }) {
            match self.connect().await {
                Some(link) => self.link = Some(link),
                None => return self.fail_send(),
            }
        }
        let Some(link) = self.link.as_mut() else {
            return self.fail_send();
        };
        let written = timeout(
            self.config.write,
            write_effect(&mut link.writer, effect, response),
        )
        .await;
        match written {
            Ok(true) => {
                link.sent(&self.config);
                true
            }
            _ => self.fail_send(),
        }
    }

    fn fail_send(&mut self) -> bool {
        tracing::warn!("greetd: could not send a request");
        self.link = None;
        // Anything it would ask for is moot: the connection is gone.
        let _ = self.reducer.event(Event::SocketClosed);
        false
    }

    async fn connect(&self) -> Option<Link> {
        match timeout(self.config.connect, UnixStream::connect(&self.socket)).await {
            Ok(Ok(stream)) => {
                tracing::debug!("greetd: connected");
                Some(Link::new(stream))
            }
            _ => {
                tracing::warn!("greetd: could not connect");
                None
            }
        }
    }
}

/// Waits for the connection, if there is one, without holding the service's other state.
async fn next_inbound(link: &mut Option<Link>) -> Inbound {
    match link {
        Some(link) => link.next().await,
        None => pending().await,
    }
}

fn reply_of(response: Response) -> Reply {
    use greetd_ipc::{AuthMessageType, ErrorType};
    match response {
        Response::Success => Reply::Success,
        Response::AuthMessage {
            auth_message_type,
            auth_message,
        } => Reply::AuthMessage {
            kind: match auth_message_type {
                AuthMessageType::Visible => MessageKind::Visible,
                AuthMessageType::Secret => MessageKind::Secret,
                AuthMessageType::Info => MessageKind::Info,
                AuthMessageType::Error => MessageKind::Error,
            },
            text: auth_message,
        },
        Response::Error {
            error_type,
            description,
        } => Reply::Error {
            kind: match error_type {
                ErrorType::AuthError => ErrorKind::AuthError,
                ErrorType::Error => ErrorKind::Error,
            },
            description,
        },
    }
}

// --- Writing. ---

/// Writes the request for `effect`. `true` when all of it was written.
async fn write_effect(
    writer: &mut OwnedWriteHalf,
    effect: Effect,
    response: Option<Secret>,
) -> bool {
    let request = match effect {
        Effect::CreateSession { username } => Request::CreateSession { username },
        Effect::StartSession { cmd, env } => Request::StartSession { cmd, env },
        Effect::CancelSession => Request::CancelSession,
        Effect::SendEmptyResponse => Request::PostAuthMessageResponse { response: None },
        Effect::ForwardResponse => {
            return match response {
                Some(secret) => write_response(writer, &secret).await,
                None => Request::PostAuthMessageResponse { response: None }
                    .write_to(writer)
                    .await
                    .is_ok(),
            };
        }
    };
    request.write_to(writer).await.is_ok()
}

const RESPONSE_HEAD: &str = r#"{"type":"post_auth_message_response","response":""#;
const RESPONSE_TAIL: &str = r#""}"#;

/// The JSON body of a `PostAuthMessageResponse` carrying `text`, as `serde_json` would write it,
/// built in a buffer that is allocated once at its final size and so never leaves a copy behind
/// by growing. Wrapped in a [`Secret`] so that it is wiped.
fn response_body(text: &str) -> Result<Secret, ProtoError> {
    let size = RESPONSE_HEAD.len() + escaped_len(text) + RESPONSE_TAIL.len();
    let mut body = String::with_capacity(size);
    body.push_str(RESPONSE_HEAD);
    for c in text.chars() {
        match c {
            '"' => body.push_str("\\\""),
            '\\' => body.push_str("\\\\"),
            '\u{8}' => body.push_str("\\b"),
            '\u{c}' => body.push_str("\\f"),
            '\n' => body.push_str("\\n"),
            '\r' => body.push_str("\\r"),
            '\t' => body.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                body.push_str("\\u00");
                for digit in [(c as u32) >> 4, (c as u32) & 0xf] {
                    body.push(char::from_digit(digit, 16).unwrap_or('0'));
                }
            }
            c => body.push(c),
        }
    }
    body.push_str(RESPONSE_TAIL);
    debug_assert_eq!(body.len(), size);
    Secret::from_string(body)
}

fn escaped_len(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            '"' | '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        })
        .sum()
}

async fn write_response(writer: &mut OwnedWriteHalf, secret: &Secret) -> bool {
    let Ok(text) = std::str::from_utf8(secret.expose()) else {
        return false;
    };
    let Ok(body) = response_body(text) else {
        return false;
    };
    let Ok(len) = u32::try_from(body.len()) else {
        return false;
    };
    writer.write_all(&len.to_ne_bytes()).await.is_ok()
        && writer.write_all(body.expose()).await.is_ok()
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    use calloop::channel::{Channel, channel};
    use greetd_ipc::{AuthMessageType, ErrorType};
    use serde_json::json;
    use tokio::net::UnixListener;
    use tokio::sync::watch;
    use tokio::task::LocalSet;

    use super::*;
    use crate::ctx::{MessageKind as Bus, Origin};
    use splinter_ipc::schema::greetd::GreetdPhase;

    /// A response whose text must not turn up anywhere it shouldn't.
    const SECRET: &str = "hunter2-sentinel";

    fn local_test(test: impl AsyncFnOnce()) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        LocalSet::new().block_on(&runtime, test());
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "spl-gd-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A greetd that is a listener in a temp dir and nothing else.
    struct Fake {
        _dir: TempDir,
        path: PathBuf,
        listener: UnixListener,
    }

    impl Fake {
        fn new() -> Self {
            let dir = TempDir::new();
            let path = dir.0.join("g.sock");
            let listener = UnixListener::bind(&path).unwrap();
            Self {
                _dir: dir,
                path,
                listener,
            }
        }

        async fn accept(&self) -> Peer {
            let (stream, _) = timeout(Duration::from_secs(5), self.listener.accept())
                .await
                .expect("the service did not connect")
                .unwrap();
            Peer(stream)
        }
    }

    struct Peer(UnixStream);

    impl Peer {
        async fn request(&mut self) -> Request {
            timeout(Duration::from_secs(5), Request::read_from(&mut self.0))
                .await
                .expect("no request arrived")
                .expect("a request")
        }

        async fn send(&mut self, response: Response) {
            response.write_to(&mut self.0).await.unwrap();
        }

        async fn prompt(&mut self, kind: AuthMessageType, text: &str) {
            self.send(Response::AuthMessage {
                auth_message_type: kind,
                auth_message: text.to_owned(),
            })
            .await;
        }

        async fn raw(&mut self, bytes: &[u8]) {
            self.0.write_all(bytes).await.unwrap();
        }
    }

    /// Compares requests without `Debug`ging them into a failure message that holds a password.
    fn is_response(request: &Request, expected: Option<&str>) -> bool {
        matches!(request, Request::PostAuthMessageResponse { response }
            if response.as_deref() == expected)
    }

    struct Rig {
        greetd: Greetd,
        messages: Channel<crate::ctx::ServiceMessage>,
        states: Vec<GreetdState>,
        _stop: watch::Sender<bool>,
    }

    fn config() -> Config {
        Config {
            connect: Duration::from_secs(2),
            write: Duration::from_secs(2),
            reply: Duration::from_secs(60),
        }
    }

    fn rig(socket: &Path, config: Config) -> Rig {
        let _ = capture();
        let (sender, messages) = channel();
        let (stop, watched) = watch::channel(false);
        let ctx = ServiceCtx::new(Origin::new(0, 1, sender), watched);
        Rig {
            greetd: Greetd::new(ctx, socket.to_path_buf(), config),
            messages,
            states: Vec::new(),
            _stop: stop,
        }
    }

    impl Rig {
        async fn login(&mut self, user: &str) -> GreetdReply {
            let step = Step::Authenticate {
                username: user.to_owned(),
            };
            self.greetd.handle(step, None).await
        }

        async fn respond(&mut self, text: Option<&str>) -> GreetdReply {
            let secret = text.map(|t| Secret::from_bytes(t.as_bytes()).unwrap());
            self.greetd.handle(Step::Respond, secret).await
        }

        async fn start(&mut self) -> GreetdReply {
            let step = Step::Start {
                cmd: vec!["sway".to_owned()],
                env: vec!["A=b".to_owned()],
            };
            self.greetd.handle(step, None).await
        }

        async fn cancel(&mut self) -> GreetdReply {
            self.greetd.handle(Step::Cancel, None).await
        }

        /// Processes the next thing greetd (or the deadline) brings.
        async fn pump(&mut self) {
            let inbound = timeout(Duration::from_secs(5), next_inbound(&mut self.greetd.link))
                .await
                .expect("nothing came from greetd");
            self.greetd.inbound(inbound).await;
        }

        fn phase(&self) -> GreetdPhase {
            self.greetd.reducer.phase()
        }

        fn state(&self) -> GreetdState {
            self.greetd.reducer.snapshot()
        }

        /// Everything published so far.
        fn published(&mut self) -> &[GreetdState] {
            while let Ok(message) = self.messages.try_recv() {
                if let Bus::Publish(channel, value) = message.kind {
                    assert_eq!(channel, STATE);
                    self.states.push(serde_json::from_value(value).unwrap());
                }
            }
            &self.states
        }

        fn phases(&mut self) -> Vec<GreetdPhase> {
            self.published().iter().map(|s| s.phase).collect()
        }
    }

    #[test]
    fn a_login_with_one_prompt_goes_to_done() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());

            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            assert!(
                matches!(peer.request().await, Request::CreateSession { username } if username == "yago")
            );
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Prompting);
            assert_eq!(rig.state().message.as_deref(), Some("Password:"));

            assert!(rig.respond(Some(SECRET)).await.ok);
            assert!(is_response(&peer.request().await, Some(SECRET)));
            peer.send(Response::Success).await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Ready);

            // What is run is greetd's business: it gets the command as given.
            assert!(rig.start().await.ok);
            match peer.request().await {
                Request::StartSession { cmd, env } => {
                    assert_eq!(cmd, ["sway"]);
                    assert_eq!(env, ["A=b"]);
                }
                _ => panic!("expected StartSession"),
            }
            peer.send(Response::Success).await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Done);

            assert_eq!(
                rig.phases(),
                [
                    GreetdPhase::Idle,
                    GreetdPhase::Creating,
                    GreetdPhase::Prompting,
                    GreetdPhase::Responding,
                    GreetdPhase::Ready,
                    GreetdPhase::Done,
                ]
            );
            // Nothing moves after done.
            let reply = rig.login("yago").await;
            assert!(!reply.ok && reply.error.is_some());
        });
    }

    #[test]
    fn a_login_with_two_prompts_asks_twice() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            peer.request().await;
            peer.prompt(AuthMessageType::Visible, "Code:").await;
            rig.pump().await;
            assert_eq!(rig.state().message_type.as_deref(), Some("visible"));

            assert!(rig.respond(Some("123456")).await.ok);
            assert!(is_response(&peer.request().await, Some("123456")));
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Prompting);
            assert_eq!(rig.state().message.as_deref(), Some("Password:"));

            // An empty answer is not an absent one, and neither is refused.
            assert!(rig.respond(None).await.ok);
            assert!(is_response(&peer.request().await, None));
            peer.send(Response::Success).await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Ready);
        });
    }

    #[test]
    fn a_wrong_password_returns_to_idle_and_allows_another_try_on_the_same_connection() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            peer.request().await;
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert!(rig.respond(Some(SECRET)).await.ok);
            peer.request().await;
            peer.send(Response::Error {
                error_type: ErrorType::AuthError,
                description: "Authentication failed".to_owned(),
            })
            .await;
            rig.pump().await;
            let state = rig.state();
            assert_eq!(state.phase, GreetdPhase::Idle);
            assert_eq!(state.error_type.as_deref(), Some("auth_error"));
            assert_eq!(state.message.as_deref(), Some("Authentication failed"));

            // The connection is still good: the second try needs no new one.
            assert!(rig.login("yago").await.ok);
            assert!(matches!(
                peer.request().await,
                Request::CreateSession { .. }
            ));
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Prompting);
            assert_eq!(rig.state().error_type, None);
        });
    }

    #[test]
    fn an_info_message_is_answered_with_an_empty_response() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            peer.request().await;
            peer.prompt(AuthMessageType::Info, "Touch the sensor").await;
            rig.pump().await;
            assert!(is_response(&peer.request().await, None));
            assert_eq!(rig.phase(), GreetdPhase::Responding);
            assert_eq!(rig.state().message.as_deref(), Some("Touch the sensor"));
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Prompting);
        });
    }

    #[test]
    fn cancel_while_a_reply_is_in_flight_drops_the_late_replies() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            peer.request().await;

            // greetd has not answered CreateSession yet.
            assert!(rig.cancel().await.ok);
            assert_eq!(rig.phase(), GreetdPhase::Idle);
            assert!(matches!(peer.request().await, Request::CancelSession));

            // A new login starts at once, on the same connection.
            assert!(rig.login("yago").await.ok);
            assert!(matches!(
                peer.request().await,
                Request::CreateSession { .. }
            ));

            // Replies come in order: the cancelled create's, the cancel's, the new create's.
            peer.prompt(AuthMessageType::Secret, "stale prompt").await;
            peer.send(Response::Success).await;
            peer.prompt(AuthMessageType::Secret, "fresh prompt").await;
            for _ in 0..3 {
                rig.pump().await;
            }
            assert_eq!(rig.phase(), GreetdPhase::Prompting);
            assert_eq!(rig.state().message.as_deref(), Some("fresh prompt"));
            assert!(
                rig.published()
                    .iter()
                    .all(|s| s.message.as_deref() != Some("stale prompt"))
            );

            // Cancelling an idle conversation is refused.
            assert!(rig.cancel().await.ok);
            assert!(!rig.cancel().await.ok);
        });
    }

    #[test]
    fn a_closed_socket_in_any_phase_returns_to_idle_and_the_next_login_reconnects() {
        local_test(async || {
            for phase in [
                GreetdPhase::Creating,
                GreetdPhase::Prompting,
                GreetdPhase::Responding,
                GreetdPhase::Ready,
            ] {
                let fake = Fake::new();
                let mut rig = rig(&fake.path, config());
                assert!(rig.login("yago").await.ok);
                let mut peer = fake.accept().await;
                peer.request().await;
                if phase != GreetdPhase::Creating {
                    peer.prompt(AuthMessageType::Secret, "Password:").await;
                    rig.pump().await;
                }
                if phase == GreetdPhase::Responding {
                    assert!(rig.respond(Some(SECRET)).await.ok);
                    peer.request().await;
                }
                if phase == GreetdPhase::Ready {
                    assert!(rig.respond(Some(SECRET)).await.ok);
                    peer.request().await;
                    peer.send(Response::Success).await;
                    rig.pump().await;
                }
                assert_eq!(rig.phase(), phase);

                drop(peer);
                rig.pump().await;
                let state = rig.state();
                assert_eq!(state.phase, GreetdPhase::Idle, "{phase:?}");
                assert_eq!(state.error_type.as_deref(), Some("error"), "{phase:?}");
                assert!(rig.greetd.link.is_none());

                // The next authenticate connects again.
                assert!(rig.login("yago").await.ok);
                let mut again = fake.accept().await;
                assert!(matches!(
                    again.request().await,
                    Request::CreateSession { .. }
                ));
            }
        });
    }

    #[test]
    fn a_session_that_started_stays_done_when_greetd_closes_the_socket() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            peer.request().await;
            peer.send(Response::Success).await;
            rig.pump().await;
            assert!(rig.start().await.ok);
            peer.request().await;
            drop(peer);
            rig.pump().await;
            assert_eq!(rig.phase(), GreetdPhase::Done);
        });
    }

    /// Runs a login up to a pending request and lets `spoil` do something awful to the connection.
    async fn survives(spoil: impl AsyncFnOnce(Peer) -> Peer, config: Config) {
        let fake = Fake::new();
        let mut rig = rig(&fake.path, config);
        assert!(rig.login("yago").await.ok);
        let mut peer = fake.accept().await;
        peer.request().await;
        let peer = spoil(peer).await;
        rig.pump().await;
        assert_eq!(rig.state().phase, GreetdPhase::Idle);
        assert!(rig.greetd.link.is_none());
        drop(peer);

        // And a clean login follows.
        assert!(rig.login("yago").await.ok);
        let mut peer = fake.accept().await;
        peer.request().await;
        peer.prompt(AuthMessageType::Secret, "Password:").await;
        rig.pump().await;
        assert_eq!(rig.phase(), GreetdPhase::Prompting);
    }

    #[test]
    fn garbage_in_a_well_formed_frame_ends_the_connection() {
        local_test(async || {
            survives(
                async |mut peer| {
                    let junk = b"{\"type\":\"nonsense\"}";
                    let mut frame = (junk.len() as u32).to_ne_bytes().to_vec();
                    frame.extend_from_slice(junk);
                    peer.raw(&frame).await;
                    peer
                },
                config(),
            )
            .await;
        });
    }

    #[test]
    fn bytes_that_are_not_json_end_the_connection() {
        local_test(async || {
            survives(
                async |mut peer| {
                    let mut frame = 5u32.to_ne_bytes().to_vec();
                    frame.extend_from_slice(b"\xff\xfe\x00\x01x");
                    peer.raw(&frame).await;
                    peer
                },
                config(),
            )
            .await;
        });
    }

    #[test]
    fn an_oversized_frame_is_refused_before_it_is_read() {
        local_test(async || {
            survives(
                async |mut peer| {
                    peer.raw(&u32::MAX.to_ne_bytes()).await;
                    peer
                },
                config(),
            )
            .await;
        });
    }

    #[test]
    fn half_a_frame_and_then_a_close_ends_the_connection() {
        local_test(async || {
            survives(
                async |mut peer| {
                    let mut frame = 40u32.to_ne_bytes().to_vec();
                    frame.extend_from_slice(b"{\"type\":");
                    peer.raw(&frame).await;
                    drop(peer);
                    // A stand-in so that the helper has something to drop.
                    Peer(UnixStream::pair().unwrap().0)
                },
                config(),
            )
            .await;
        });
    }

    #[test]
    fn a_greetd_that_never_answers_times_out_and_the_next_login_reconnects() {
        local_test(async || {
            let short = Config {
                reply: Duration::from_millis(150),
                ..config()
            };
            // Stalls in the middle of a frame, which also must not hold anything up.
            survives(
                async |mut peer| {
                    let mut frame = 40u32.to_ne_bytes().to_vec();
                    frame.extend_from_slice(b"{\"type\":");
                    peer.raw(&frame).await;
                    peer
                },
                short,
            )
            .await;
            survives(async |peer| peer, short).await;
        });
    }

    #[test]
    fn an_unreachable_socket_is_a_refused_login_not_a_hang() {
        local_test(async || {
            let dir = TempDir::new();
            let mut rig = rig(&dir.0.join("missing.sock"), config());
            let reply = rig.login("yago").await;
            assert!(!reply.ok && reply.error.is_some());
            assert_eq!(rig.phase(), GreetdPhase::Idle);
            assert!(rig.greetd.link.is_none());
            // Still refusing, still alive.
            assert!(!rig.respond(Some(SECRET)).await.ok);
            assert!(!rig.cancel().await.ok);
        });
    }

    #[test]
    fn commands_out_of_turn_are_refused_and_send_nothing() {
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            assert!(!rig.respond(Some(SECRET)).await.ok);
            assert!(!rig.start().await.ok);
            assert!(!rig.cancel().await.ok);
            // No login, no connection.
            assert!(rig.greetd.link.is_none());
            assert_eq!(rig.published().len(), 1);
        });
    }

    #[test]
    fn without_a_socket_the_service_stays_off() {
        use crate::runtime::testing;
        for socket in [None, Some(OsString::new())] {
            testing::run(async |mut h| {
                h.register(service_at(socket));
                h.subscribe("greetd.*");
                h.settle().await;
                let sent = [
                    (AUTHENTICATE, json!({"username": "yago"})),
                    (RESPOND, json!({"response": SECRET})),
                    (START, json!({"cmd": ["sway"], "env": []})),
                    (CANCEL, json!({})),
                ];
                for (i, (channel, args)) in sent.into_iter().enumerate() {
                    h.command(&format!("c{i}"), channel, args);
                }
                // Long enough for any timer that would be there to fire.
                h.advance(Duration::from_secs(600)).await;
                let received = h.received();
                let replies: Vec<_> = received
                    .iter()
                    .filter(|e| e.kind == splinter_ipc::MessageType::Reply)
                    .collect();
                assert_eq!(replies.len(), 4);
                for reply in replies {
                    assert_eq!(reply.payload["ok"], false);
                    assert!(
                        reply.payload["error"]
                            .as_str()
                            .unwrap()
                            .contains("GREETD_SOCK")
                    );
                }
                let states: Vec<_> = received
                    .iter()
                    .filter(|e| e.channel.as_deref() == Some(STATE))
                    .collect();
                assert_eq!(states.len(), 1);
                assert_eq!(states[0].payload["phase"], "idle");
            });
        }
    }

    // --- The response frame. ---

    #[test]
    fn the_response_frame_is_what_greetd_ipc_would_write() {
        local_test(async || {
            for text in [
                "",
                "hunter2",
                "quo\"te \\ back",
                "line\nbreak\r\ttab\u{8}\u{c}",
                "ctl\u{1}\u{1f}\u{7f}",
                "unicod\u{e9} \u{1f511} \u{10ffff}",
            ] {
                let body = response_body(text).unwrap();
                let mut frame = (body.len() as u32).to_ne_bytes().to_vec();
                frame.extend_from_slice(body.expose());
                let read = Request::read_from(&mut &frame[..]).await.unwrap();
                assert!(is_response(&read, Some(text)), "{text:?}");
                // And the same bytes as the crate's own writer.
                let mut theirs = Vec::new();
                Request::PostAuthMessageResponse {
                    response: Some(text.to_owned()),
                }
                .write_to(&mut theirs)
                .await
                .unwrap();
                assert_eq!(frame, theirs, "{text:?}");
            }
        });
    }

    #[test]
    fn the_response_buffer_is_sized_once() {
        let text = "a\"b\nc\u{1}\u{e9}";
        let size = RESPONSE_HEAD.len() + escaped_len(text) + RESPONSE_TAIL.len();
        let body = response_body(text).unwrap();
        assert_eq!(body.len(), size);
    }

    #[test]
    fn respond_arguments_land_in_a_secret() {
        let read = |value: serde_json::Value| RespondArgs::deserialize(&value).unwrap();
        assert!(read(json!({})).response.is_none());
        assert!(read(json!({"response": null})).response.is_none());
        match read(json!({"response": SECRET})).response {
            Some(Typed(Ok(secret))) => assert_eq!(secret.expose(), SECRET.as_bytes()),
            _ => panic!("expected the text"),
        }
        assert!(matches!(
            read(json!({"response": "a\u{0}b"})).response,
            Some(Typed(Err(_)))
        ));
        let long = "x".repeat(MAX_RESPONSE_TEXT + 1);
        assert!(matches!(
            read(json!({"response": long})).response,
            Some(Typed(Err(_)))
        ));
        let longest = "x".repeat(MAX_RESPONSE_TEXT);
        assert!(matches!(
            read(json!({"response": longest})).response,
            Some(Typed(Ok(_)))
        ));
    }

    // --- Logging. ---

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
        type Writer = Captured;

        fn make_writer(&'a self) -> Captured {
            self.clone()
        }
    }

    /// Installs, once for the test binary, a subscriber that keeps everything at TRACE. A global
    /// one, because a per-thread one loses events to call sites that other tests, running at the
    /// same time with no subscriber, have already cached as disabled. Every test of this module
    /// logs into it, so the check below covers all of their logins.
    fn capture() -> Captured {
        static CAPTURE: std::sync::OnceLock<Captured> = std::sync::OnceLock::new();
        CAPTURE
            .get_or_init(|| {
                let captured = Captured::default();
                let subscriber = tracing_subscriber::fmt()
                    .with_max_level(tracing::Level::TRACE)
                    .with_writer(captured.clone())
                    .with_ansi(false)
                    .finish();
                tracing::subscriber::set_global_default(subscriber)
                    .expect("another test installed a global subscriber");
                captured
            })
            .clone()
    }

    #[test]
    fn the_response_never_appears_in_tracing_output_at_trace_level() {
        let captured = capture();
        local_test(async || {
            let fake = Fake::new();
            let mut rig = rig(&fake.path, config());
            // Wrong password.
            assert!(rig.login("yago").await.ok);
            let mut peer = fake.accept().await;
            peer.request().await;
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert!(rig.respond(Some(SECRET)).await.ok);
            peer.request().await;
            peer.send(Response::Error {
                error_type: ErrorType::AuthError,
                description: "Authentication failed".to_owned(),
            })
            .await;
            rig.pump().await;
            // Then a response that meets a closed socket, and a refused one out of turn.
            assert!(rig.login("yago").await.ok);
            peer.request().await;
            peer.prompt(AuthMessageType::Secret, "Password:").await;
            rig.pump().await;
            assert!(rig.respond(Some(SECRET)).await.ok);
            drop(peer);
            rig.pump().await;
            assert!(!rig.respond(Some(SECRET)).await.ok);
            let shown = serde_json::to_string(&rig.published()).unwrap();
            assert!(!shown.contains(SECRET));
        });
        let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert!(
            log.contains("connection lost"),
            "the capture saw nothing: {log:?}"
        );
        assert!(!log.contains(SECRET), "{log}");
    }
}
