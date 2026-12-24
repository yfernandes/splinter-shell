//! The services-thread half: plugin processes, their pipes and the supervisor's timers.
//!
//! One task per launch owns the child from fork to reap. It frames and decodes stdout, writes
//! what the main thread hands it, copies stderr to the log, and walks TERM and KILL when the
//! process has to go. It decides nothing about SPP: that is [`super::Plugins`].
//!
//! # Bounds
//!
//! The channels to and from the main thread carry a bounded amount, so they need no capacity:
//!
//! - **stdout**: each decoded line holds [`UNITS`] permits until the main thread has handled it.
//!   Out of permits, the task stops reading, the pipe fills and the plugin's `write` blocks.
//! - **stdin**: the main thread sends one batch, and the next only after [`Event::Idle`] says it
//!   was written. What doesn't fit stays in the host's queue, which has the draft's limits.
//! - **stderr** and complaints about bad lines go through a [`Throttle`].

use std::collections::HashMap;
use std::fs::DirBuilder;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::pin::pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use calloop::ping::Ping;
use rustix::process::{Pid, Signal, getppid, kill_process_group, test_kill_process_group};
use splinter_ipc::plugin::codec::{CodecError, decode_line};
use splinter_ipc::plugin::{DecodeFailure, InstanceToken, Line, LineSplitter, Message};
use splinter_services::ctx::{ServiceCtx, ServiceResult};
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::{JoinSet, yield_now};
use tokio::time::{Instant, sleep, sleep_until, timeout};

/// Decoded lines one plugin may have waiting for the main thread. A long line counts as more, see
/// [`units`], so together they hold about one line of the maximum length.
const UNITS: u32 = 256;
const READ_CHUNK: usize = 64 * 1024;
/// Longer lines are parsed on a blocking thread, so that they don't hold up the other services.
const PARSE_INLINE: usize = 256 * 1024;
/// The longest stderr line that is logged.
const MAX_LOG_LINE: usize = 8 * 1024;
/// How long to wait for the pipes of a dead process group, and for a KILL to take effect.
const LEFTOVERS: Duration = Duration::from_secs(1);

/// The delays between asking a service to stop and forcing it.
#[derive(Debug, Clone, Copy)]
pub struct Grace {
    /// From `stop` to TERM.
    pub term: Duration,
    /// From TERM to KILL.
    pub kill: Duration,
}

/// Draft 1.2: 3 s, then another 2 s.
impl Default for Grace {
    fn default() -> Self {
        Self {
            term: Duration::from_secs(3),
            kill: Duration::from_secs(2),
        }
    }
}

/// One process to start.
#[derive(Debug)]
pub(super) struct Launch {
    pub token: InstanceToken,
    pub id: String,
    pub entry: PathBuf,
    pub package_dir: PathBuf,
    /// Created if missing.
    pub dirs: [PathBuf; 2],
    pub max_line: usize,
    pub grace: Grace,
}

/// Messages for stdin. Dropping the sender closes stdin.
pub(super) type Batches = UnboundedReceiver<Vec<Message>>;

#[derive(Debug)]
pub(super) enum Request {
    Launch(Launch, Batches),
    /// Send TERM after `grace` if the process is still there. Repeating it can only shorten it.
    End {
        token: InstanceToken,
        grace: Duration,
    },
    /// Replaces the one alarm.
    Alarm(Option<std::time::Instant>),
}

#[derive(Debug)]
pub(super) enum Event {
    Line {
        token: InstanceToken,
        line: Result<Message, DecodeFailure>,
        /// Held until the main thread is done with the line.
        permit: Option<OwnedSemaphorePermit>,
    },
    /// The last batch was written.
    Idle(InstanceToken),
    /// The process is reaped and its group is gone. The last event of an instance.
    Exited {
        token: InstanceToken,
        how: String,
    },
    Alarm,
}

/// Sends events and wakes the main loop for them.
#[derive(Clone)]
pub(super) struct Events {
    pub queue: UnboundedSender<Event>,
    pub ping: Ping,
}

impl Events {
    pub fn send(&self, event: Event) {
        // Fails only once the main thread is gone.
        if self.queue.send(event).is_ok() {
            self.ping.ping();
        }
    }
}

