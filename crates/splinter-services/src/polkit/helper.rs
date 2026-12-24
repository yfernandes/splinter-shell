//! polkit's own helper, `polkit-agent-helper-1`: how it is started and what is said to it.
//!
//! The helper runs PAM as root and, after a success, tells polkitd itself (with
//! `AuthenticationAgentResponse2` or `3`). The agent never does that, and what the agent reports is for
//! showing only.
//!
//! # Two ways to start it
//!
//! As libpolkit-agent does (`polkitagentsession.c`, polkit 128), in this order:
//!
//! 1. **Socket.** If [`SOCKET`] exists, connect to it. systemd starts the helper as root for each
//!    connection. It reads two lines: the user name, then the cookie.
//! 2. **Child process**, if there is no socket or it can't be connected to: the setuid [`PROGRAM`] with the
//!    user name as its only argument. It reads one line, the cookie, from stdin, where other
//!    processes can't see it. Distributions that ship the socket may leave out the setuid bit; the
//!    helper then says so in an error message and fails.
//!
//! # The protocol
//!
//! Lines in both directions. The helper writes `PAM_PROMPT_ECHO_OFF`, `PAM_PROMPT_ECHO_ON`,
//! `PAM_ERROR_MSG` or `PAM_TEXT_INFO`, a space and the text, escaped with `g_strescape`: `\n`, `\"`,
//! `\\` and so on, and every byte outside printable ASCII as three octal digits. A prompt wants one line
//! back, which is not escaped. The last line is `SUCCESS` or `FAILURE`.
//!
//! The helper reads an answer with `fgets` into 512 bytes. A longer one, or one with a line break
//! in it, would answer the next question as well, so [`answer_error`] refuses both.
//!
//! # Ending it early, and `pam_faillock`
//!
//! What an abandoned prompt does depends on how the helper was started:
//!
//! - **Child process:** the real user id stays ours, so we may kill it. Before any answer
//!   that records nothing.
//! - **Socket:** there is no process we could signal. The helper sees the end of its input, its PAM
//!   conversation fails, and the stack runs to its end. With the usual `pam_faillock` lines **that is
//!   recorded as a wrong password, although nobody typed anything**. Three within 15 minutes lock
//!   the account by default, `sudo` and the login included. The helper offers no other way to stop,
//!   and every agent built on libpolkit-agent does the same. So nothing may close an open prompt that
//!   doesn't have to: see "What counts as a wrong password" in [`super`].
//!
//! After an answer both get time to finish: see [`hang_up`](Helper::hang_up).

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdStream;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::time::timeout;

use crate::auth::child::prepare;
use crate::auth::proto::Secret;

#[cfg(not(test))]
const SOCKET: &str = "/run/polkit/agent-helper.socket";
#[cfg(not(test))]
const PROGRAM: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";

/// The variables the helper reads, for the language of PAM's messages.
const KEEP_ENV: [&str; 3] = ["LANG", "LANGUAGE", "LC_MESSAGES"];

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Longest line taken from the helper. PAM's messages have at most 512 bytes, four times that when
/// escaped.
const MAX_LINE: usize = 8 * 1024;

/// Longest answer: the helper's buffer without the line break and the final NUL.
pub(super) const MAX_ANSWER: usize = 510;

/// What the helper says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Line {
    Prompt { echo: bool, text: String },
    Error(String),
    Info(String),
    Verdict(bool),
}

/// Why nothing more comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lost {
    /// It exited or closed its end without a verdict.
    Gone,
    /// It sent something else than the protocol's lines.
    Garbage,
}

/// Reads one line, without its line break. `None` for anything the protocol doesn't have.
fn parse(line: &[u8]) -> Option<Line> {
    match line {
        b"SUCCESS" => return Some(Line::Verdict(true)),
        b"FAILURE" => return Some(Line::Verdict(false)),
        _ => {}
    }
    let space = line.iter().position(|byte| *byte == b' ')?;
    let (kind, text) = (&line[..space], &line[space + 1..]);
    let text = || String::from_utf8_lossy(&unescape(text)).into_owned();
    Some(match kind {
        b"PAM_PROMPT_ECHO_OFF" => Line::Prompt {
            echo: false,
            text: text(),
        },
        b"PAM_PROMPT_ECHO_ON" => Line::Prompt {
            echo: true,
            text: text(),
        },
        b"PAM_ERROR_MSG" => Line::Error(text()),
        b"PAM_TEXT_INFO" => Line::Info(text()),
        _ => return None,
    })
}

