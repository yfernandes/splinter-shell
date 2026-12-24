//! `splinter-shell ctl`: `get`, `sub` and `cmd` against a running shell's bus socket.
//! Spec: `docs/sdk.md` → CLI.
//!
//! A blocking client over `std::os::unix::net`: one connection per invocation, newline-delimited
//! envelope v1.
//!
//! # `get`
//!
//! The bus has no request for a channel's current value. `get` subscribes, which makes the
//! broker replay the cached last value at once, and prints the first event. The broker never
//! acknowledges a subscription, so the three outcomes are told apart like this:
//!
//! - an `error` reply (`unknown_channel`): the channel doesn't exist;
//! - an event: the value;
//! - nothing within [`GET_WAIT`]: the channel exists but has no value yet.
//!
//! `get` accepts a `prefix.*` pattern too and prints the first replayed event.

use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use splinter_ipc::{Envelope, ErrorCode, ErrorPayload, MessageType};

use crate::cli::{Ctl, CtlAction};
use crate::config::paths::{self, Env};

/// How long `get` waits for the replayed value before concluding there is none yet.
const GET_WAIT: Duration = Duration::from_millis(750);
/// How long `cmd` waits for the reply.
const CMD_WAIT: Duration = Duration::from_secs(5);
/// The same for `session.lock`. Hyprland confirms a lock after 5 s if an output can't draw it, as
/// when another TTY is in front.
const LOCK_WAIT: Duration = Duration::from_secs(10);
/// The most bytes of one line from the shell.
const MAX_LINE: u64 = 16 << 20;

#[derive(Debug)]
pub enum CtlError {
    Message(String),
    /// Whoever reads our output went away (SIGPIPE is ignored, so it shows as a write error).
    OutputClosed,
}

impl fmt::Display for CtlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::OutputClosed => f.write_str("output closed"),
        }
    }
}

impl From<io::Error> for CtlError {
    fn from(err: io::Error) -> Self {
        Self::Message(err.to_string())
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, CtlError> {
    Err(CtlError::Message(message.into()))
}

/// Runs a `ctl` invocation against the process environment and prints to stdout.
pub fn run(ctl: &Ctl) -> Result<(), CtlError> {
    let env = Env::from_process()?;
    let socket = find_socket(
        ctl.app_id.as_deref(),
        std::env::var_os("SPLINTER_SOCKET").as_deref(),
        &env,
    )?;
    let stdout = io::stdout();
    let pretty = stdout.is_terminal() && !ctl.json;
    match execute(&socket, &ctl.action, pretty, &mut stdout.lock()) {
        // `splinter-shell ctl sub ... | head`: not an error.
        Err(CtlError::OutputClosed) => Ok(()),
        other => other,
    }
}

/// Picks the socket: `--app-id`, else `$SPLINTER_SOCKET`, else the only live one under
/// `$XDG_RUNTIME_DIR/*/ipc.sock`.
pub fn find_socket(
    app_id: Option<&str>,
    env_socket: Option<&std::ffi::OsStr>,
    env: &Env,
) -> Result<PathBuf, CtlError> {
    if let Some(app_id) = app_id {
        if app_id.is_empty() || app_id.contains('/') {
            return fail(format!("invalid app id `{app_id}`"));
        }
        return Ok(paths::socket_path(env, app_id));
    }
    if let Some(path) = env_socket.filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let Some(runtime) = env.xdg_runtime_dir.as_deref().filter(|p| !p.is_empty()) else {
        return fail(
            "no shell found: pass --app-id or set $SPLINTER_SOCKET ($XDG_RUNTIME_DIR is unset)",
        );
    };
    let runtime = Path::new(runtime);
    let mut found = Vec::new();
    let entries = fs::read_dir(runtime)
        .map_err(|e| CtlError::Message(format!("reading {}: {e}", runtime.display())))?;
    for entry in entries.flatten() {
        let path = entry.path().join("ipc.sock");
        let is_socket = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket());
        // A crashed shell leaves its socket file behind; only a live one counts.
        if is_socket && UnixStream::connect(&path).is_ok() {
            found.push(path);
        }
    }
    found.sort();
    match found.len() {
        0 => fail(format!(
            "no running shell: no live ipc.sock under {} (pass --app-id or set $SPLINTER_SOCKET)",
            runtime.display()
        )),
        1 => Ok(found.remove(0)),
        _ => {
            let list: Vec<String> = found
                .iter()
                .filter_map(|p| p.parent()?.file_name()?.to_str().map(str::to_owned))
                .collect();
            fail(format!(
                "several shells are running ({}): pass --app-id",
                list.join(", ")
            ))
        }
    }
}

/// Connects to `socket` and runs `action`, printing to `out`.
///
/// `pretty` indents the JSON of `get` and `cmd`; `sub` always prints one compact line per event.
pub fn execute(
    socket: &Path,
    action: &CtlAction,
    pretty: bool,
    out: &mut dyn Write,
) -> Result<(), CtlError> {
    let stream = UnixStream::connect(socket)
        .map_err(|e| CtlError::Message(format!("connecting to {}: {e}", socket.display())))?;
    let mut conn = Conn {
        reader: BufReader::new(stream.try_clone()?),
        writer: stream,
    };
    match action {
        CtlAction::Get { channel } => get(&mut conn, channel, pretty, out),
        CtlAction::Sub { channel } => sub(&mut conn, channel, out),
        CtlAction::Cmd { channel, payload } => {
            cmd(&mut conn, channel, payload.as_deref(), pretty, out)
        }
        // A bus command rather than SIGHUP, so a config that doesn't load comes back as an error.
        CtlAction::Reload => cmd(&mut conn, "shell.reload", None, pretty, out),
    }
}

struct Conn {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Conn {
    fn send(&mut self, envelope: &Envelope) -> Result<(), CtlError> {
        let mut line = envelope
            .encode_string()
            .map_err(|e| CtlError::Message(format!("bad request: {e}")))?;
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .map_err(|e| CtlError::Message(format!("writing to the shell: {e}")))
    }

