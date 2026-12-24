//! Turning an `Exec` line into a command and starting it detached.
//!
//! # Why not `process_exec` and `freedesktop-desktop-entry`
//!
//! [`super::exec::process_exec`] produces the display string for `apps.list`. Splitting that
//! string would be wrong: it strips field codes before quoting is understood, so `"%f"` becomes an
//! empty argument and `%%` is indistinguishable from text the entry wrote itself. `Exec` is
//! therefore split from the raw value, and field codes are expanded per argument afterwards.
//!
//! The library's own `parse_exec` was read and not used. It passes `%%` through as an "unknown
//! field code" and drops it, leaves field codes that sit inside an argument (`--file=%f`) in the
//! command, and refuses a first argument that contains `=`. Its quote handling matches the spec,
//! which this module's does too.
//!
//! Unescaping before splitting loses nothing. `freedesktop-desktop-entry` decodes the string
//! escapes (`\\`, `\n`, `\s`) of the *file format* while parsing, and the spec's own quote escapes
//! (`\"`, `` \` ``, `\$`, `\\` inside double quotes) are a second layer applied here, as the spec
//! describes.
//!
//! No shell is involved anywhere. `;`, `$(...)`, backticks, `&&` and `|` are ordinary characters
//! of an argument. The only commands that can run are the ones named by the entry's first
//! argument, which is what an installed entry is allowed to do.

use std::fmt;
use std::io;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;

/// Environment variables meant for the daemon itself. A launched app that inherited them would
/// talk to the daemon's systemd notification socket or believe it was handed its sockets.
const DAEMON_ONLY_ENV: [&str; 6] = [
    "NOTIFY_SOCKET",
    "LISTEN_FDS",
    "LISTEN_PID",
    "LISTEN_FDNAMES",
    "WATCHDOG_USEC",
    "WATCHDOG_PID",
];

/// Why an entry can't be started.
#[derive(Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// The `Exec` value is not valid; the text says why.
    BadExec(String),
    /// `Terminal=true` and no terminal command is configured.
    NeedsTerminal,
    /// The system refused to start it.
    Spawn(String),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadExec(why) => write!(f, "invalid Exec: {why}"),
            Self::NeedsTerminal => {
                write!(f, "the entry needs a terminal and none is configured")
            }
            Self::Spawn(why) => write!(f, "could not start it: {why}"),
        }
    }
}

/// What it takes to start one entry, kept from the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// `Exec`, as the library returns it (file-format escapes already decoded).
    pub exec: String,
    /// `Terminal=true`.
    pub terminal: bool,
    /// `Path=`, the working directory.
    pub path: Option<PathBuf>,
    /// The `.desktop` file, for `%k`.
    pub desktop_file: PathBuf,
    /// `Name`, for `%c`.
    pub name: String,
    /// The raw `Icon` key, for `%i`.
    pub icon: Option<String>,
}

impl Launch {
    /// The command to run: the terminal prefix if one is needed, then the entry's arguments.
    pub fn argv(&self, terminal: Option<&[String]>) -> Result<Vec<String>, LaunchError> {
        let mut argv = match (self.terminal, terminal) {
            (false, _) => Vec::new(),
            (true, Some(prefix)) if !prefix.is_empty() => prefix.to_vec(),
            (true, _) => return Err(LaunchError::NeedsTerminal),
        };
        argv.extend(self.expand()?);
        Ok(argv)
    }

    /// Splits `Exec` and expands its field codes. There are no files or URLs to pass, so `%f`,
    /// `%u`, `%F` and `%U` expand to nothing.
    fn expand(&self) -> Result<Vec<String>, LaunchError> {
        let mut out = Vec::new();
        for arg in split_exec(&self.exec).map_err(LaunchError::BadExec)? {
            // `%i` is the one code that becomes two arguments.
            if arg == "%i" {
                if let Some(icon) = self.icon.as_deref().filter(|i| !i.is_empty()) {
                    out.push("--icon".to_owned());
                    out.push(icon.to_owned());
                }
                continue;
            }
            let expanded = self.expand_codes(&arg).map_err(LaunchError::BadExec)?;
            // An argument that was only a field code leaves nothing behind. An empty `""` the
            // entry wrote on purpose stays.
            if expanded.is_empty() && !arg.is_empty() {
                continue;
            }
            out.push(expanded);
        }
        if out.first().is_none_or(|program| program.is_empty()) {
            return Err(LaunchError::BadExec("no command".to_owned()));
        }
        Ok(out)
    }