/// Undoes `g_strescape`, like `g_strcompress`.
fn unescape(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.iter().copied().peekable();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match rest.next() {
            None => {}
            Some(first @ b'0'..=b'7') => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    let Some(digit) = rest.next_if(|b| (b'0'..=b'7').contains(b)) else {
                        break;
                    };
                    value = value * 8 + u32::from(digit - b'0');
                }
                // Three digits can say more than a byte holds; glib cuts it the same way.
                out.push((value & 0xff) as u8);
            }
            Some(b'b') => out.push(0x08),
            Some(b'f') => out.push(0x0c),
            Some(b'n') => out.push(b'\n'),
            Some(b'r') => out.push(b'\r'),
            Some(b't') => out.push(b'\t'),
            Some(b'v') => out.push(0x0b),
            Some(other) => out.push(other),
        }
    }
    out
}

/// Cuts the helper's output into lines.
#[derive(Default)]
struct Lines(Vec<u8>);

impl Lines {
    fn feed(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn next(&mut self) -> Result<Option<Line>, Lost> {
        match self.0.iter().position(|byte| *byte == b'\n') {
            Some(end) if end <= MAX_LINE => {
                let line = parse(&self.0[..end]).ok_or(Lost::Garbage)?;
                self.0.drain(..=end);
                Ok(Some(line))
            }
            None if self.0.len() <= MAX_LINE => Ok(None),
            _ => Err(Lost::Garbage),
        }
    }
}

/// Why `answer` can't be passed on, whatever the question is.
pub(super) fn answer_error(answer: &Secret) -> Option<&'static str> {
    if answer.len() > MAX_ANSWER {
        Some("response is too long")
    } else if answer.expose().contains(&b'\n') {
        Some("response contains a line break")
    } else {
        None
    }
}

/// Whether `text` can be one line of the helper's input.
pub(super) fn is_one_word(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Where helpers come from. In a real build there is nothing to choose.
#[derive(Debug, Clone, Default)]
pub(super) struct Launcher {
    /// Without one, nothing is started.
    #[cfg(test)]
    pub test: Option<TestHelper>,
}

/// A test's own helper.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(super) struct TestHelper {
    pub socket: PathBuf,
    pub program: Vec<std::ffi::OsString>,
}

/// A running helper. Dropping it kills the process or closes the connection.
pub(super) struct Helper {
    /// `None` when systemd started it.
    child: Option<Child>,
    stream: UnixStream,
    lines: Lines,
}

impl Launcher {
    #[cfg(not(test))]
    fn places(&self) -> io::Result<(PathBuf, Command)> {
        Ok((SOCKET.into(), Command::new(PROGRAM)))
    }

    #[cfg(test)]
    fn places(&self) -> io::Result<(PathBuf, Command)> {
        let none = || io::Error::other("tests must bring their own helper");
        let test = self.test.as_ref().ok_or_else(none)?;
        let mut command = Command::new(&test.program[0]);
        command.args(&test.program[1..]);
        Ok((test.socket.clone(), command))
    }

    /// Starts a helper that authenticates `user` for the request `cookie`.
    pub async fn start(&self, user: &str, cookie: &str) -> io::Result<Helper> {
        if user.is_empty() || user.contains(['\n', '\0']) || !is_one_word(cookie) {
            return Err(io::Error::other("the user name or the cookie is malformed"));
        }
        let (socket, command) = self.places()?;
        // Not checked with a separate look at the path: a missing one is an error of `connect`.
        let connected = timeout(CONNECT_TIMEOUT, UnixStream::connect(&socket)).await;
        let connected = connected.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
        let (helper, greeting) = match connected {
            Ok(stream) => (Helper::new(None, stream), format!("{user}\n{cookie}\n")),
            Err(err) => {
                if err.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("polkit's helper socket failed, starting the program: {err}");
                }
                (spawn(command, user)?, format!("{cookie}\n"))
            }
        };
        helper.write(greeting.as_bytes()).await?;
        Ok(helper)
    }
}

