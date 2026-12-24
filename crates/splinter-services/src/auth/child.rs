//! The PAM helper process: how the service starts it, and what runs inside it.
//!
//! # Why the binary re-executes itself
//!
//! PAM can't run in the daemon. Its modules are arbitrary C libraries that block, sleep after a
//! failure and keep the password in memory. It can't run in a plain fork either: the daemon has
//! many threads, and after `fork` the child may only make async-signal-safe calls until it execs,
//! while PAM allocates and loads libraries. So the child execs `/proc/self/exe` with
//! [`HELPER_ARG`], and `main` hands over to [`main`] before it does anything else.
//!
//! `/proc/self/exe` names the running file itself, not its path. After an upgrade it still starts
//! the old binary, which speaks the same frames, even if that file was deleted. If the exec or
//! the dynamic linker fails, `auth.begin` fails or the conversation ends without success.
//!
//! # What the helper can reach
//!
//! - One end of a socket pair, which it takes off stdin so that programs PAM modules start don't
//!   inherit it. stdin, stdout and stderr are `/dev/null`. Everything else is closed by the exec,
//!   including descriptors that C libraries opened without close-on-exec.
//!   What libpam and its modules open themselves, such as a connection to syslog, comes on top.
//! - A fixed `PATH`, and `XDG_RUNTIME_DIR` and `KRB5CCNAME`, which the keyring and Kerberos
//!   modules use to find what they refresh.
//! - No terminal: it is a session leader of its own.
//!
//! Its signal mask and handlers are reset. It is not dumpable and has no core dumps. That does
//! not get in the way of the setuid `unix_chkpwd` that `pam_unix` runs; `no_new_privs` would, so
//! it must not be set.
//!
//! # Starting it by hand
//!
//! It gives an attacker nothing. It has no privileges, takes no user and no service name, and does
//! what any program can do with libpam: ask whether an answer is right for the user who runs it.
//! Its verdict goes to whoever holds the other end of the socket, which is not the daemon.
//!
//! # `pam_faillock`
//!
//! `pam_faillock` records a failure when the stack gets to its `authfail` line, also when the
//! conversation function returned an error. What an abandoned prompt does depends on whether PAM
//! was given an answer before:
//!
//! - **No answer yet:** it must not make it back to PAM. The helper exits on the spot when the
//!   socket closes, and nothing is recorded.
//! - **An answer was given:** it may have been wrong without `authfail` having been reached, because
//!   the next module asks first (`pam_systemd_home` asks several times before `pam_unix` gets its turn). This
//!   question and every later one fail with `PAM_CONV_ERR`, so the stack runs to its end and records
//!   the attempt. After a right first answer that is a recorded failure too, as when a login is
//!   abandoned at its second factor.
//!
//! This relies on the daemon leaving the helper alive. If the daemon itself is killed, the kernel kills
//! the helper with it, and an answer whose stack was not finished goes unrecorded. Someone
//! who can kill the daemon runs as the user already and doesn't need the lock screen to guess.
//!
//! # Testing without touching an account
//!
//! The real service is [`SERVICE`] from the system configuration, and a wrong answer to it counts
//! against the user. The function that opens it is not compiled into this crate's tests. What
//! they have instead is `pam_start_confdir` with a directory of their own, and that function and the
//! variable naming the directory don't exist outside `cfg(test)`. So there is no argument,
//! variable, setting or message that makes a real build use another configuration.

use std::ffi::{CStr, CString, OsStr, OsString, c_char, c_int, c_void};
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdStream;
use std::process::Stdio;
use std::ptr;

use pam_sys::{pam_conv, pam_handle_t, pam_message, pam_response};
use splinter_ipc::schema::auth::AuthPromptStyle;
use splinter_ipc::secret::wipe_bytes;
use tokio::net::UnixStream;
use tokio::process::{Child, Command};

use super::proto::{
    ChildDecoder, ChildFrame, MAX_PROMPT_MESSAGE, MAX_RESULT_MESSAGE, PromptFrame, ProtoError,
    ResponseDecoder, ResponseFrame, ResultFrame, encode_prompt, encode_response, encode_result,
};

/// The PAM service that is used, always.
///
/// `login`, as in zig. Every distribution ships it, so nothing has to be installed in `/etc`,
/// and it is what swaylock and hyprlock include in their own files: the screen unlocks with
/// what logs the user in on a terminal, account restrictions included. If the file is missing, PAM
/// uses `other`, which denies.
pub const SERVICE: &str = "login";