    /// Reads the next envelope. `Ok(None)` is end of stream or the read timing out.
    fn next(&mut self) -> Result<Option<Envelope>, CtlError> {
        loop {
            let mut line = String::new();
            let read = (&mut self.reader).take(MAX_LINE).read_line(&mut line);
            match read {
                Ok(0) => return Ok(None),
                Ok(_) if !line.ends_with('\n') => return fail("line from the shell is too long"),
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) => return fail(format!("reading from the shell: {e}")),
            }
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(envelope) = Envelope::parse_str(line.trim_end()) {
                return Ok(Some(envelope));
            }
        }
    }

    fn wait(&mut self, timeout: Option<Duration>) -> Result<(), CtlError> {
        self.writer.set_read_timeout(timeout)?;
        Ok(())
    }
}

fn error_text(payload: &Value) -> String {
    match serde_json::from_value::<ErrorPayload>(payload.clone()) {
        Ok(ErrorPayload { code, message }) => {
            let code = match code {
                ErrorCode::BadRequest => "bad_request",
                ErrorCode::UnsupportedVersion => "unsupported_version",
                ErrorCode::UnknownChannel => "unknown_channel",
                ErrorCode::UnknownCommand => "unknown_command",
                ErrorCode::HandlerNotRegistered => "handler_not_registered",
                ErrorCode::InvalidPayload => "invalid_payload",
                ErrorCode::Internal => "internal",
            };
            format!("{code}: {message}")
        }
        Err(_) => payload.to_string(),
    }
}

fn subscribe_envelope(id: &str, channel: &str) -> Envelope {
    let mut envelope = Envelope::new(MessageType::Subscribe);
    envelope.id = Some(id.to_owned());
    envelope.channel = Some(channel.to_owned());
    envelope
}

fn render(value: &Value, pretty: bool) -> String {
    let text = if pretty {
        serde_json::to_string_pretty(value)
    } else {
        serde_json::to_string(value)
    };
    text.unwrap_or_default()
}

fn write_line(out: &mut dyn Write, text: &str) -> Result<(), CtlError> {
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Err(CtlError::OutputClosed),
        Err(e) => fail(format!("writing output: {e}")),
    }
}

fn get(conn: &mut Conn, channel: &str, pretty: bool, out: &mut dyn Write) -> Result<(), CtlError> {
    conn.send(&subscribe_envelope("get", channel))?;
    conn.wait(Some(GET_WAIT))?;
    // The deadline covers the whole wait, not each read.
    let deadline = std::time::Instant::now() + GET_WAIT;
    loop {
        match conn.next()? {
            Some(envelope) => match envelope.kind {
                MessageType::Event => return write_line(out, &render(&envelope.payload, pretty)),
                MessageType::Error => return fail(error_text(&envelope.payload)),
                _ => {}
            },
            None => return fail(format!("`{channel}` has no value yet")),
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return fail(format!("`{channel}` has no value yet"));
        }
        conn.wait(Some(left))?;
    }
}

