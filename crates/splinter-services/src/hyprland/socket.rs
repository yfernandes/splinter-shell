//! Hyprland's two sockets: finding them, reading events and asking questions.
//!
//! An instance has a directory `<base>/hypr/<signature>/` with two sockets:
//!
//! - `.socket2.sock` streams events, one `name>>data` line each, for as long as we stay connected.
//! - `.socket.sock` answers one request per connection and then closes it.
//!
//! Nothing here blocks: every request is its own short connection with a deadline, so a wedged
//! compositor costs the caller a timeout and nothing else.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use inotify::{Inotify, WatchMask};
use serde::de::DeserializeOwned;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::net::UnixStream;
use tokio::time::timeout;

use super::types::{Client, Monitor, Workspace};

const REQUEST_SOCKET: &str = ".socket.sock";
const EVENT_SOCKET: &str = ".socket2.sock";

/// Longest event line kept. Longer ones are dropped, so a stream without newlines can't grow the
/// buffer for ever. Titles are the longest thing in an event, and a few KiB is already a lot.
const MAX_LINE: usize = 64 * 1024;

/// Largest reply accepted to a request. `j/clients` with hundreds of windows is well below this.
const MAX_REPLY: usize = 8 * 1024 * 1024;

/// How long a socket gets to accept a connection when we only check that it is there.
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

fn timed_out(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("{what} timed out"))
}

/// Finds the instance directory.
///
/// Hyprland puts it under `$XDG_RUNTIME_DIR/hypr/<signature>/` and older versions under
/// `/tmp/hypr/<signature>/`, so both are tried, in that order.
///
/// `HYPRLAND_INSTANCE_SIGNATURE` is read once, when the process starts, and a restarted Hyprland
/// has a new signature. Our environment can't change, so when the configured directory has no
/// live socket the locator looks for another instance: if exactly one other directory answers,
/// that is the one that replaced ours and it is [adopted](Self::adopted). With two or more it
/// can't tell which is ours and stays put. In practice a real restart also ends our Wayland
/// connection, so this mostly matters to a service that outlives its compositor, or tests.
#[derive(Debug)]
pub struct Locator {
    /// Instance directories named by the environment, in order of preference.
    configured: Vec<PathBuf>,
    /// The `hypr` directories those live in, searched for a replacement.
    bases: Vec<PathBuf>,
    adopted: Option<PathBuf>,
    /// Whether the ambiguity was already reported.
    reported_ambiguity: bool,
}

impl Locator {
    /// Builds the locator from the environment's signature and the `hypr` directories to look in,
    /// see [`base_dirs`].
    pub fn new(signature: &str, bases: Vec<PathBuf>) -> Self {
        Self {
            configured: bases.iter().map(|base| base.join(signature)).collect(),
            bases,
            adopted: None,
            reported_ambiguity: false,
        }
    }

    /// Directories whose creation or removal means an instance may have appeared.
    pub fn bases(&self) -> &[PathBuf] {
        &self.bases
    }

    /// The directory taken over from a replaced instance, if any.
    pub fn adopted(&self) -> Option<&Path> {
        self.adopted.as_deref()
    }

    /// Returns an instance directory whose request socket accepts connections, if there is one.
    pub async fn locate(&mut self) -> Option<PathBuf> {
        let tried: Vec<PathBuf> = self
            .adopted
            .iter()
            .chain(&self.configured)
            .cloned()
            .collect();
        for dir in &tried {
            if alive(dir).await {
                return Some(dir.clone());
            }
        }

        let mut live = Vec::new();
        for dir in other_instances(&self.bases, &tried) {
            if alive(&dir).await {
                live.push(dir);
            }
        }
        match live.len() {
            0 => None,
            1 => {
                let dir = live.remove(0);
                tracing::info!("following the Hyprland instance in {}", dir.display());
                self.adopted = Some(dir.clone());
                Some(dir)
            }
            count => {
                if !std::mem::replace(&mut self.reported_ambiguity, true) {
                    tracing::warn!(
                        "{count} other Hyprland instances are running and none is ours; waiting"
                    );
                }
                None
            }
        }
    }
}

/// The `hypr` directories, in order of preference.
pub fn base_dirs(runtime_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if let Some(runtime) = runtime_dir {
        bases.push(runtime.join("hypr"));
    }
    bases.push(PathBuf::from("/tmp/hypr"));
    bases
}