/// Starts the setuid helper, with a socket pair where libpolkit-agent has two pipes.
///
/// [`prepare`] also asks the kernel to kill the helper when the daemon dies. The kernel forgets
/// that when a setuid program is executed, so the real helper gets the end of its input instead.
/// `no_new_privs` must not be set: it would take the setuid bit's effect away.
fn spawn(mut command: Command, user: &str) -> io::Result<Helper> {
    let (ours, theirs) = StdStream::pair()?;
    ours.set_nonblocking(true)?;
    command.arg(user).env_clear().current_dir("/");
    for name in KEEP_ENV {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .stdin(Stdio::from(OwnedFd::from(theirs.try_clone()?)))
        .stdout(Stdio::from(OwnedFd::from(theirs)))
        // Not worth the risk of logging it: PAM modules write here too.
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let parent = std::process::id().cast_signed();
    // SAFETY: `prepare` only makes system calls and doesn't allocate, so it is fine between fork
    // and exec.
    unsafe { command.pre_exec(move || prepare(parent)) };
    let child = command.spawn()?;
    // `command` still holds the helper's end. It has to go, or we'd never see the helper close it.
    drop(command);
    Ok(Helper::new(Some(child), UnixStream::from_std(ours)?))
}

impl Helper {
    fn new(child: Option<Child>, stream: UnixStream) -> Self {
        Self {
            child,
            stream,
            lines: Lines::default(),
        }
    }

    /// The next line. Cancel safe.
    pub async fn line(&mut self) -> Result<Line, Lost> {
        loop {
            if let Some(line) = self.lines.next()? {
                return Ok(line);
            }
            self.read().await?;
        }
    }

    async fn read(&mut self) -> Result<(), Lost> {
        loop {
            self.stream.readable().await.map_err(|_| Lost::Gone)?;
            let mut chunk = [0_u8; 1024];
            match self.stream.try_read(&mut chunk) {
                Ok(0) => return Err(Lost::Gone),
                Ok(n) => {
                    self.lines.feed(&chunk[..n]);
                    return Ok(());
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Err(Lost::Gone),
            }
        }
    }

    /// Sends an answer that [`answer_error`] has nothing against. Not cancel safe.
    pub async fn answer(&self, answer: Secret) -> Result<(), Lost> {
        // Two writes, so that there is no second copy to wipe.
        let sent = async {
            self.write(answer.expose()).await?;
            self.write(b"\n").await
        };
        sent.await.map_err(|_| Lost::Gone)
    }

    async fn write(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            self.stream.writable().await?;
            match self.stream.try_write(bytes) {
                Ok(n) => bytes = &bytes[n..],
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// Says that no answer will come any more, and waits for the end. A question that is still
    /// asked fails, so the PAM stack runs to its end and a wrong answer given before is counted.
    pub async fn hang_up(&mut self) {
        // Fails only if the helper is gone.
        let _ = rustix::net::shutdown(&self.stream, rustix::net::Shutdown::Write);
        while self.read().await.is_ok() {
            self.lines.0.clear();
        }
        if let Some(child) = &mut self.child {
            let _ = child.wait().await;
        }
    }

    /// Ends it at once: SIGKILL for the child, the end of the connection for the socket.
    pub async fn kill(mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(echo: bool, text: &str) -> Line {
        Line::Prompt {
            echo,
            text: text.to_owned(),
        }
    }

    #[test]
    fn every_kind_of_line_is_read() {
        for (line, wanted) in [
            (
                "PAM_PROMPT_ECHO_OFF Password: ",
                prompt(false, "Password: "),
            ),
            ("PAM_PROMPT_ECHO_ON login:", prompt(true, "login:")),
            ("PAM_PROMPT_ECHO_OFF ", prompt(false, "")),
            ("PAM_ERROR_MSG no", Line::Error("no".into())),
            ("PAM_TEXT_INFO a b", Line::Info("a b".into())),
            ("SUCCESS", Line::Verdict(true)),
            ("FAILURE", Line::Verdict(false)),
        ] {
            assert_eq!(parse(line.as_bytes()), Some(wanted), "{line}");
        }
    }

    #[test]
    fn nothing_else_is_a_line_and_least_of_all_a_success() {
        for line in [
            "",
            " ",
            "SUCCESS ",
            "SUCCESSFUL",
            " SUCCESS",
            "success",
            "\\123UCCESS",
            "FAILURE x",
            "PAM_TEXT_INFO",
            "PAM_BINARY_PROMPT x",
            "pam_text_info x",
        ] {
            assert_eq!(parse(line.as_bytes()), None, "{line:?}");
        }
    }

    #[test]
    fn g_strescape_is_undone() {
        for (escaped, plain) in [
            (r"plain", "plain"),
            (r"a\nb\tc\rd\be\ff\vg", "a\nb\tc\rd\u{8}e\u{c}f\u{b}g"),
            (r#"\"q\" \\n"#, r#""q" \n"#),
            // UTF-8 comes as octal bytes.
            (r"Contrase\303\261a: ", "Contraseña: "),
            (r"\0011", "\u{1}1"),
            (r"\7", "\u{7}"),
            // A lone byte is no UTF-8, and a lone backslash is dropped.
            (r"\377", "\u{fffd}"),
            (r"end\", "end"),
        ] {
            let shown = String::from_utf8_lossy(&unescape(escaped.as_bytes())).into_owned();
            assert_eq!(shown, plain, "{escaped}");
        }
        // More than a byte wraps, as in glib.
        assert_eq!(unescape(br"\777"), [0xff]);
    }

    #[test]
    fn an_escaped_line_break_can_not_fake_a_verdict() {
        let mut lines = Lines::default();
        lines.feed(b"PAM_TEXT_INFO x\\nSUCCESS\nFAILURE\n");
        assert_eq!(lines.next(), Ok(Some(Line::Info("x\nSUCCESS".into()))));
        assert_eq!(lines.next(), Ok(Some(Line::Verdict(false))));
        assert_eq!(lines.next(), Ok(None));
    }

    #[test]
    fn lines_arrive_in_pieces_and_a_verdict_needs_its_line_break() {
        let mut lines = Lines::default();
        for piece in ["PAM_TEXT", "_INFO h", "i\nSUCC", "ESS"] {
            lines.feed(piece.as_bytes());
        }
        assert_eq!(lines.next(), Ok(Some(Line::Info("hi".into()))));
        assert_eq!(lines.next(), Ok(None));
        lines.feed(b"\n");
        assert_eq!(lines.next(), Ok(Some(Line::Verdict(true))));
    }

    #[test]
    fn an_endless_line_is_garbage() {
        let mut lines = Lines::default();
        lines.feed(&[b'x'; MAX_LINE]);
        assert_eq!(lines.next(), Ok(None));
        lines.feed(b"x");
        assert_eq!(lines.next(), Err(Lost::Garbage));
        lines.feed(b"\n");
        assert_eq!(lines.next(), Err(Lost::Garbage));
    }

    #[test]
    fn an_answer_is_one_line_the_helper_can_hold() {
        let error = |text: &str| answer_error(&Secret::from_string(text.to_owned()).unwrap());
        assert_eq!(error("ok"), None);
        assert_eq!(error(""), None);
        assert_eq!(error(&"x".repeat(MAX_ANSWER)), None);
        assert!(error(&"x".repeat(MAX_ANSWER + 1)).is_some());
        assert!(error("a\nb").is_some());
        assert!(error("a\n").is_some());
    }

    #[test]
    fn a_cookie_is_one_printable_word() {
        assert!(is_one_word("3-0a1b-2-ff"));
        for bad in ["", "a b", "a\n", "a\tb", "\0", "ñ"] {
            assert!(!is_one_word(bad), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn without_a_helper_of_its_own_a_test_starts_nothing() {
        assert!(Launcher::default().start("nobody", "c").await.is_err());
    }
}