/// The one argument that makes the binary the PAM helper. Not in the usage text: only the daemon
/// uses it.
pub const HELPER_ARG: &str = "--internal-pam-helper";

/// Variables passed on to the helper. Everything else is dropped.
const KEEP_ENV: [&str; 2] = ["XDG_RUNTIME_DIR", "KRB5CCNAME"];
const HELPER_PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// Prompts PAM may send in one call. Its own limit is the same.
const MAX_MESSAGES: usize = 32;

/// Whether the process was started as the PAM helper. `args` include the program name.
pub fn requested(args: impl IntoIterator<Item = OsString>) -> bool {
    let mut args = args.into_iter().skip(1);
    args.next().is_some_and(|arg| arg == HELPER_ARG) && args.next().is_none()
}

// ---------------------------------------------------------------------------
// The daemon's side
// ---------------------------------------------------------------------------

/// How helpers are started. In a real build there is nothing to choose.
#[derive(Debug, Clone, Default)]
pub(super) struct Launcher {
    /// Without one, nothing is started.
    #[cfg(test)]
    pub test: Option<super::tests::TestHelper>,
}

/// Why no more frames come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lost {
    /// The helper exited or closed its end.
    Gone,
    /// It sent something that isn't a frame.
    Protocol(ProtoError),
}

/// A running helper. Dropping it kills the process.
pub(super) struct Helper {
    child: Child,
    stream: UnixStream,
    decoder: ChildDecoder,
}

impl Launcher {
    #[cfg(not(test))]
    fn command(&self) -> io::Result<Command> {
        let mut command = Command::new("/proc/self/exe");
        // PAM's syslog lines carry the program name.
        command.arg0("splinter-shell").arg(HELPER_ARG);
        command.env_clear();
        Ok(command)
    }

    #[cfg(test)]
    fn command(&self) -> io::Result<Command> {
        let test = self.test.as_ref();
        test.map(super::tests::TestHelper::command)
            .ok_or_else(|| io::Error::other("tests must name a private PAM directory"))
    }

    /// Starts a helper.
    ///
    /// Must run on the services thread, which lives as long as the daemon: the kernel kills the
    /// helper when the **thread** that forked it ends.
    pub fn spawn(&self) -> io::Result<Helper> {
        let (ours, theirs) = StdStream::pair()?;
        ours.set_nonblocking(true)?;
        let mut command = self.command()?;
        command.env("PATH", HELPER_PATH);
        for name in KEEP_ENV {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
            .current_dir("/")
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let parent = std::process::id().cast_signed();
        // SAFETY: `prepare` only makes system calls and doesn't allocate, so it is fine between
        // fork and exec.
        unsafe { command.pre_exec(move || prepare(parent)) };
        let child = command.spawn()?;
        // `command` still holds the helper's end. It has to go, or we'd never see the helper
        // close it.
        drop(command);
        Ok(Helper {
            child,
            stream: UnixStream::from_std(ours)?,
            decoder: ChildDecoder::new(),
        })
    }
}

/// Runs between fork and exec, after the standard descriptors are in place. Also used for polkit's
/// helper.
pub(crate) fn prepare(parent: libc::pid_t) -> io::Result<()> {
    let check = |result: c_int| match result {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    };
    // SAFETY: plain system calls on local data; `sigemptyset` initializes the set before use.
    unsafe {
        // An ignored signal stays ignored across exec. An ignored SIGCHLD would break `pam_unix`,
        // which waits for its helper. Fails for the few that can't be changed.
        for signal in 1..=libc::SIGRTMAX() {
            libc::signal(signal, libc::SIG_DFL);
        }
        // The daemon blocks the signals its signalfd reads.
        let mut none = MaybeUninit::uninit();
        libc::sigemptyset(none.as_mut_ptr());
        check(libc::sigprocmask(
            libc::SIG_SETMASK,
            none.as_ptr(),
            ptr::null_mut(),
        ))?;
        // No controlling terminal that a module could read from.
        check(libc::setsid())?;
        // It must not outlive the daemon with a password, however the daemon ends.
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL))?;
        if libc::getppid() != parent {
            return Err(io::Error::from_raw_os_error(libc::ESRCH));
        }
        no_core_dumps()?;
        // Rust opens everything close-on-exec, the C libraries in the daemon may not. Marking
        // rather than closing: std reports a failed exec through a descriptor of its own.
        check(libc::close_range(
            3,
            libc::c_uint::MAX,
            libc::CLOSE_RANGE_CLOEXEC as c_int,
        ))
    }
}