/// Instance directories under `bases` that have both sockets and aren't in `known`.
fn other_instances(bases: &[PathBuf], known: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for base in bases {
        let Ok(entries) = std::fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if known.contains(&dir) || found.contains(&dir) {
                continue;
            }
            if dir.join(REQUEST_SOCKET).exists() && dir.join(EVENT_SOCKET).exists() {
                found.push(dir);
            }
        }
    }
    found.sort();
    found
}

/// Whether the instance's request socket accepts a connection.
async fn alive(dir: &Path) -> bool {
    matches!(
        timeout(PROBE_TIMEOUT, UnixStream::connect(dir.join(REQUEST_SOCKET))).await,
        Ok(Ok(_))
    )
}

/// Splits a byte stream into lines, whatever the chunks look like.
#[derive(Debug, Default)]
pub struct LineBuf {
    pending: Vec<u8>,
    /// The line being read was too long: skip its rest.
    skipping: bool,
}

impl LineBuf {
    /// Adds `chunk` and appends every line it completed to `out`, without the newline.
    pub fn push(&mut self, chunk: &[u8], out: &mut Vec<String>) {
        for piece in chunk.split_inclusive(|&byte| byte == b'\n') {
            let (body, complete) = match piece.split_last() {
                Some((b'\n', body)) => (body, true),
                _ => (piece, false),
            };
            if !self.skipping {
                if self.pending.len() + body.len() > MAX_LINE {
                    self.pending.clear();
                    self.skipping = true;
                } else {
                    self.pending.extend_from_slice(body);
                }
            }
            if complete {
                if !self.skipping {
                    out.push(String::from_utf8_lossy(&self.pending).into_owned());
                }
                self.pending.clear();
                self.skipping = false;
            }
        }
    }
}

/// A connection to `.socket2.sock`.
pub struct EventStream {
    stream: UnixStream,
    lines: LineBuf,
}

impl EventStream {
    /// Connects to the event socket of `dir`, within `limit`.
    pub async fn connect(dir: &Path, limit: Duration) -> io::Result<Self> {
        let stream = timeout(limit, UnixStream::connect(dir.join(EVENT_SOCKET)))
            .await
            .map_err(|_| timed_out("connecting to the event socket"))??;
        Ok(Self {
            stream,
            lines: LineBuf::default(),
        })
    }

    /// Waits for the next lines. `None` means Hyprland closed the stream.
    ///
    /// All the lines that one read completed come together, so a burst is one batch. Safe to use
    /// in `tokio::select!`: a half line stays buffered.
    pub async fn read_lines(&mut self) -> io::Result<Option<Vec<String>>> {
        let mut chunk = [0_u8; 4096];
        let mut lines = Vec::new();
        loop {
            self.stream.readable().await?;
            match self.stream.try_read(&mut chunk) {
                Ok(0) => return Ok(None),
                Ok(read) => {
                    self.lines.push(&chunk[..read], &mut lines);
                    if !lines.is_empty() {
                        return Ok(Some(lines));
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(err) => return Err(err),
            }
        }
    }
}

/// Sends `command` on `.socket.sock` of `dir` and returns the whole reply.
///
/// Connecting, sending and reading all count against `limit`.
pub async fn request(dir: &Path, command: &str, limit: Duration) -> io::Result<String> {
    timeout(limit, async {
        let stream = UnixStream::connect(dir.join(REQUEST_SOCKET)).await?;
        let mut sent = 0;
        let bytes = command.as_bytes();
        while sent < bytes.len() {
            stream.writable().await?;
            match stream.try_write(&bytes[sent..]) {
                Ok(count) => sent += count,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(err) => return Err(err),
            }
        }
        // Hyprland answers when it has read the request and closes the connection after.
        let mut reply = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            stream.readable().await?;
            match stream.try_read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    if reply.len() + read > MAX_REPLY {
                        return Err(io::Error::other("the reply is too large"));
                    }
                    reply.extend_from_slice(&chunk[..read]);
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(err) => return Err(err),
            }
        }
        Ok(String::from_utf8_lossy(&reply).into_owned())
    })
    .await
    .map_err(|_| timed_out("the request"))?
}

/// Runs a dispatch and tells whether Hyprland accepted it. `expression` goes through as it is.
///
/// Hyprland 0.55 and later evaluate it as Lua, for example `hl.dsp.focus({ workspace = 3 })`;
/// older versions took `workspace 3`. Which one applies is Hyprland's business, not ours.
pub async fn dispatch(dir: &Path, expression: &str, limit: Duration) -> Result<bool, io::Error> {
    let reply = request(dir, &format!("dispatch {expression}"), limit).await?;
    let ok = reply_is_ok(&reply);
    if !ok {
        tracing::warn!(
            "Hyprland refused the dispatch '{expression}': {}",
            reply.trim()
        );
    }
    Ok(ok)
}