fn sub(conn: &mut Conn, channel: &str, out: &mut dyn Write) -> Result<(), CtlError> {
    conn.send(&subscribe_envelope("sub", channel))?;
    conn.wait(None)?;
    // A pattern can match many channels, so say which one an event is from; an exact channel
    // prints the bare payload.
    let wildcard = channel.ends_with(".*");
    while let Some(envelope) = conn.next()? {
        match envelope.kind {
            MessageType::Event => {
                let value = if wildcard {
                    serde_json::json!({ "channel": envelope.channel, "payload": envelope.payload })
                } else {
                    envelope.payload
                };
                write_line(out, &render(&value, false))?;
            }
            MessageType::Error => return fail(error_text(&envelope.payload)),
            _ => {}
        }
    }
    Ok(())
}

/// How long `cmd` waits for the reply on `channel`.
fn cmd_wait(channel: &str) -> Duration {
    match channel {
        "session.lock" => LOCK_WAIT,
        _ => CMD_WAIT,
    }
}

fn cmd(
    conn: &mut Conn,
    channel: &str,
    payload: Option<&str>,
    pretty: bool,
    out: &mut dyn Write,
) -> Result<(), CtlError> {
    let payload = match payload {
        Some(text) => serde_json::from_str(text)
            .map_err(|e| CtlError::Message(format!("the payload is not valid JSON: {e}")))?,
        None => serde_json::json!({}),
    };
    let mut envelope = Envelope::new(MessageType::Command);
    envelope.id = Some("cmd".into());
    envelope.channel = Some(channel.to_owned());
    envelope.payload = payload;
    conn.send(&envelope)?;
    conn.wait(Some(cmd_wait(channel)))?;
    while let Some(reply) = conn.next()? {
        if reply.id.as_deref() != Some("cmd") {
            continue;
        }
        match reply.kind {
            MessageType::Reply => return write_line(out, &render(&reply.payload, pretty)),
            MessageType::Error => return fail(error_text(&reply.payload)),
            _ => {}
        }
    }
    fail("no reply from the shell")
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread::JoinHandle;

    use serde_json::json;

    use super::*;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// A scratch directory removed on drop.
    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "ctl-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn socket(&self, name: &str) -> (UnixListener, PathBuf) {
            fs::create_dir_all(self.0.join(name)).unwrap();
            let path = self.0.join(name).join("ipc.sock");
            (UnixListener::bind(&path).unwrap(), path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Serves one connection: reads one line, hands it to `script` along with the stream.
    fn serve(
        listener: UnixListener,
        script: impl FnOnce(Envelope, &mut UnixStream) + Send + 'static,
    ) -> JoinHandle<()> {
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            script(Envelope::parse_str(line.trim_end()).unwrap(), &mut stream);
        })
    }

    fn send(
        stream: &mut UnixStream,
        kind: MessageType,
        id: Option<&str>,
        channel: Option<&str>,
        payload: Value,
    ) {
        let mut envelope = Envelope::new(kind);
        envelope.id = id.map(str::to_owned);
        envelope.channel = channel.map(str::to_owned);
        envelope.payload = payload;
        writeln!(stream, "{}", envelope.encode_string().unwrap()).unwrap();
    }

    fn run_action(path: &Path, action: CtlAction, pretty: bool) -> (Result<(), CtlError>, String) {
        let mut out = Vec::new();
        let result = execute(path, &action, pretty, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    fn get_action(channel: &str) -> CtlAction {
        CtlAction::Get {
            channel: channel.into(),
        }
    }

    /// Hyprland's own limit is 5 s.
    #[test]
    fn a_lock_gets_longer_than_the_compositor_takes() {
        assert!(cmd_wait("session.lock") > Duration::from_secs(5));
        assert_eq!(cmd_wait("session.unlock"), CMD_WAIT);
    }

    #[test]
    fn get_prints_the_first_event_compact_or_pretty() {
        for (pretty, expected) in [(false, "{\"a\":1}\n"), (true, "{\n  \"a\": 1\n}\n")] {
            let dir = Dir::new();
            let (listener, path) = dir.socket("app");
            let server = serve(listener, |request, stream| {
                assert_eq!(request.kind, MessageType::Subscribe);
                assert_eq!(request.channel.as_deref(), Some("system.cpu"));
                send(
                    stream,
                    MessageType::Event,
                    None,
                    Some("system.cpu"),
                    json!({"a": 1}),
                );
                send(
                    stream,
                    MessageType::Event,
                    None,
                    Some("system.cpu"),
                    json!({"a": 2}),
                );
            });
            let (result, out) = run_action(&path, get_action("system.cpu"), pretty);
            result.unwrap();
            assert_eq!(out, expected);
            server.join().unwrap();
        }
    }

    #[test]
    fn get_reports_an_unknown_channel_as_an_error() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            send(
                stream,
                MessageType::Error,
                request.id.as_deref(),
                None,
                json!({"code": "unknown_channel", "message": "unknown subscription channel 'nope.x'"}),
            );
        });
        let (result, out) = run_action(&path, get_action("nope.x"), false);
        let err = result.unwrap_err().to_string();
        assert!(err.contains("unknown_channel"), "{err}");
        assert!(out.is_empty());
        server.join().unwrap();
    }

    #[test]
    fn get_tells_no_value_yet_from_unknown_channel() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |_, stream| {
            // A known channel without a cached value: the shell stays silent. Keep the
            // connection open past the wait.
            let mut sink = [0u8; 1];
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = stream.read(&mut sink);
        });
        let started = std::time::Instant::now();
        let (result, out) = run_action(&path, get_action("system.cpu"), false);
        let err = result.unwrap_err().to_string();
        assert!(err.contains("no value yet"), "{err}");
        assert!(!err.contains("unknown_channel"));
        assert!(out.is_empty());
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(server);
    }

    #[test]
    fn sub_prints_one_compact_line_per_event_until_the_shell_closes() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            assert_eq!(request.channel.as_deref(), Some("system.cpu"));
            for n in 1..=3 {
                send(
                    stream,
                    MessageType::Event,
                    None,
                    Some("system.cpu"),
                    json!({"n": n}),
                );
            }
        });
        let action = CtlAction::Sub {
            channel: "system.cpu".into(),
        };
        // `pretty` has no effect on sub.
        let (result, out) = run_action(&path, action, true);
        result.unwrap();
        assert_eq!(out, "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n");
        server.join().unwrap();
    }

    #[test]
    fn sub_on_a_pattern_names_the_channel() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |_, stream| {
            send(
                stream,
                MessageType::Event,
                None,
                Some("system.cpu"),
                json!(7),
            );
        });
        let action = CtlAction::Sub {
            channel: "system.*".into(),
        };
        let (result, out) = run_action(&path, action, false);
        result.unwrap();
        assert_eq!(out, "{\"channel\":\"system.cpu\",\"payload\":7}\n");
        server.join().unwrap();
    }

    #[test]
    fn sub_fails_on_an_error_reply() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            send(
                stream,
                MessageType::Error,
                request.id.as_deref(),
                None,
                json!({"code": "unknown_channel", "message": "nope"}),
            );
        });
        let action = CtlAction::Sub {
            channel: "nope.*".into(),
        };
        let (result, _) = run_action(&path, action, false);
        assert!(result.unwrap_err().to_string().contains("unknown_channel"));
        server.join().unwrap();
    }

    fn cmd_action(payload: Option<&str>) -> CtlAction {
        CtlAction::Cmd {
            channel: "shell.surface.set_exclusive_zone".into(),
            payload: payload.map(str::to_owned),
        }
    }

    #[test]
    fn cmd_sends_the_payload_and_prints_the_reply() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            assert_eq!(request.kind, MessageType::Command);
            assert_eq!(
                request.channel.as_deref(),
                Some("shell.surface.set_exclusive_zone")
            );
            assert_eq!(request.payload, json!({"surface": "bar", "zone": 40}));
            // An unrelated event first: it must be skipped.
            send(
                stream,
                MessageType::Event,
                None,
                Some("system.cpu"),
                json!(1),
            );
            send(
                stream,
                MessageType::Reply,
                request.id.as_deref(),
                request.channel.as_deref(),
                json!({"ok": true}),
            );
        });
        let (result, out) = run_action(
            &path,
            cmd_action(Some(r#"{"surface":"bar","zone":40}"#)),
            false,
        );
        result.unwrap();
        assert_eq!(out, "{\"ok\":true}\n");
        server.join().unwrap();
    }

    #[test]
    fn cmd_without_payload_sends_an_empty_object() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            assert_eq!(request.payload, json!({}));
            send(
                stream,
                MessageType::Reply,
                request.id.as_deref(),
                request.channel.as_deref(),
                json!(null),
            );
        });
        let (result, out) = run_action(&path, cmd_action(None), true);
        result.unwrap();
        assert_eq!(out, "null\n");
        server.join().unwrap();
    }

    #[test]
    fn reload_sends_shell_reload_and_fails_on_an_error_reply() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            assert_eq!(request.kind, MessageType::Command);
            assert_eq!(request.channel.as_deref(), Some("shell.reload"));
            assert_eq!(request.payload, json!({}));
            send(
                stream,
                MessageType::Error,
                request.id.as_deref(),
                request.channel.as_deref(),
                json!({"code": "internal", "message": "shell.toml: bad"}),
            );
        });
        let (result, out) = run_action(&path, CtlAction::Reload, false);
        let err = result.unwrap_err().to_string();
        assert!(err.contains("shell.toml: bad"), "{err}");
        assert!(out.is_empty());
        server.join().unwrap();
    }

    #[test]
    fn cmd_error_reply_and_bad_json_fail() {
        let dir = Dir::new();
        let (listener, path) = dir.socket("app");
        let server = serve(listener, |request, stream| {
            send(
                stream,
                MessageType::Error,
                request.id.as_deref(),
                request.channel.as_deref(),
                json!({"code": "unknown_command", "message": "unknown command 'x.y'"}),
            );
        });
        let (result, out) = run_action(&path, cmd_action(Some("{}")), false);
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("unknown_command") && err.contains("x.y"),
            "{err}"
        );
        assert!(out.is_empty());
        server.join().unwrap();

        // Bad JSON fails before anything is sent; the listener only needs to accept.
        let (listener, path) = dir.socket("other");
        let (result, _) = run_action(&path, cmd_action(Some("{nope")), false);
        assert!(result.unwrap_err().to_string().contains("not valid JSON"));
        drop(listener);
    }

    #[test]
    fn a_missing_socket_is_an_error() {
        let dir = Dir::new();
        let (result, _) = run_action(&dir.0.join("none.sock"), get_action("system.cpu"), false);
        assert!(result.unwrap_err().to_string().contains("connecting"));
    }

    fn env_with_runtime(dir: &Path) -> Env {
        Env {
            xdg_config_home: None,
            xdg_data_dirs: None,
            xdg_runtime_dir: Some(dir.into()),
            xdg_cache_home: None,
            xdg_state_home: None,
            xdg_data_home: None,
            home: None,
            cwd: PathBuf::from("/"),
        }
    }

    #[test]
    fn socket_discovery_prefers_app_id_then_env_then_the_only_socket() {
        let dir = Dir::new();
        let env = env_with_runtime(&dir.0);
        let (_a, path_a) = dir.socket("a");

        // Only one socket: found.
        assert_eq!(find_socket(None, None, &env).unwrap(), path_a);
        // $SPLINTER_SOCKET wins over discovery.
        assert_eq!(
            find_socket(None, Some("/x/y.sock".as_ref()), &env).unwrap(),
            Path::new("/x/y.sock")
        );
        // --app-id wins over both.
        assert_eq!(
            find_socket(Some("b"), Some("/x/y.sock".as_ref()), &env).unwrap(),
            dir.0.join("b").join("ipc.sock")
        );

        // Two live sockets: ambiguous, and the error names them.
        let (_b, _) = dir.socket("b");
        let err = find_socket(None, None, &env).unwrap_err().to_string();
        assert!(
            err.contains("several") && err.contains('a') && err.contains('b'),
            "{err}"
        );
    }

    #[test]
    fn socket_discovery_errors_clearly_when_there_is_none() {
        let dir = Dir::new();
        let env = env_with_runtime(&dir.0);
        let err = find_socket(None, None, &env).unwrap_err().to_string();
        assert!(err.contains("no running shell"), "{err}");

        // A stale socket file (nobody listening) doesn't count.
        let (listener, _) = dir.socket("stale");
        drop(listener);
        let err = find_socket(None, None, &env).unwrap_err().to_string();
        assert!(err.contains("no running shell"), "{err}");

        let mut unset = env_with_runtime(&dir.0);
        unset.xdg_runtime_dir = None;
        let err = find_socket(None, None, &unset).unwrap_err().to_string();
        assert!(err.contains("XDG_RUNTIME_DIR"), "{err}");
    }
}