fn no_core_dumps() -> io::Result<()> {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: reads `none`.
    match unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Helper {
    #[cfg(test)]
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    /// Closes our end as the daemon's death would, without killing the process.
    #[cfg(test)]
    pub fn close_socket(&mut self) {
        let (other, _) = UnixStream::pair().unwrap();
        self.stream = other;
    }

    /// The next frame. Cancel safe.
    pub async fn frame(&mut self) -> Result<ChildFrame, Lost> {
        loop {
            match self.decoder.next_frame() {
                Ok(Some(frame)) => return Ok(frame),
                Ok(None) => {}
                Err(err) => return Err(Lost::Protocol(err)),
            }
            self.stream.readable().await.map_err(|_| Lost::Gone)?;
            let mut chunk = [0_u8; 1024];
            match self.stream.try_read(&mut chunk) {
                Ok(0) => return Err(Lost::Gone),
                Ok(n) => {
                    // The buffer holds the largest frame and has no complete one, so this fits
                    // unless the helper sends more than it was asked for.
                    if self.decoder.feed(&chunk[..n]) < n {
                        return Err(Lost::Protocol(ProtoError::MessageTooLong));
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Err(Lost::Gone),
            }
        }
    }

    /// Sends an answer. The frame is wiped afterwards. Not cancel safe.
    pub async fn answer(&mut self, frame: ResponseFrame) -> Result<(), Lost> {
        let bytes = encode_response(&frame).map_err(Lost::Protocol)?;
        drop(frame);
        let mut left = bytes.expose();
        while !left.is_empty() {
            self.stream.writable().await.map_err(|_| Lost::Gone)?;
            match self.stream.try_write(left) {
                Ok(n) => left = &left[n..],
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Err(Lost::Gone),
            }
        }
        Ok(())
    }

    /// Closes the sending half: no answer will come any more. The helper still reads what was sent
    /// before. See "pam_faillock" in the [module docs](self) for what it does then.
    pub fn hang_up(&self) {
        // Fails only if the helper is gone.
        let _ = rustix::net::shutdown(&self.stream, rustix::net::Shutdown::Write);
    }

    /// Waits for the process to end by itself.
    pub async fn exited(&mut self) {
        let _ = self.child.wait().await;
    }

    /// Kills it if it is still there, and reaps it. SIGKILL, because a module may handle or block
    /// anything else.
    pub async fn kill(mut self) {
        let _ = self.child.kill().await;
    }
}

/// The name of the user this process runs as. May block on NSS.
pub(super) fn current_user() -> Option<CString> {
    // SAFETY: always succeeds.
    user_name(unsafe { libc::getuid() })
}

/// The name of the user `uid`. May block on NSS.
pub(crate) fn user_name(uid: libc::uid_t) -> Option<CString> {
    let mut buffer = vec![0 as c_char; 16 * 1024];
    let mut entry = MaybeUninit::<libc::passwd>::uninit();
    let mut found = ptr::null_mut();
    // SAFETY: every pointer is valid for the call, and `buffer` outlives the use of the entry,
    // whose strings point into it.
    unsafe {
        let status = libc::getpwuid_r(
            uid,
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        );
        if status != 0 || found.is_null() || (*found).pw_name.is_null() {
            return None;
        }
        Some(CStr::from_ptr((*found).pw_name).to_owned())
    }
}

// ---------------------------------------------------------------------------
// The helper's side
// ---------------------------------------------------------------------------

/// Runs one PAM conversation over the socket on stdin, then exits.
///
/// Refuses before it touches PAM if stdin is not a socket, which is the case when somebody starts it
/// by hand. The exit code says nothing about the user: only a result frame does.
pub fn main() -> ! {
    let code = match run() {
        Ok(()) => 0,
        Err(_) => 1,
    };
    exit(code)
}

/// Exits without running destructors or `atexit` handlers.
fn exit(code: c_int) -> ! {
    // SAFETY: ends the process.
    unsafe { libc::_exit(code) }
}

fn run() -> io::Result<()> {
    // Before anything secret can arrive.
    harden()?;
    let channel = Channel::take_stdin()?;
    let user = current_user().ok_or_else(|| io::Error::other("no user name"))?;
    authenticate(channel, &user)
}

fn harden() -> io::Result<()> {
    no_core_dumps()?;
    // Tests read /proc/PID/fd, which this forbids. There is a test for it, too.
    #[cfg(test)]
    if std::env::var_os(super::tests::INSPECTABLE).is_some() {
        return Ok(());
    }
    // SAFETY: takes no pointers.
    match unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// The helper's end of the socket.
struct Channel {
    stream: StdStream,
    answers: ResponseDecoder,
    next_id: u32,
    /// PAM was given an answer to a question, so its stack has to run to the end.
    answered: bool,
    /// The daemon hung up.
    gone: bool,
}

impl Channel {
    /// Moves the socket from stdin to a close-on-exec descriptor and leaves `/dev/null` there.
    fn take_stdin() -> io::Result<Self> {
        let stdin = io::stdin();
        let unix =
            rustix::net::sockopt::socket_domain(stdin.as_fd())? == rustix::net::AddressFamily::UNIX;
        let stream =
            rustix::net::sockopt::socket_type(stdin.as_fd())? == rustix::net::SocketType::STREAM;
        if !unix || !stream {
            return Err(io::Error::other("stdin is not the daemon's socket"));
        }
        let socket = stdin.as_fd().try_clone_to_owned()?;
        let null = std::fs::File::open("/dev/null")?;
        // SAFETY: both descriptors are open; replaces stdin, which nothing else uses.
        if unsafe { libc::dup2(null.as_raw_fd(), 0) } == -1 {
            return Err(io::Error::last_os_error());
        }
        // Rust ignores SIGPIPE at startup, and modules' children would inherit that. The helper's
        // own writes don't raise it, see `send`.
        // SAFETY: no handler is installed.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
        Ok(Self {
            stream: StdStream::from(socket),
            answers: ResponseDecoder::new(),
            next_id: 0,
            answered: false,
            gone: false,
        })
    }

    /// Shows a message and waits for its answer. Every message gets one, an empty one for those
    /// that don't ask. `None` once the daemon hung up.
    ///
    /// If it hangs up before PAM was given any answer, this doesn't return: see "pam_faillock" in
    /// the [module docs](self).
    fn ask(&mut self, style: AuthPromptStyle, message: String) -> Option<ResponseFrame> {
        if self.gone {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        let frame = PromptFrame { style, id, message };
        let answer = encode_prompt(&frame)
            .ok()
            .filter(|bytes| self.send(bytes).is_ok())
            .and_then(|_| self.receive())
            .filter(|answer| answer.id == id);
        if answer.is_none() {
            if !self.answered {
                exit(1);
            }
            self.gone = true;
        }
        answer
    }

    /// Writes all of `bytes`. Without SIGPIPE, whose default action would end the helper before the
    /// stack is through and before `pam_end` wiped the password.
    fn send(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            match rustix::net::send(&self.stream, bytes, rustix::net::SendFlags::NOSIGNAL) {
                Ok(sent) => bytes = &bytes[sent..],
                Err(rustix::io::Errno::INTR) => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok(())
    }

    fn receive(&mut self) -> Option<ResponseFrame> {
        loop {
            if let Some(frame) = self.answers.next_frame().ok()? {
                return Some(frame);
            }
            let mut chunk = [0_u8; 1024];
            let taken = match self.stream.read(&mut chunk) {
                Ok(0) => None,
                Ok(n) => (self.answers.feed(&chunk[..n]) == n).then_some(()),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => Some(()),
                Err(_) => None,
            };
            wipe_bytes(&mut chunk);
            taken?;
        }
    }
}

/// Opens the PAM transaction for `user`.
///
/// # Safety
///
/// `conversation` and what it points to must outlive the handle.
#[cfg(not(test))]
unsafe fn start(
    user: &CStr,
    conversation: &pam_conv,
    handle: &mut *mut pam_handle_t,
) -> io::Result<c_int> {
    let service = CString::new(SERVICE)?;
    // SAFETY: every pointer is valid; the rest is the caller's contract.
    Ok(unsafe { pam_sys::pam_start(service.as_ptr(), user.as_ptr(), conversation, handle) })
}

/// The tests' version: only ever a directory of the test's own. See the [module docs](self).
///
/// # Safety
///
/// As above.
#[cfg(test)]
unsafe fn start(
    user: &CStr,
    conversation: &pam_conv,
    handle: &mut *mut pam_handle_t,
) -> io::Result<c_int> {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::env::var_os(super::tests::CONFDIR)
        .ok_or_else(|| io::Error::other("no private PAM directory"))?;
    let dir = CString::new(dir.as_bytes())?;
    // SAFETY: every pointer is valid; the rest is the caller's contract.
    Ok(unsafe {
        pam_sys::pam_start_confdir(
            super::tests::TEST_SERVICE.as_ptr(),
            user.as_ptr(),
            conversation,
            dir.as_ptr(),
            handle,
        )
    })
}

/// Authenticates `user` and reports the result.
///
/// Three steps, and all but the last must succeed:
///
/// 1. `pam_authenticate`.
/// 2. `pam_acct_mgmt`, as in zig: a locked or expired account doesn't unlock. An expired
///    **password** doesn't either. Changing it takes a second conversation that a lock screen
///    doesn't have; logging in on a terminal offers it.
/// 3. `pam_setcred` with `PAM_REFRESH_CRED`, as swaylock does and zig did not. It renews what a
///    session holds, such as Kerberos tickets. The user has been accepted by then, so
///    a failure is ignored.
///
/// No PAM session is opened: the one from the login is still there.
fn authenticate(mut channel: Channel, user: &CStr) -> io::Result<()> {
    // Every use of the channel from here on goes through this one pointer: PAM calls `converse` with
    // it, and in between it is reborrowed for a moment. `channel` itself isn't touched again.
    let channel: *mut Channel = &raw mut channel;
    let conversation = pam_conv {
        conv: Some(converse),
        appdata_ptr: channel.cast(),
    };
    let mut handle = ptr::null_mut();
    // SAFETY: `conversation` and the channel live until after `pam_end`, at the end of this function.
    let mut status = unsafe { start(user, &conversation, &mut handle) }?;
    if handle.is_null() {
        // SAFETY: the pointer is valid and nobody else uses it now.
        return send_result(unsafe { &*channel }, pam_sys::PAM_SYSTEM_ERR, None);
    }
    // SAFETY: the handle is valid until `pam_end`, which is the last to use it.
    unsafe {
        if status == pam_sys::PAM_SUCCESS {
            status = pam_sys::pam_authenticate(handle, 0);
        }
        if status == pam_sys::PAM_SUCCESS {
            status = pam_sys::pam_acct_mgmt(handle, 0);
        }
        if status == pam_sys::PAM_SUCCESS {
            pam_sys::pam_setcred(handle, pam_sys::PAM_REFRESH_CRED);
        }
        let reason = pam_sys::pam_strerror(handle, status);
        let reason =
            (!reason.is_null()).then(|| CStr::from_ptr(reason).to_string_lossy().into_owned());
        // Before `pam_end`, whose cleanup is up to the modules and may take its time. No PAM call
        // is running, so the reborrow is the only one. Fails if nobody waits for the result.
        let sent = send_result(&*channel, status, reason);
        // Wipes PAM's own copies of the password.
        pam_sys::pam_end(handle, status);
        sent
    }
}

fn send_result(channel: &Channel, pam_status: c_int, reason: Option<String>) -> io::Result<()> {
    let ok = pam_status == pam_sys::PAM_SUCCESS;
    let frame = ResultFrame {
        ok,
        pam_status,
        message: reason
            .filter(|_| !ok)
            .map(|reason| shortened(reason, MAX_RESULT_MESSAGE)),
    };
    let bytes = encode_result(&frame).map_err(io::Error::other)?;
    channel.send(&bytes)
}

/// `text` cut to at most `max` bytes, at a character boundary.
fn shortened(mut text: String, max: usize) -> String {
    text.truncate(text.floor_char_boundary(max));
    text
}

/// The conversation function PAM modules call. A panic in here aborts the helper, which the daemon
/// sees as a failure.
unsafe extern "C" fn converse(
    count: c_int,
    messages: *mut *const pam_message,
    responses: *mut *mut pam_response,
    data: *mut c_void,
) -> c_int {
    let count = match usize::try_from(count) {
        Ok(count @ 1..=MAX_MESSAGES) => count,
        _ => return pam_sys::PAM_CONV_ERR,
    };
    if messages.is_null() || responses.is_null() || data.is_null() {
        return pam_sys::PAM_CONV_ERR;
    }
    // SAFETY: `data` is the channel `authenticate` passed in, not used by anyone else during a PAM
    // call. Linux-PAM passes an array of `count` message pointers.
    let (channel, messages) = unsafe {
        (
            &mut *data.cast::<Channel>(),
            std::slice::from_raw_parts(messages, count),
        )
    };
    let Some(mut replies) = Replies::new(count) else {
        return pam_sys::PAM_BUF_ERR;
    };
    let mut asked = false;
    for (index, &message) in messages.iter().enumerate() {
        if message.is_null() {
            return pam_sys::PAM_CONV_ERR;
        }
        // SAFETY: checked for null; PAM keeps the messages valid during the call.
        let (style, text) = unsafe { ((*message).msg_style, (*message).msg) };
        let (style, asks) = match style {
            pam_sys::PAM_PROMPT_ECHO_OFF => (AuthPromptStyle::EchoOff, true),
            pam_sys::PAM_PROMPT_ECHO_ON => (AuthPromptStyle::EchoOn, true),
            pam_sys::PAM_ERROR_MSG => (AuthPromptStyle::ErrorMsg, false),
            pam_sys::PAM_TEXT_INFO => (AuthPromptStyle::TextInfo, false),
            // Binary and radio prompts, which no login uses.
            _ => return pam_sys::PAM_CONV_ERR,
        };
        let text = if text.is_null() {
            String::new()
        } else {
            // SAFETY: a C string that PAM keeps valid during the call.
            unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned()
        };
        let answer = channel.ask(style, shortened(text, MAX_PROMPT_MESSAGE));
        // A message that asks nothing can go unseen.
        if asks {
            let Some(answer) = answer else {
                return pam_sys::PAM_CONV_ERR;
            };
            asked = true;
            let text = answer.text.as_ref().map_or(&[][..], |text| text.expose());
            if !replies.set(index, text) {
                return pam_sys::PAM_BUF_ERR;
            }
        }
    }
    // Only now does PAM get to judge them.
    channel.answered |= asked;
    // SAFETY: `responses` is where PAM wants the array, which it frees.
    unsafe { *responses = replies.into_raw() };
    pam_sys::PAM_SUCCESS
}

/// The array of answers PAM gets, in C memory because PAM frees it. Wiped and freed here if it
/// isn't handed over.
struct Replies {
    items: *mut pam_response,
    count: usize,
}

impl Replies {
    fn new(count: usize) -> Option<Self> {
        // SAFETY: zeroed memory is a valid array of responses without text.
        let items = unsafe { libc::calloc(count, size_of::<pam_response>()) };
        (!items.is_null()).then_some(Self {
            items: items.cast(),
            count,
        })
    }

    /// Copies `text` into answer `index`, which must be below the count. `false` when out of memory.
    fn set(&mut self, index: usize, text: &[u8]) -> bool {
        // SAFETY: the allocation is one byte longer than the text and zeroed, so the copy fits and
        // ends in a NUL. `index` is in range.
        unsafe {
            let copy = libc::calloc(text.len() + 1, 1).cast::<u8>();
            if copy.is_null() {
                return false;
            }
            ptr::copy_nonoverlapping(text.as_ptr(), copy, text.len());
            (*self.items.add(index)).resp = copy.cast();
        }
        true
    }

    fn into_raw(self) -> *mut pam_response {
        let items = self.items;
        std::mem::forget(self);
        items
    }
}

impl Drop for Replies {
    fn drop(&mut self) {
        // SAFETY: the array is ours, and each text is null or a C string from `set`.
        unsafe {
            for index in 0..self.count {
                let text = (*self.items.add(index)).resp;
                if !text.is_null() {
                    let len = libc::strlen(text);
                    wipe_bytes(std::slice::from_raw_parts_mut(text.cast(), len));
                    libc::free(text.cast());
                }
            }
            libc::free(self.items.cast());
        }
    }
}

/// Whether `name` is the user this process runs as. May block on NSS.
pub(super) fn is_current_user(name: &OsStr) -> bool {
    use std::os::unix::ffi::OsStrExt;
    current_user().is_some_and(|user| user.as_bytes() == name.as_bytes())
}