/// Hyprland answers `ok` to what it carried out and an explanation to anything else.
fn reply_is_ok(reply: &str) -> bool {
    reply.starts_with("ok")
}

/// Waits until an instance directory may have appeared in one of `bases`, without waking up
/// meanwhile: one inotify watch, no timer. Returns on the first creation or move into a base.
///
/// Bases that don't exist can't be watched. If none does, or inotify isn't available, this waits
/// `fallback` instead, so a missing watch costs one rare wake-up and never a hang.
pub async fn wait_for_instance(bases: &[PathBuf], fallback: Duration) {
    match watch(bases) {
        Ok(Some(mut inotify)) => {
            let mut buffer = [0_u8; 1024];
            loop {
                let Ok(mut guard) = inotify.readable_mut().await else {
                    break;
                };
                match guard.try_io(|fd| {
                    fd.get_mut()
                        .read_events(&mut buffer)
                        .map(|events| events.count())
                }) {
                    Ok(Ok(0)) => {}
                    Ok(Ok(_)) => return,
                    Ok(Err(err)) => {
                        tracing::warn!("reading the Hyprland directory watch: {err}");
                        break;
                    }
                    Err(_would_block) => {}
                }
            }
        }
        Ok(None) => {}
        Err(err) => tracing::warn!("watching for Hyprland: {err}"),
    }
    tokio::time::sleep(fallback).await;
}

/// A watch on every base that exists, or `None` if none does.
fn watch(bases: &[PathBuf]) -> io::Result<Option<AsyncFd<Inotify>>> {
    let inotify = Inotify::init()?;
    let mut watches = inotify.watches();
    let mut any = false;
    for base in bases {
        match watches.add(base, WatchMask::CREATE | WatchMask::MOVED_TO) {
            Ok(_) => any = true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!("watching {}: {err}", base.display()),
        }
    }
    if !any {
        return Ok(None);
    }
    // SAFETY: `Inotify` owns its descriptor until the `AsyncFd` drops it, and the descriptor
    // never changes.
    let fd = unsafe { AsyncFd::register_with_interest(inotify, Interest::READABLE) }
        .map_err(io::Error::from)?;
    Ok(Some(fd))
}

/// What `hyprctl -j` shows: the state that events alone can't give, and that has to be asked for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub monitors: Vec<Monitor>,
    pub workspaces: Vec<Workspace>,
    pub clients: Vec<Client>,
    /// Class and title of the focused window; empty when nothing has focus.
    pub active_window: (String, String),
}

#[derive(serde::Deserialize, Default)]
struct ActiveWindowReply {
    #[serde(default)]
    class: String,
    #[serde(default)]
    title: String,
}

async fn query<T: DeserializeOwned>(dir: &Path, command: &str, limit: Duration) -> io::Result<T> {
    let reply = request(dir, command, limit).await?;
    serde_json::from_str(&reply)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("'{command}': {err}")))
}

/// Asks for everything at once, each question on a connection of its own.
pub async fn snapshot(dir: &Path, limit: Duration) -> io::Result<Snapshot> {
    let (monitors, workspaces, clients, active) = tokio::try_join!(
        query::<Vec<Monitor>>(dir, "j/monitors", limit),
        query::<Vec<Workspace>>(dir, "j/workspaces", limit),
        query::<Vec<Client>>(dir, "j/clients", limit),
        // `{}` when nothing has focus.
        query::<ActiveWindowReply>(dir, "j/activewindow", limit),
    )?;
    Ok(Snapshot {
        monitors,
        workspaces,
        clients,
        active_window: (active.class, active.title),
    })
}

#[cfg(test)]
mod tests {
    use super::fake;
    use super::*;

    fn lines(chunks: &[&[u8]]) -> Vec<String> {
        let mut buffer = LineBuf::default();
        let mut out = Vec::new();
        for chunk in chunks {
            buffer.push(chunk, &mut out);
        }
        out
    }

    #[test]
    fn configured_directories_try_the_runtime_dir_before_tmp() {
        let locator = Locator::new("abc", base_dirs(Some(Path::new("/run/user/1000"))));
        assert_eq!(
            locator.configured,
            [
                PathBuf::from("/run/user/1000/hypr/abc"),
                PathBuf::from("/tmp/hypr/abc")
            ]
        );
        let locator = Locator::new("abc", base_dirs(None));
        assert_eq!(locator.configured, [PathBuf::from("/tmp/hypr/abc")]);
    }