    fn expand_codes(&self, arg: &str) -> Result<String, String> {
        let mut out = String::with_capacity(arg.len());
        let mut chars = arg.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => out.push('%'),
                // Files, URLs and the deprecated codes: nothing to pass.
                Some('f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' | 'i') => {}
                Some('c') => out.push_str(&self.name),
                Some('k') => out.push_str(&self.desktop_file.to_string_lossy()),
                Some(other) => return Err(format!("unknown field code %{other}")),
                None => return Err("a lone % at the end of an argument".to_owned()),
            }
        }
        Ok(out)
    }
}

/// Splits an `Exec` value into arguments, by the Desktop Entry spec's rules.
///
/// Arguments are separated by whitespace. A double quote starts a quoted part, in which only
/// `\"`, `` \` ``, `\$` and `\\` are escapes and a backslash before anything else stays. Outside
/// quotes a backslash escapes the next character, as GLib and KDE read it (the spec leaves it
/// open). A quote that never closes is an error: running half of a command line is worse than not
/// running it.
fn split_exec(exec: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let mut in_arg = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_arg = true;
                loop {
                    match chars.next().ok_or("an unclosed quote")? {
                        '"' => break,
                        '\\' => match chars.next().ok_or("an unclosed quote")? {
                            escaped @ ('"' | '`' | '$' | '\\') => arg.push(escaped),
                            other => {
                                arg.push('\\');
                                arg.push(other);
                            }
                        },
                        other => arg.push(other),
                    }
                }
            }
            '\\' => {
                in_arg = true;
                arg.push(chars.next().unwrap_or('\\'));
            }
            c if c.is_ascii_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut arg));
                    in_arg = false;
                }
            }
            other => {
                in_arg = true;
                arg.push(other);
            }
        }
    }
    if in_arg {
        args.push(arg);
    }
    Ok(args)
}

/// Starts `argv` so that it outlives this process, and returns once it is running.
///
/// - **New session** (`setsid`): no controlling terminal, its own process group, so a signal or a
///   hangup sent to the daemon's group never reaches it. It also isn't killed when the daemon
///   exits: nothing here asks for a parent-death signal, unlike plugins.
/// - **Stdio on `/dev/null`**, so it can't write into the daemon's log or hold a pipe open.
/// - **Signal mask cleared**: the daemon blocks signals for its event loop and a blocked mask
///   survives `exec`.
/// - **Every inherited descriptor above 2 is marked close-on-exec** as a safety net. Rust opens
///   its own that way; this covers whatever a C library left open.
/// - **No zombie**: a task waits for the process, and tokio reaps whatever is left if the runtime
///   goes first. If the daemon dies, the app is adopted by init.
///
/// The environment is inherited, `WAYLAND_DISPLAY` and `XDG_RUNTIME_DIR` included, minus the
/// variables in [`DAEMON_ONLY_ENV`]. Must be called inside a tokio runtime.
///
/// Not done: running the app in its own systemd scope. Under a systemd unit with the default
/// `KillMode=control-group`, stopping the unit kills its children as well. A user who runs the
/// shell as a unit needs `KillMode=process`, or a launcher that moves apps into scopes.
pub fn spawn_detached(argv: &[String], cwd: Option<&Path>) -> Result<(), LaunchError> {
    let spawn = |why: io::Error| LaunchError::Spawn(why.to_string());
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| LaunchError::BadExec("no command".to_owned()))?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in DAEMON_ONLY_ENV {
        command.env_remove(name);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    // SAFETY: `detach` only makes system calls and doesn't allocate, so it is fine between fork
    // and exec.
    unsafe { command.pre_exec(detach) };
    let mut child = command.spawn().map_err(spawn)?;
    let program = program.clone();
    tokio::spawn(async move {
        match child.wait().await {
            Ok(status) => tracing::debug!("apps: {program} ended: {status}"),
            Err(err) => tracing::debug!("apps: waiting for {program}: {err}"),
        }
    });
    Ok(())
}