/// Runs until the services stop. [`super::Plugins::shutdown`] has ended every process by then; if
/// it hasn't, dropping the tasks kills their groups.
pub(super) async fn run(
    ctx: ServiceCtx,
    mut requests: UnboundedReceiver<Request>,
    events: Events,
) -> ServiceResult {
    let mut instances = JoinSet::new();
    let mut tokens = HashMap::new();
    let mut ends: HashMap<InstanceToken, UnboundedSender<Duration>> = HashMap::new();
    let mut alarm: Option<Instant> = None;
    let mut stopped = pin!(ctx.stopped());
    loop {
        tokio::select! {
            biased;
            () = &mut stopped => return Ok(()),
            Some(done) = instances.join_next_with_id(), if !instances.is_empty() => {
                let (task, how) = match done {
                    Ok((task, how)) => (task, how),
                    Err(err) => (err.id(), format!("supervising it failed: {err}")),
                };
                if let Some(token) = tokens.remove(&task) {
                    ends.remove(&token);
                    events.send(Event::Exited { token, how });
                }
            }
            request = requests.recv() => match request {
                Some(Request::Launch(launch, batches)) => {
                    let (end, ending) = unbounded_channel();
                    let token = launch.token;
                    ends.insert(token, end);
                    let task = instances.spawn_local(instance(launch, batches, ending, events.clone()));
                    tokens.insert(task.id(), token);
                }
                Some(Request::End { token, grace }) => {
                    if let Some(end) = ends.get(&token) {
                        let _ = end.send(grace);
                    }
                }
                Some(Request::Alarm(at)) => alarm = at.map(Instant::from_std),
                None => return Ok(()),
            },
            () = at(alarm), if alarm.is_some() => {
                alarm = None;
                events.send(Event::Alarm);
            }
        }
    }
}