    #[test]
    fn a_line_split_across_reads_comes_out_whole() {
        assert_eq!(
            lines(&[b"workspace>>", b"2\nactivewin", b"dow>>kitty,", b"a,b\n"]),
            ["workspace>>2", "activewindow>>kitty,a,b"]
        );
        // The split can fall anywhere, even between the two characters of the delimiter.
        assert_eq!(lines(&[b"workspace>", b">3\n"]), ["workspace>>3"]);
    }

    #[test]
    fn several_lines_in_one_read_and_a_half_line_left_over() {
        let mut buffer = LineBuf::default();
        let mut out = Vec::new();
        buffer.push(b"a>>1\nb>>2\nc>>", &mut out);
        assert_eq!(out, ["a>>1", "b>>2"]);
        out.clear();
        buffer.push(b"3\n", &mut out);
        assert_eq!(out, ["c>>3"]);
    }

    #[test]
    fn empty_lines_and_invalid_utf8_do_not_break_the_stream() {
        assert_eq!(lines(&[b"\n\nok>>1\n"]), ["", "", "ok>>1"]);
        assert_eq!(lines(&[b"t>>\xff\n"]), ["t>>\u{fffd}"]);
    }

    #[test]
    fn an_overlong_line_is_dropped_and_the_next_one_read() {
        let mut long = vec![b'x'; MAX_LINE + 10];
        long.push(b'\n');
        long.extend_from_slice(b"ok>>1\n");
        assert_eq!(lines(&[&long]), ["ok>>1"]);

        // Also when the long line arrives in pieces.
        let piece = vec![b'x'; MAX_LINE / 2 + 1];
        assert_eq!(lines(&[&piece, &piece, &piece, b"\nok>>2\n"]), ["ok>>2"]);
    }

    #[test]
    fn only_ok_counts_as_accepted() {
        assert!(reply_is_ok("ok"));
        assert!(!reply_is_ok("Invalid dispatcher"));
        assert!(!reply_is_ok(""));
        assert!(!reply_is_ok("error: ok"));
    }