/// Runs in the child between fork and exec.
fn detach() -> io::Result<()> {
    // SAFETY: plain system calls; `sigemptyset` initializes the set before `sigprocmask` reads it.
    unsafe {
        if libc::setsid() == -1 {
            return Err(io::Error::last_os_error());
        }
        let mut none = MaybeUninit::uninit();
        libc::sigemptyset(none.as_mut_ptr());
        if libc::sigprocmask(libc::SIG_SETMASK, none.as_ptr(), std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
        // CLOSE_RANGE_CLOEXEC (Linux 5.11). Closing would break std's pipe that reports a failed
        // exec; marking doesn't. An older kernel answers ENOSYS, which only skips the net.
        const CLOSE_RANGE_CLOEXEC: libc::c_uint = 4;
        libc::syscall(
            libc::SYS_close_range,
            3,
            libc::c_uint::MAX,
            CLOSE_RANGE_CLOEXEC,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(exec: &str) -> Launch {
        Launch {
            exec: exec.to_owned(),
            terminal: false,
            path: None,
            desktop_file: PathBuf::from("/apps/demo.desktop"),
            name: "Demo App".to_owned(),
            icon: Some("demo-icon".to_owned()),
        }
    }

    fn argv(exec: &str) -> Result<Vec<String>, LaunchError> {
        launch(exec).argv(None)
    }

    fn ok(exec: &str) -> Vec<String> {
        argv(exec).unwrap_or_else(|err| panic!("{exec:?}: {err}"))
    }

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(ok("foo  bar\tbaz"), ["foo", "bar", "baz"]);
    }

    #[test]
    fn quotes_keep_spaces_and_unescape() {
        assert_eq!(
            ok(r#""/opt/My App/run" --name "a b""#),
            ["/opt/My App/run", "--name", "a b"]
        );
        assert_eq!(
            ok(r#"app "say \"hi\" \$HOME \` \\ \n""#),
            ["app", r#"say "hi" $HOME ` \ \n"#]
        );
        // Adjacent parts are one argument; an empty pair is an empty argument.
        assert_eq!(ok(r#"app a"b c"d """#), ["app", "ab cd", ""]);
    }

    #[test]
    fn unclosed_quotes_are_refused() {
        for exec in [r#"app "unfinished"#, r#"app "ends with \"#, r#"app "a\""#] {
            assert!(
                matches!(argv(exec), Err(LaunchError::BadExec(_))),
                "{exec:?}"
            );
        }
    }

    #[test]
    fn field_codes_expand_per_argument() {
        assert_eq!(ok("app %f %F %u %U"), ["app"]);
        assert_eq!(ok("app --file=%f x"), ["app", "--file=", "x"]);
        assert_eq!(ok("app %i"), ["app", "--icon", "demo-icon"]);
        assert_eq!(ok("app %c %k"), ["app", "Demo App", "/apps/demo.desktop"]);
        assert_eq!(ok("app %d %D %n %N %v %m"), ["app"]);
        // A quoted code is dropped like an unquoted one, not left as an empty argument.
        assert_eq!(ok(r#"app "%f" y"#), ["app", "y"]);
    }

    #[test]
    fn literal_percent() {
        assert_eq!(ok("app 100%%"), ["app", "100%"]);
        // `%%f` is a percent sign and an `f`, not a field code.
        assert_eq!(ok("app %%f"), ["app", "%f"]);
    }

    #[test]
    fn icon_code_without_an_icon_adds_nothing() {
        let mut entry = launch("app %i");
        entry.icon = None;
        assert_eq!(entry.argv(None).unwrap(), ["app"]);
    }

    #[test]
    fn unknown_codes_and_a_lone_percent_are_refused() {
        for exec in ["app %z", "app 50%", "app %"] {
            assert!(
                matches!(argv(exec), Err(LaunchError::BadExec(_))),
                "{exec:?}"
            );
        }
    }

    #[test]
    fn empty_exec_is_refused() {
        for exec in ["", "   ", "%f", r#""""#] {
            assert!(
                matches!(argv(exec), Err(LaunchError::BadExec(_))),
                "{exec:?}"
            );
        }
    }

    #[test]
    fn shell_syntax_stays_inside_the_arguments() {
        assert_eq!(
            ok("app ; rm -rf ~ && echo $(id) `id` | cat > /tmp/x"),
            [
                "app", ";", "rm", "-rf", "~", "&&", "echo", "$(id)", "`id`", "|", "cat", ">",
                "/tmp/x"
            ]
        );
        assert_eq!(
            ok(r#"app "a; touch /tmp/pwned" 'single quotes are not quotes'"#),
            [
                "app",
                "a; touch /tmp/pwned",
                "'single",
                "quotes",
                "are",
                "not",
                "quotes'"
            ]
        );
        assert_eq!(ok("sh -c 'x;y'"), ["sh", "-c", "'x;y'"]);
    }

    #[test]
    fn a_backslash_outside_quotes_escapes_the_next_character() {
        assert_eq!(ok(r"app a\ b"), ["app", "a b"]);
        assert_eq!(ok(r"app trailing\"), ["app", r"trailing\"]);
    }

    #[test]
    fn terminal_entries_need_a_configured_terminal() {
        let mut entry = launch("htop");
        entry.terminal = true;
        assert_eq!(entry.argv(None), Err(LaunchError::NeedsTerminal));
        assert_eq!(entry.argv(Some(&[])), Err(LaunchError::NeedsTerminal));
        let terminal = ["foot".to_owned(), "-e".to_owned()];
        assert_eq!(entry.argv(Some(&terminal)).unwrap(), ["foot", "-e", "htop"]);
        // A normal entry ignores the terminal.
        assert_eq!(launch("htop").argv(Some(&terminal)).unwrap(), ["htop"]);
    }

    mod spawning {
        use std::time::{Duration, Instant};

        use super::super::*;
        use crate::icons::testutil::TempDir;

        async fn wait_for(path: &Path) -> String {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok(text) = std::fs::read_to_string(path)
                    && !text.is_empty()
                {
                    return text;
                }
                assert!(
                    Instant::now() < deadline,
                    "{} never appeared",
                    path.display()
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }

        /// Field 6 of `/proc/self/stat`, read after the last `)` because the name may hold spaces.
        fn session_of_this_process() -> String {
            let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
            let rest = &stat[stat.rfind(')').unwrap() + 2..];
            rest.split(' ').nth(3).unwrap().to_owned()
        }

        fn argv(items: &[&str]) -> Vec<String> {
            items.iter().map(|s| (*s).to_owned()).collect()
        }

        /// The child writes where it runs, to a file, as proof of what the launcher set up.
        #[tokio::test(flavor = "current_thread")]
        async fn runs_detached_in_its_own_session_with_its_own_cwd() {
            let dir = TempDir::new("apps-spawn");
            let cwd = dir.path().join("work");
            std::fs::create_dir(&cwd).unwrap();
            let marker = dir.path().join("marker");
            // Arguments are passed as they are: the `;` is part of $1, not a second command.
            let script = r#"{ echo "cwd=$(pwd)"; echo "arg=$1"; \
                 echo "sid=$(cut -d' ' -f6 /proc/$$/stat) pid=$$"; \
                 echo "stdin=$(readlink /proc/$$/fd/0) stderr=$(readlink /proc/$$/fd/2)"; \
                 } > "$2.tmp" && mv "$2.tmp" "$2""#;
            spawn_detached(
                &argv(&[
                    "sh",
                    "-c",
                    script,
                    "sh",
                    "a; touch SHOULD_NOT_EXIST",
                    marker.to_str().unwrap(),
                ]),
                Some(&cwd),
            )
            .expect("spawns");

            let text = wait_for(&marker).await;
            assert!(text.contains(&format!("cwd={}", cwd.display())), "{text}");
            assert!(text.contains("arg=a; touch SHOULD_NOT_EXIST"), "{text}");
            assert!(text.contains("stdin=/dev/null stderr=/dev/null"), "{text}");
            assert!(!cwd.join("SHOULD_NOT_EXIST").exists());
            // The child is the leader of a session of its own, which is not ours.
            let line = text.lines().find(|l| l.starts_with("sid=")).unwrap();
            let (sid, pid) = line.split_once(" pid=").unwrap();
            assert_eq!(sid.trim_start_matches("sid="), pid, "{text}");
            assert_ne!(sid.trim_start_matches("sid="), session_of_this_process());
        }

        #[tokio::test(flavor = "current_thread")]
        async fn a_missing_program_is_an_error() {
            let err = spawn_detached(&argv(&["/nonexistent/definitely-not-here"]), None);
            assert!(matches!(err, Err(LaunchError::Spawn(_))), "{err:?}");
        }
    }
}