async fn at(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// A process group with the plugin as its leader. Dropping it early kills the group.
struct Group {
    id: Pid,
    over: bool,
}

impl Group {
    fn signal(&self, signal: Signal) {
        // Fails when nothing is left in the group.
        let _ = kill_process_group(self.id, signal);
    }

    fn is_empty(&self) -> bool {
        test_kill_process_group(self.id).is_err()
    }

    /// Ends what the leader left behind: TERM, and KILL after `grace`.
    ///
    /// Nothing reports the end of a process that isn't our child, so this looks a few times, with
    /// growing pauses. It only does so while there are leftovers.
    async fn sweep(&mut self, grace: Duration) {
        for signal in [Signal::TERM, Signal::KILL] {
            if self.is_empty() {
                break;
            }
            self.signal(signal);
            let limit = if signal == Signal::TERM {
                grace
            } else {
                LEFTOVERS
            };
            let deadline = Instant::now() + limit;
            let mut pause = Duration::from_millis(5);
            while !self.is_empty() && Instant::now() < deadline {
                sleep(pause.min(deadline - Instant::now())).await;
                pause *= 2;
            }
        }
        self.over = true;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.over {
            self.signal(Signal::KILL);
        }
    }
}

struct Pipes {
    stdin: pipe::Sender,
    stdout: pipe::Receiver,
    stderr: pipe::Receiver,
}

/// Forks and execs. Must run on the services thread: see [`prepare_child`].
fn spawn(launch: &Launch) -> io::Result<(Child, Group, Pipes)> {
    for dir in &launch.dirs {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let mut command = Command::new(&launch.entry);
    command
        .current_dir(&launch.package_dir)
        .env("SPP_PLUGIN", &launch.id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let parent = rustix::process::getpid();
    // SAFETY: `prepare_child` only makes system calls and doesn't allocate, so it is fine between
    // fork and exec.
    unsafe { command.pre_exec(move || prepare_child(parent)) };
    let mut child = command.spawn()?;
    let id = child
        .id()
        .and_then(|id| Pid::from_raw(id.cast_signed()))
        .ok_or_else(|| io::Error::other("the process has no id"))?;
    let group = Group { id, over: false };
    let missing = || io::Error::other("a pipe is missing");
    let pipes = Pipes {
        stdin: pipe::Sender::from_owned_fd(
            child.stdin.take().ok_or_else(missing)?.into_owned_fd()?,
        )?,
        stdout: pipe::Receiver::from_owned_fd(
            child.stdout.take().ok_or_else(missing)?.into_owned_fd()?,
        )?,
        stderr: pipe::Receiver::from_owned_fd(
            child.stderr.take().ok_or_else(missing)?.into_owned_fd()?,
        )?,
    };
    Ok((child, group, pipes))
}

/// Runs in the child between fork and exec.
///
/// - The daemon blocks TERM, INT and HUP for its signalfd, and a child inherits the mask. Left
///   alone, a plugin would never see our TERM.
/// - The kernel kills the child when the daemon dies in any way, SIGKILL included. "Dies" means
///   the **thread** that forked, so plugins are only ever started from the services thread, which
///   lives until everything is stopped. It covers the plugin itself, not its own children.
fn prepare_child(parent: Pid) -> io::Result<()> {
    let mut none = MaybeUninit::uninit();
    // SAFETY: `sigemptyset` initializes the set before `sigprocmask` reads it.
    let unblocked = unsafe {
        libc::sigemptyset(none.as_mut_ptr());
        libc::sigprocmask(libc::SIG_SETMASK, none.as_ptr(), std::ptr::null_mut())
    };
    if unblocked != 0 {
        return Err(io::Error::last_os_error());
    }
    rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
    // The daemon may have died before the line above.
    if getppid() != Some(parent) {
        return Err(io::Error::from_raw_os_error(libc::ESRCH));
    }
    Ok(())
}

/// What happens when the deadline of an ending process passes.
#[derive(PartialEq)]
enum Step {
    Term,
    Kill,
    GiveUp,
}

/// One launch, from fork to reap. Returns how it ended, for the log.
async fn instance(
    launch: Launch,
    batches: Batches,
    mut ending: UnboundedReceiver<Duration>,
    events: Events,
) -> String {
    let (mut child, mut group, pipes) = match spawn(&launch) {
        Ok(spawned) => spawned,
        Err(err) => return format!("it could not be started: {err}"),
    };
    let name = launch.id.as_str();
    tracing::debug!(plugin = name, pid = group.id.as_raw_nonzero(), "started");

    let mut reader = pin!(read_stdout(&launch, pipes.stdout, &events));
    let mut errors = pin!(read_stderr(name, pipes.stderr));
    let mut writer = pin!(write_stdin(
        launch.token,
        name,
        pipes.stdin,
        batches,
        &events
    ));
    let (mut reading, mut logging, mut writing) = (true, true, true);
    let mut next = Step::Term;
    let mut deadline: Option<Instant> = None;
    let how = loop {
        tokio::select! {
            status = child.wait() => break match status {
                Ok(status) => status.to_string(),
                Err(err) => format!("waiting for it failed: {err}"),
            },
            Some(grace) = ending.recv() => {
                let wanted = Instant::now() + grace;
                if next == Step::Term {
                    deadline = Some(deadline.map_or(wanted, |set| set.min(wanted)));
                }
            }
            () = at(deadline) => match next {
                Step::Term => {
                    tracing::debug!(plugin = name, "still running, sending TERM");
                    group.signal(Signal::TERM);
                    next = Step::Kill;
                    deadline = Some(Instant::now() + launch.grace.kill);
                }
                Step::Kill => {
                    tracing::warn!(plugin = name, "ignored TERM, sending KILL");
                    group.signal(Signal::KILL);
                    next = Step::GiveUp;
                    deadline = Some(Instant::now() + LEFTOVERS);
                }
                Step::GiveUp => break "it is stuck in the kernel and survived KILL".to_owned(),
            },
            () = &mut reader, if reading => {
                reading = false;
                // Without stdout it can't take part any more. Give it the usual time to exit.
                if deadline.is_none() && next == Step::Term {
                    deadline = Some(Instant::now() + launch.grace.term);
                }
            }
            () = &mut errors, if logging => logging = false,
            () = &mut writer, if writing => writing = false,
        }
    };
    group.sweep(launch.grace.kill).await;
    // Every writer is dead, so the pipes end after what is left in them.
    let _ = timeout(LEFTOVERS, async {
        tokio::join!(
            async {
                if reading {
                    reader.await;
                }
            },
            async {
                if logging {
                    errors.await;
                }
            }
        )
    })
    .await;
    how
}

/// What a line of `len` bytes costs of a plugin's [`UNITS`]: at most all of them, for the longest.
fn units(len: usize) -> u32 {
    u32::try_from(1 + len / (64 * 1024))
        .unwrap_or(UNITS)
        .min(UNITS)
}

/// Reads one chunk. `None` at the end or on an error, which both mean the pipe is finished.
async fn read_chunk<'a>(pipe: &pipe::Receiver, chunk: &'a mut [u8]) -> Option<&'a [u8]> {
    loop {
        pipe.readable().await.ok()?;
        match pipe.try_read(chunk) {
            Ok(0) => return None,
            Ok(n) => return Some(&chunk[..n]),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => return None,
        }
    }
}

async fn read_stdout(launch: &Launch, pipe: pipe::Receiver, events: &Events) {
    let budget = Arc::new(Semaphore::new(UNITS as usize));
    let mut lines = LineSplitter::new(launch.max_line);
    let mut chunk = vec![0; READ_CHUNK];
    let mut complaints = Throttle::new(&launch.id, 10);
    while let Some(read) = read_chunk(&pipe, &mut chunk).await {
        for line in lines.push(read) {
            let (line, cost) = match line {
                Line::Complete(bytes) => {
                    let cost = units(bytes.len());
                    (decode(bytes, launch.max_line).await, cost)
                }
                Line::Oversize => (Err(CodecError::TooLong.into()), 1),
            };
            if let Err(failure) = &line {
                // The reason names no content.
                complaints.log(|| {
                    tracing::warn!(plugin = %launch.id, "bad line on stdout: {}", failure.error);
                });
            }
            let permit = budget.clone().acquire_many_owned(cost).await.ok();
            events.send(Event::Line {
                token: launch.token,
                line,
                permit,
            });
        }
        // A pipe that always has more is always ready, and would never let the others run.
        yield_now().await;
    }
}

async fn decode(bytes: Vec<u8>, max_line: usize) -> Result<Message, DecodeFailure> {
    if bytes.len() <= PARSE_INLINE {
        return decode_line(&bytes, max_line);
    }
    tokio::task::spawn_blocking(move || decode_line(&bytes, max_line))
        .await
        .unwrap_or_else(|_| Err(CodecError::NotJson.into()))
}

async fn read_stderr(id: &str, pipe: pipe::Receiver) {
    let mut lines = LineSplitter::new(MAX_LOG_LINE);
    let mut chunk = vec![0; MAX_LOG_LINE];
    let mut throttle = Throttle::new(id, 100);
    let mut log = |line: Line| {
        throttle.log(|| match line {
            Line::Complete(bytes) => {
                let text = printable(&String::from_utf8_lossy(&bytes));
                tracing::info!(plugin = %id, "stderr: {text}");
            }
            Line::Oversize => {
                tracing::info!(plugin = %id, "stderr: (skipped a line over {MAX_LOG_LINE} bytes)");
            }
        });
    };
    while let Some(read) = read_chunk(&pipe, &mut chunk).await {
        lines.push(read).into_iter().for_each(&mut log);
        yield_now().await;
    }
    // A last line without a newline.
    lines.push(b"\n").into_iter().for_each(&mut log);
}

/// Text from a plugin as one log line: no control characters, so it can't fake other lines.
pub(super) fn printable(text: &str) -> String {
    text.trim_end()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Writes batches until the main thread drops its end, then closes stdin by returning.
async fn write_stdin(
    token: InstanceToken,
    id: &str,
    pipe: pipe::Sender,
    mut batches: Batches,
    events: &Events,
) {
    while let Some(batch) = batches.recv().await {
        for message in batch {
            if let Err(err) = write_all(&pipe, &message.encode_line()).await {
                tracing::debug!(plugin = id, "stdin is closed: {err}");
                return;
            }
        }
        events.send(Event::Idle(token));
    }
}

async fn write_all(pipe: &pipe::Sender, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        pipe.writable().await?;
        match pipe.try_write(bytes) {
            Ok(n) => bytes = &bytes[n..],
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Lets `limit` log lines per second through, and says how many it held back.
struct Throttle<'a> {
    id: &'a str,
    limit: u32,
    window: Instant,
    used: u32,
    skipped: u64,
}

impl<'a> Throttle<'a> {
    fn new(id: &'a str, limit: u32) -> Self {
        Self {
            id,
            limit,
            window: Instant::now(),
            used: 0,
            skipped: 0,
        }
    }

    fn log(&mut self, write: impl FnOnce()) {
        if self.window.elapsed() >= Duration::from_secs(1) {
            self.window = Instant::now();
            self.used = 0;
            self.report();
        }
        if self.used < self.limit {
            self.used += 1;
            write();
        } else {
            self.skipped += 1;
        }
    }

    fn report(&mut self) {
        if self.skipped > 0 {
            let skipped = std::mem::take(&mut self.skipped);
            tracing::warn!(
                plugin = self.id,
                "too much output, {skipped} lines not logged"
            );
        }
    }
}

impl Drop for Throttle<'_> {
    fn drop(&mut self) {
        self.report();
    }
}