    #[test]
    fn instances_without_both_sockets_are_not_candidates() {
        let base =
            std::env::temp_dir().join(format!("splinter-hypr-others-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for (name, files) in [
            ("both", &[REQUEST_SOCKET, EVENT_SOCKET][..]),
            ("half", &[REQUEST_SOCKET][..]),
            ("empty", &[][..]),
            ("known", &[REQUEST_SOCKET, EVENT_SOCKET][..]),
        ] {
            let dir = base.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for file in files {
                std::fs::write(dir.join(file), b"").unwrap();
            }
        }
        let found = other_instances(
            std::slice::from_ref(&base),
            std::slice::from_ref(&base.join("known")),
        );
        assert_eq!(found, [base.join("both")]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn dispatch_reports_what_hyprland_answered() {
        let base = fake::TempDir::new("dispatch");
        let hypr = base.path().join("hypr");
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let hyprland = fake::Fake::start(&hypr, "sig");
                hyprland.reply("dispatch hl.dsp.window.close()", "ok");
                hyprland.reply("dispatch nonsense", "Invalid dispatcher");
                let dir = hyprland.dir.clone();
                let limit = Duration::from_secs(1);

                assert!(
                    dispatch(&dir, "hl.dsp.window.close()", limit)
                        .await
                        .unwrap()
                );
                assert!(!dispatch(&dir, "nonsense", limit).await.unwrap());
                // Passed through untouched, after the word `dispatch`.
                assert_eq!(
                    hyprland.requests(),
                    ["dispatch hl.dsp.window.close()", "dispatch nonsense"]
                );
            })
            .await;
    }

    #[tokio::test]
    async fn a_request_to_a_wedged_compositor_times_out_and_a_missing_one_errors() {
        let base = fake::TempDir::new("wedged");
        let hypr = base.path().join("hypr");
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let hyprland = fake::Fake::start(&hypr, "sig");
                hyprland.set_hang(true);
                let started = std::time::Instant::now();
                let err = request(&hyprland.dir, "j/monitors", Duration::from_millis(100))
                    .await
                    .unwrap_err();
                assert_eq!(err.kind(), io::ErrorKind::TimedOut);
                assert!(started.elapsed() < Duration::from_secs(1));

                let missing = base.path().join("nothing");
                assert!(
                    request(&missing, "j/monitors", Duration::from_secs(1))
                        .await
                        .is_err()
                );
            })
            .await;
    }

    #[tokio::test]
    async fn the_snapshot_reads_all_four_replies() {
        let base = fake::TempDir::new("snapshot");
        let hypr = base.path().join("hypr");
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let hyprland = fake::Fake::start(&hypr, "sig");
                let snapshot = snapshot(&hyprland.dir, Duration::from_secs(1))
                    .await
                    .unwrap();
                assert_eq!(snapshot.monitors[0].name, "DP-1");
                assert_eq!(snapshot.workspaces[0].windows, 1);
                assert_eq!(snapshot.clients[0].address, "0xaa");
                assert_eq!(
                    snapshot.active_window,
                    ("kitty".to_owned(), "shell".to_owned())
                );

                // Nothing focused: `{}`.
                hyprland.reply("j/activewindow", "{}");
                let snapshot = snapshot_again(&hyprland.dir).await;
                assert_eq!(snapshot.active_window, (String::new(), String::new()));

                // Not JSON: an error, not a panic.
                hyprland.reply("j/clients", "unknown request");
                assert!(
                    super::snapshot(&hyprland.dir, Duration::from_secs(1))
                        .await
                        .is_err()
                );
            })
            .await;
    }

    async fn snapshot_again(dir: &Path) -> Snapshot {
        super::snapshot(dir, Duration::from_secs(1)).await.unwrap()
    }

    #[tokio::test]
    async fn a_replacement_instance_is_followed_but_an_ambiguous_one_is_not() {
        let base = fake::TempDir::new("locate");
        let hypr = base.path().join("hypr");
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let mut locator = Locator::new("old", vec![hypr.clone()]);
                assert_eq!(locator.locate().await, None, "nothing running");

                let first = fake::Fake::start(&hypr, "new1");
                assert_eq!(locator.locate().await, Some(first.dir.clone()));
                assert_eq!(locator.adopted(), Some(first.dir.as_path()));

                // Two others, and the adopted one is still alive: it stays ours.
                let second = fake::Fake::start(&hypr, "new2");
                assert_eq!(locator.locate().await, Some(first.dir.clone()));

                // Without the adopted one, two candidates can't be told apart.
                drop(first);
                let mut fresh = Locator::new("old", vec![hypr.clone()]);
                let third = fake::Fake::start(&hypr, "new3");
                assert_eq!(fresh.locate().await, None);
                drop(third);
                assert_eq!(fresh.locate().await, Some(second.dir.clone()));

                // The configured one wins as soon as it is there.
                let ours = fake::Fake::start(&hypr, "old");
                assert_eq!(
                    Locator::new("old", vec![hypr.clone()]).locate().await,
                    Some(ours.dir.clone())
                );
            })
            .await;
    }
}

/// A fake Hyprland on real sockets in a temporary directory, for this module's tests and the
/// service's.
#[cfg(test)]
pub(super) mod fake {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use tokio::net::{UnixListener, UnixStream};
    use tokio::task::JoinHandle;

    pub(in crate::hyprland) struct TempDir(PathBuf);

    impl TempDir {
        pub(in crate::hyprland) fn new(tag: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "splinter-hypr-{tag}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(in crate::hyprland) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Default)]
    struct Shared {
        replies: RefCell<HashMap<String, String>>,
        requests: RefCell<Vec<String>>,
        hang: Cell<bool>,
        /// Connections that never get an answer, kept open.
        hung: RefCell<Vec<UnixStream>>,
        events: RefCell<Vec<UnixStream>>,
    }

    pub(in crate::hyprland) struct Fake {
        pub(in crate::hyprland) dir: PathBuf,
        shared: Rc<Shared>,
        tasks: Vec<JoinHandle<()>>,
    }

    impl Fake {
        /// Starts an instance named `signature` under `hypr`, with one monitor, one workspace and
        /// one window.
        pub(in crate::hyprland) fn start(hypr: &Path, signature: &str) -> Self {
            let dir = hypr.join(signature);
            std::fs::create_dir_all(&dir).unwrap();
            let shared = Rc::new(Shared::default());
            for (request, reply) in [
                (
                    "j/monitors",
                    r#"[{"id":0,"name":"DP-1","activeWorkspace":{"id":1,"name":"1"},"focused":true}]"#,
                ),
                (
                    "j/workspaces",
                    r#"[{"id":1,"name":"1","monitor":"DP-1","windows":1}]"#,
                ),
                (
                    "j/clients",
                    r#"[{"address":"0xaa","class":"kitty","title":"shell","workspace":{"id":1,"name":"1"},"monitor":0}]"#,
                ),
                (
                    "j/activewindow",
                    r#"{"address":"0xaa","class":"kitty","title":"shell"}"#,
                ),
                ("j/devices", r#"{"keyboards":[]}"#),
                ("j/descriptions", "[]"),
            ] {
                shared
                    .replies
                    .borrow_mut()
                    .insert(request.to_owned(), reply.to_owned());
            }
            // No binds registered yet.
            shared.replies.borrow_mut().insert(
                format!("repl {}", super::super::extras::LIST_LUA),
                "registry:".to_owned(),
            );

            let requests = UnixListener::bind(dir.join(super::REQUEST_SOCKET)).unwrap();
            let events = UnixListener::bind(dir.join(super::EVENT_SOCKET)).unwrap();
            let serving = Rc::clone(&shared);
            let answer = tokio::task::spawn_local(async move {
                while let Ok((stream, _)) = requests.accept().await {
                    tokio::task::spawn_local(serve(Rc::clone(&serving), stream));
                }
            });
            let streaming = Rc::clone(&shared);
            let accept = tokio::task::spawn_local(async move {
                while let Ok((stream, _)) = events.accept().await {
                    streaming.events.borrow_mut().push(stream);
                }
            });
            Self {
                dir,
                shared,
                tasks: vec![answer, accept],
            }
        }

        /// Sets the reply to an exact request. Unknown `dispatch` and `eval` requests get `ok`.
        pub(in crate::hyprland) fn reply(&self, request: &str, reply: &str) {
            self.shared
                .replies
                .borrow_mut()
                .insert(request.to_owned(), reply.to_owned());
        }

        pub(in crate::hyprland) fn requests(&self) -> Vec<String> {
            self.shared.requests.borrow().clone()
        }

        pub(in crate::hyprland) fn count(&self, request: &str) -> usize {
            self.shared
                .requests
                .borrow()
                .iter()
                .filter(|seen| *seen == request)
                .count()
        }

        /// Makes requests, from now on, never get an answer.
        pub(in crate::hyprland) fn set_hang(&self, hang: bool) {
            self.shared.hang.set(hang);
        }

        /// How many clients are on the event socket.
        pub(in crate::hyprland) fn event_clients(&self) -> usize {
            self.shared.events.borrow().len()
        }

        /// Writes to every client of the event socket, in the pieces given.
        pub(in crate::hyprland) async fn send(&self, bytes: &[u8]) {
            let streams: Vec<_> = std::mem::take(&mut *self.shared.events.borrow_mut());
            for stream in &streams {
                let mut sent = 0;
                while sent < bytes.len() {
                    stream.writable().await.unwrap();
                    match stream.try_write(&bytes[sent..]) {
                        Ok(count) => sent += count,
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(err) => panic!("fake event socket: {err}"),
                    }
                }
            }
            self.shared.events.borrow_mut().extend(streams);
        }

        /// Closes the event connections, as a Hyprland that went away would.
        pub(in crate::hyprland) fn close_events(&self) {
            self.shared.events.borrow_mut().clear();
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            for task in &self.tasks {
                task.abort();
            }
            self.shared.events.borrow_mut().clear();
            self.shared.hung.borrow_mut().clear();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    async fn serve(shared: Rc<Shared>, stream: UnixStream) {
        let mut buffer = [0_u8; 4096];
        let read = loop {
            if stream.readable().await.is_err() {
                return;
            }
            match stream.try_read(&mut buffer) {
                Ok(read) => break read,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        };
        let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
        shared.requests.borrow_mut().push(request.clone());
        if shared.hang.get() {
            shared.hung.borrow_mut().push(stream);
            return;
        }
        let reply = shared
            .replies
            .borrow()
            .get(&request)
            .cloned()
            .unwrap_or_else(|| {
                if request.starts_with("dispatch ") || request.starts_with("eval ") {
                    "ok".to_owned()
                } else {
                    "unknown request".to_owned()
                }
            });
        let mut sent = 0;
        while sent < reply.len() {
            if stream.writable().await.is_err() {
                return;
            }
            match stream.try_write(&reply.as_bytes()[sent..]) {
                Ok(count) => sent += count,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }
    }
}
