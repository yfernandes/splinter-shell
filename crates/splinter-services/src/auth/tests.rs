//! Real helpers, real libpam and the real broker, with PAM configurations made here.
//!
//! No test can reach an account: see "Testing without touching an account" in
//! [`child`](super::child). The stacks below use `pam_permit`, `pam_deny`, `pam_echo`,
//! `pam_faildelay`, `pam_ftp` (which only asks and stores the answer) and `pam_exec`. The last asks for a "Password: " and gives it to a script of ours,
//! which compares it with a fixed word. None of them looks at the user or at faillock's records.
//!
//! The helper is this test binary, started again to run [`helper_process`] alone.

use std::ffi::{CStr, OsString};
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use calloop::EventLoop;
use calloop::channel::{Event, channel};
use serde_json::{Value, json};
use splinter_ipc::broker::{Broker, ClientId};
use splinter_ipc::{Envelope, MessageType};
use tokio::process::Command;

use super::child::{HELPER_ARG, Launcher, Lost, requested};
use super::proto::{ChildFrame, ResponseFrame, Secret};
use super::{Authenticated, Options, declare};
use crate::runtime::Services;

/// Names the private PAM directory for the helper. Only read in tests.
pub(super) const CONFDIR: &str = "SPLINTER_TEST_PAM_CONFDIR";
/// Leaves the helper dumpable, so that a test may look at its descriptors.
pub(super) const INSPECTABLE: &str = "SPLINTER_TEST_PAM_INSPECTABLE";
/// Not a service any system has, in case the directory were ever ignored.
pub(super) const TEST_SERVICE: &CStr = c"splinter-test-only";

const RIGHT: &str = "correct-horse-battery";
const WRONG: &str = "wrong-staple-zebra";
const LIMIT: Duration = Duration::from_secs(20);

/// How a test's helpers are started.
#[derive(Debug, Clone)]
pub(super) struct TestHelper {
    confdir: PathBuf,
    inspectable: bool,
    /// Runs this instead of the helper.
    program: Option<Vec<OsString>>,
}

impl TestHelper {
    pub(super) fn command(&self) -> Command {
        let mut command = match &self.program {
            Some(words) => {
                let mut command = Command::new(&words[0]);
                command.args(&words[1..]);
                command
            }
            None => {
                let mut command = Command::new("/proc/self/exe");
                command.args(["auth::tests::helper_process", "--exact", "--ignored"]);
                command
            }
        };
        command.env_clear().env(CONFDIR, &self.confdir);
        if self.inspectable {
            command.env(INSPECTABLE, "1");
        }
        command
    }
}

/// The helper's `main`. Does nothing when a person runs the ignored tests.
#[test]
#[ignore = "the other tests start it as their helper process"]
fn helper_process() {
    if std::env::var_os(CONFDIR).is_some() {
        super::child::main();
    }
}

/// A PAM directory with one service, gone at the end of the test.
struct Pam {
    dir: PathBuf,
}

impl Pam {
    fn new(stack: impl FnOnce(&Path) -> String) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "splinter-pam-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        let stack = stack(&dir);
        fs::write(dir.join(TEST_SERVICE.to_str().unwrap()), stack).unwrap();
        // As on a real system. Without it libpam complains to syslog, on one more socket.
        fs::write(dir.join("other"), "auth required pam_deny.so\n").unwrap();
        Self { dir }
    }

    /// Asks once. Like `pam_unix` between the lines of `pam_faillock`: a failure of any kind goes on
    /// to a line that records it, here in the file `recorded`.
    fn asking() -> Self {
        Self::new(|dir| {
            let check = script(dir, "check", &format!("[ \"$(tr -d '\\0')\" = {RIGHT} ]"));
            format!(
                "auth [success=1 default=bad] pam_exec.so quiet quiet_log expose_authtok {check}\n\
                 auth [default=die] pam_exec.so quiet quiet_log /usr/bin/touch {}\n\
                 auth required pam_permit.so\n\
                 account required pam_permit.so\n",
                dir.join("recorded").display()
            )
        })
    }

    /// Asks twice, like `pam_systemd_home` before `pam_unix`, or a password and then a second
    /// factor. A first answer that is wrong leads to the second question, not to the record.
    fn asking_twice() -> Self {
        Self::new(|dir| {
            let check = script(dir, "check", &format!("[ \"$(tr -d '\\0')\" = {RIGHT} ]"));
            // `pam_exec` asks only when no password is stored. `pam_ftp` always asks and stores it.
            format!(
                "auth optional pam_ftp.so\n\
                 auth optional pam_ftp.so\n\
                 auth [success=1 default=bad] pam_exec.so quiet quiet_log expose_authtok {check}\n\
                 auth [default=die] pam_exec.so quiet quiet_log /usr/bin/touch {}\n\
                 auth required pam_permit.so\n\
                 account required pam_permit.so\n",
                dir.join("recorded").display()
            )
        })
    }

    fn recorded(&self) -> bool {
        self.dir.join("recorded").exists()
    }

    fn helper(&self) -> TestHelper {
        TestHelper {
            confdir: self.dir.clone(),
            inspectable: false,
            program: None,
        }
    }

    fn options(&self) -> Options {
        with(self.helper())
    }
}

impl Drop for Pam {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Writes a shell script and returns the words that run it.
fn script(dir: &Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    format!("/bin/sh {}", path.display())
}

fn with(helper: TestHelper) -> Options {
    Options {
        launcher: Launcher { test: Some(helper) },
        ..Options::default()
    }
}

/// A broker with the auth service and one client that sees every `auth.*` event.
struct Bus {
    event_loop: EventLoop<'static, Main>,
    main: Main,
    ids: u32,
}

struct Main {
    broker: Broker,
    services: Services,
    client: ClientId,
    received: Vec<Envelope>,
    proofs: Vec<Authenticated>,
}

impl Bus {
    fn new(options: Options) -> Self {
        let event_loop: EventLoop<'static, Main> = EventLoop::try_new().unwrap();
        let (services, messages) = Services::spawn().unwrap();
        let (lock, proofs) = channel();
        let handle = event_loop.handle();
        handle
            .insert_source(messages, |event, _, main: &mut Main| {
                if let Event::Msg(message) = event {
                    main.services.apply(&mut main.broker, message);
                }
            })
            .unwrap();
        handle
            .insert_source(proofs, |event, _, main: &mut Main| {
                if let Event::Msg(proof) = event {
                    main.proofs.push(proof);
                }
            })
            .unwrap();
        let mut broker = Broker::new();
        let client = broker.connect();
        broker.subscribe(client, "auth.*").unwrap();
        let mut main = Main {
            broker,
            services,
            client,
            received: Vec::new(),
            proofs: Vec::new(),
        };
        main.services
            .register(&mut main.broker, declare(options, Some(lock)))
            .unwrap();
        Self {
            event_loop,
            main,
            ids: 0,
        }
    }

    /// Runs the loop until `done`, at most until `LIMIT`.
    fn until<T>(&mut self, what: &str, mut done: impl FnMut(&Main) -> Option<T>) -> T {
        let deadline = Instant::now() + LIMIT;
        loop {
            while let Some(out) = self.main.broker.drain_one() {
                self.main.received.push(out.envelope);
            }
            if let Some(found) = done(&self.main) {
                return found;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}");
            self.event_loop
                .dispatch(Some(left), &mut self.main)
                .unwrap();
        }
    }

    /// Lets the loop run for a while, for what must not happen.
    fn idle(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            self.event_loop
                .dispatch(Some(left), &mut self.main)
                .unwrap();
            while let Some(out) = self.main.broker.drain_one() {
                self.main.received.push(out.envelope);
            }
        }
    }

    fn call(&mut self, channel: &str, payload: Value) -> Value {
        self.ids += 1;
        let id = self.ids.to_string();
        let mut envelope = Envelope::new(MessageType::Command);
        envelope.id = Some(id.clone());
        envelope.channel = Some(channel.to_owned());
        envelope.payload = payload;
        self.main.broker.handle(self.main.client, envelope).unwrap();
        self.until("a reply", |main| {
            let mut all = main.received.iter();
            let reply = all.find(|e| e.id.as_deref() == Some(&id))?;
            assert_eq!(reply.kind, MessageType::Reply, "{reply:?}");
            Some(reply.payload.clone())
        })
    }

    fn begin(&mut self) -> String {
        let reply = self.call("auth.begin", json!({}));
        assert_eq!(reply["ok"], true, "{reply}");
        reply["conversation_id"].as_str().unwrap().to_owned()
    }

    /// Waits for an open question and returns its id.
    fn asked(&mut self, id: &str) -> u32 {
        self.until("a question", |main| {
            let prompts = main.events("auth.prompt", id);
            let asks = prompts
                .iter()
                .find(|p| p["style"] == "echo_off" || p["style"] == "echo_on")?;
            u32::try_from(asks["prompt_id"].as_u64()?).ok()
        })
    }

    fn respond(&mut self, id: &str, prompt_id: u32, response: &str) -> Value {
        self.call(
            "auth.respond",
            json!({ "conversation_id": id, "prompt_id": prompt_id, "response": response }),
        )
    }

    fn cancel(&mut self, id: &str) -> Value {
        self.call("auth.cancel", json!({ "conversation_id": id }))
    }

    fn result(&mut self, id: &str) -> Value {
        self.until("a result", |main| {
            main.events("auth.result", id).first().cloned()
        })
    }

    /// Checks that `id` ends without success, once, and that the lock got nothing.
    fn fails(&mut self, id: &str) -> Value {
        let result = self.result(id);
        assert_eq!(result["ok"], false, "{result}");
        self.idle(Duration::from_millis(200));
        assert_eq!(self.main.events("auth.result", id).len(), 1);
        assert!(self.main.proofs.is_empty());
        result
    }
}

impl Main {
    fn events(&self, channel: &str, id: &str) -> Vec<Value> {
        self.received
            .iter()
            .filter(|e| e.kind == MessageType::Event && e.channel.as_deref() == Some(channel))
            .filter(|e| e.payload["conversation_id"] == id)
            .map(|e| e.payload.clone())
            .collect()
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// The helpers of this test, found by the variable that names its directory. Only for inspectable
/// ones, because the environment of the others can't be read either.
fn helper_pid(dir: &Path) -> u32 {
    let wanted = format!("{CONFDIR}={}", dir.display());
    let is_helper = |pid: &u32| {
        fs::read(format!("/proc/{pid}/environ"))
            .is_ok_and(|env| env.split(|b| *b == 0).any(|var| var == wanted.as_bytes()))
    };
    let mut found = None;
    wait_for("the helper", || {
        let pids = fs::read_dir("/proc").unwrap().flatten();
        found = pids
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .find(is_helper);
        found.is_some()
    });
    found.unwrap()
}

fn status_line(pid: u32, name: &str) -> String {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix(name));
    line.unwrap().trim_start_matches(':').trim().to_owned()
}

#[test]
fn the_right_answer_ends_in_one_success() {
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let before = Instant::now();
    let id = bus.begin();
    let prompt = bus.asked(&id);
    assert_eq!(
        bus.main.events("auth.prompt", &id)[0]["message"],
        "Password: "
    );
    assert!(bus.main.events("auth.result", &id).is_empty());
    assert_eq!(bus.respond(&id, prompt, RIGHT)["ok"], true);
    assert_eq!(bus.result(&id)["ok"], true);
    bus.idle(Duration::from_millis(200));
    assert_eq!(bus.main.events("auth.result", &id).len(), 1);
    // The lock's own message, with what it needs to tell whose conversation it was.
    let [proof] = bus.main.proofs.as_slice() else {
        panic!("{:?}", bus.main.proofs)
    };
    assert_eq!(proof.conversation_id(), id);
    assert!(proof.began() >= before && proof.began() <= Instant::now());
    assert!(!pam.recorded());
}

#[test]
fn a_wrong_answer_ends_in_one_failure() {
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    let prompt = bus.asked(&id);
    bus.respond(&id, prompt, WRONG);
    let result = bus.fails(&id);
    assert!(result["reason"].is_string(), "{result}");
    assert!(pam.recorded());
}

#[test]
fn an_answer_is_taken_only_for_the_open_prompt() {
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    let prompt = bus.asked(&id);
    assert_eq!(bus.respond("auth-0", prompt, RIGHT)["ok"], false);
    assert_eq!(bus.respond(&id, prompt + 1, RIGHT)["ok"], false);
    assert_eq!(bus.respond(&id, prompt, "a\0b")["ok"], false);
    assert_eq!(bus.respond(&id, prompt, &"x".repeat(5000))["ok"], false);
    // None of that used the prompt up.
    assert_eq!(bus.respond(&id, prompt, RIGHT)["ok"], true);
    assert_eq!(bus.respond(&id, prompt, RIGHT)["ok"], false);
    assert_eq!(bus.result(&id)["ok"], true);
}

#[test]
fn no_question_at_all() {
    let pam = Pam::new(|_| "auth required pam_permit.so\naccount required pam_permit.so\n".into());
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    assert_eq!(bus.result(&id)["ok"], true);
    drop(bus);

    let pam = Pam::new(|_| "auth required pam_deny.so\naccount required pam_permit.so\n".into());
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    bus.fails(&id);
}

#[test]
fn a_refused_account_is_a_failure() {
    let pam = Pam::new(|_| "auth required pam_permit.so\naccount required pam_deny.so\n".into());
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    bus.fails(&id);
}

#[test]
fn a_missing_service_is_a_failure() {
    let pam = Pam::asking();
    fs::remove_file(pam.dir.join(TEST_SERVICE.to_str().unwrap())).unwrap();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    bus.fails(&id);
}

#[test]
fn cancel_ends_at_once_and_records_nothing() {
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    bus.asked(&id);
    assert_eq!(bus.cancel(&id)["ok"], true);
    assert_eq!(bus.fails(&id)["reason"], "cancelled");
    assert_eq!(bus.cancel(&id)["ok"], false);
    assert_eq!(bus.respond(&id, 0, RIGHT)["ok"], false);
    drop(bus);
    assert!(!pam.recorded());
}

#[test]
fn cancel_does_not_undo_a_wrong_answer() {
    let pam = Pam::new(|dir| {
        let check = script(dir, "check", "cat >/dev/null; sleep 0.5; exit 1");
        format!(
            "auth [success=1 default=bad] pam_exec.so quiet quiet_log expose_authtok {check}\n\
             auth [default=die] pam_exec.so quiet quiet_log /usr/bin/touch {}\n\
             auth required pam_permit.so\naccount required pam_permit.so\n",
            dir.join("recorded").display()
        )
    });
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    let prompt = bus.asked(&id);
    bus.respond(&id, prompt, WRONG);
    let asked = Instant::now();
    bus.cancel(&id);
    assert_eq!(bus.result(&id)["reason"], "cancelled");
    assert!(asked.elapsed() < Duration::from_millis(400));
    assert!(!pam.recorded());
    wait_for("the attempt to be recorded", || pam.recorded());
    bus.fails(&id);
}

/// Answers the first of two questions wrong and returns the second one's id.
fn wrong_then_asked(bus: &mut Bus, id: &str) -> u32 {
    let first = bus.asked(id);
    assert_eq!(bus.respond(id, first, WRONG)["ok"], true);
    bus.until("a second question", |main| {
        let prompts = main.events("auth.prompt", id);
        u32::try_from(prompts.get(1)?["prompt_id"].as_u64()?).ok()
    })
}

#[test]
fn a_second_question_is_answered_like_the_first() {
    let pam = Pam::asking_twice();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    let second = wrong_then_asked(&mut bus, &id);
    bus.respond(&id, second, RIGHT);
    assert_eq!(bus.result(&id)["ok"], true);
    assert!(!pam.recorded());
}

#[test]
fn cancel_at_the_first_of_two_questions_records_nothing() {
    let pam = Pam::asking_twice();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    bus.asked(&id);
    bus.cancel(&id);
    bus.fails(&id);
    drop(bus);
    assert!(!pam.recorded());
}

#[test]
fn cancel_at_the_second_question_records_the_first_answer() {
    let pam = Pam::asking_twice();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    wrong_then_asked(&mut bus, &id);
    assert!(!pam.recorded());
    let cancelled = Instant::now();
    bus.cancel(&id);
    assert_eq!(bus.result(&id)["reason"], "cancelled");
    assert!(cancelled.elapsed() < Duration::from_millis(400));
    wait_for("the attempt to be recorded", || pam.recorded());
    bus.fails(&id);
}

#[test]
fn a_timeout_at_the_second_question_records_the_first_answer() {
    let pam = Pam::asking_twice();
    let mut options = pam.options();
    options.idle = Duration::from_millis(1500);
    let mut bus = Bus::new(options);
    let id = bus.begin();
    wrong_then_asked(&mut bus, &id);
    assert_eq!(bus.fails(&id)["reason"], "timed out");
    wait_for("the attempt to be recorded", || pam.recorded());
}

#[test]
fn replacing_at_the_second_question_records_the_first_answer() {
    let pam = Pam::asking_twice();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    wrong_then_asked(&mut bus, &id);
    for _ in 0..4 {
        let other = bus.begin();
        bus.asked(&other);
    }
    assert_eq!(bus.fails(&id)["reason"], "replaced by a newer conversation");
    wait_for("the attempt to be recorded", || pam.recorded());
}

#[test]
fn stopping_the_service_records_the_first_answer() {
    let pam = Pam::asking_twice();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    wrong_then_asked(&mut bus, &id);
    let Main {
        mut broker,
        services,
        ..
    } = bus.main;
    assert!(services.shutdown(&mut broker, Duration::from_secs(5)));
    assert!(pam.recorded());
}

/// The daemon's end closing altogether, once while the helper waits for the second answer and once
/// before it even writes the question, which must not end it with SIGPIPE.
#[test]
fn a_vanished_daemon_after_an_answer_records_it() {
    for wait in [true, false] {
        let pam = Pam::asking_twice();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut helper = Launcher {
                test: Some(pam.helper()),
            }
            .spawn()
            .unwrap();
            let Ok(ChildFrame::Prompt(first)) = helper.frame().await else {
                panic!("no question")
            };
            let text = Some(Secret::from_bytes(WRONG.as_bytes()).unwrap());
            let answer = ResponseFrame { id: first.id, text };
            helper.answer(answer).await.unwrap();
            if wait {
                assert!(matches!(helper.frame().await, Ok(ChildFrame::Prompt(_))));
            }
            helper.close_socket();
            helper.exited().await;
        });
        assert!(pam.recorded(), "waiting: {wait}");
    }
}

#[test]
fn an_empty_answer_never_reaches_pam() {
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    let prompt = bus.asked(&id);
    for payload in [
        json!({ "conversation_id": id, "prompt_id": prompt, "response": "" }),
        json!({ "conversation_id": id, "prompt_id": prompt, "response": null }),
        json!({ "conversation_id": id, "prompt_id": prompt }),
    ] {
        let reply = bus.call("auth.respond", payload);
        assert_eq!(reply, json!({ "ok": false, "error": "empty response" }));
    }
    bus.idle(Duration::from_millis(200));
    assert!(bus.main.events("auth.result", &id).is_empty());
    assert!(!pam.recorded());
    // The prompt is still open.
    assert_eq!(bus.respond(&id, prompt, RIGHT)["ok"], true);
    assert_eq!(bus.result(&id)["ok"], true);
}

/// The daemon's end closing must not look like a wrong answer to PAM.
#[test]
fn a_vanished_daemon_records_nothing() {
    let pam = Pam::asking();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut helper = Launcher {
            test: Some(pam.helper()),
        }
        .spawn()
        .unwrap();
        assert!(matches!(helper.frame().await, Ok(ChildFrame::Prompt(_))));
        helper.close_socket();
        helper.exited().await;
    });
    assert!(!pam.recorded());
}

#[test]
fn a_crash_is_a_failure() {
    // The script's parent is the helper. Not SEGV: Rust's handler for that returns once.
    let pam = Pam::new(|dir| {
        let crash = script(dir, "crash", "kill -ABRT $PPID; sleep 1");
        format!(
            "auth required pam_exec.so quiet quiet_log {crash}\naccount required pam_permit.so\n"
        )
    });
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    bus.fails(&id);
}

#[test]
fn a_killed_helper_is_a_failure() {
    let pam = Pam::asking();
    let mut helper = pam.helper();
    helper.inspectable = true;
    let mut bus = Bus::new(with(helper));
    let id = bus.begin();
    bus.asked(&id);
    let pid = helper_pid(&pam.dir).cast_signed();
    // SAFETY: a process this test started.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    bus.fails(&id);
}

#[test]
fn garbage_and_exit_codes_are_failures() {
    let pam = Pam::asking();
    for (body, reason) in [
        ("printf garbage >&0; sleep 5", "protocol error"),
        // A success flag with a failing status.
        (
            r"printf '\001\001\007\000\000\000\000\000\000\000' >&0; sleep 5",
            "protocol error",
        ),
        // Half a success, and exit code 0.
        (r"printf '\001\001\000\000' >&0", "without a result"),
        ("exit 0", "without a result"),
    ] {
        let mut helper = pam.helper();
        helper.program = Some(vec!["/bin/sh".into(), "-c".into(), body.into()]);
        let mut bus = Bus::new(with(helper));
        let id = bus.begin();
        let result = bus.fails(&id);
        let got = result["reason"].as_str().unwrap();
        assert!(got.contains(reason), "{body}: {got}");
    }
}

#[test]
fn a_helper_that_cannot_start_is_an_error_reply() {
    let pam = Pam::asking();
    let mut helper = pam.helper();
    helper.program = Some(vec!["/nonexistent/helper".into()]);
    let mut options = vec![with(helper)];
    // What `service()` would do in a test: no private directory, so nothing starts.
    options.push(Options::default());
    for options in options {
        let mut bus = Bus::new(options);
        for _ in 0..5 {
            let reply = bus.call("auth.begin", json!({}));
            assert_eq!(reply["ok"], false);
            assert!(reply["error"].is_string());
            assert!(reply["conversation_id"].is_null());
        }
        bus.idle(Duration::from_millis(100));
        assert!(
            bus.main
                .received
                .iter()
                .all(|e| e.kind == MessageType::Reply)
        );
    }
}

#[test]
fn only_the_fixed_service_and_the_current_user() {
    // Nothing could be started here, so a refusal for another reason would show.
    let mut bus = Bus::new(Options::default());
    for service in ["sudo", "splinter-test-only", "../login", "LOGIN", ""] {
        let reply = bus.call("auth.begin", json!({ "service": service }));
        assert_eq!(reply["error"], "the PAM service can't be chosen");
    }
    for user in ["root", "", "nobody"] {
        let reply = bus.call("auth.begin", json!({ "user": user }));
        assert_eq!(reply["error"], "only the current user can be authenticated");
    }
    drop(bus);

    let me = super::child::current_user().unwrap();
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let reply = bus.call(
        "auth.begin",
        json!({ "service": "login", "user": me.to_str().unwrap() }),
    );
    assert_eq!(reply["ok"], true);
}

#[test]
fn messages_are_shown_and_need_no_answer() {
    let pam = Pam::new(|dir| {
        fs::write(dir.join("text"), "Look at the reader").unwrap();
        let check = script(dir, "check", "cat >/dev/null; exit 1");
        // Without `quiet`, pam_exec reports the failure as an error message.
        format!(
            "auth optional pam_echo.so file={}\n\
             auth required pam_exec.so quiet_log expose_authtok {check}\n\
             account required pam_permit.so\n",
            dir.join("text").display()
        )
    });
    let mut bus = Bus::new(pam.options());
    let id = bus.begin();
    let prompt = bus.asked(&id);
    // The information was acknowledged, so there is nothing left to answer.
    assert_eq!(bus.respond(&id, 0, "")["ok"], false);
    bus.respond(&id, prompt, WRONG);
    bus.fails(&id);
    let styles: Vec<_> = bus
        .main
        .events("auth.prompt", &id)
        .iter()
        .map(|p| (p["style"].clone(), p["message"].clone()))
        .collect();
    assert_eq!(styles.len(), 3, "{styles:?}");
    assert_eq!(styles[0].0, "text_info");
    assert!(styles[0].1.as_str().unwrap().contains("Look at the reader"));
    assert_eq!(styles[1].0, "echo_off");
    assert_eq!(styles[2].0, "error_msg");
}

#[test]
fn a_delay_after_a_failure_holds_up_nobody() {
    let pam = Pam::new(|_| {
        "auth optional pam_faildelay.so delay=4000000\nauth required pam_deny.so\n\
         account required pam_permit.so\n"
            .into()
    });
    let mut bus = Bus::new(pam.options());
    let start = Instant::now();
    let id = bus.begin();
    let other = bus.begin();
    assert_eq!(bus.cancel("auth-0")["ok"], false);
    bus.cancel(&id);
    bus.fails(&id);
    assert!(start.elapsed() < Duration::from_millis(1500));
    // The delay is random, from half to one and a half times the asked one.
    bus.fails(&other);
    assert!(start.elapsed() > Duration::from_millis(1500));
}

#[test]
fn conversations_run_side_by_side_and_the_oldest_makes_room() {
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    let ids: Vec<String> = (0..4)
        .map(|_| {
            let id = bus.begin();
            bus.asked(&id);
            id
        })
        .collect();
    let fifth = bus.begin();
    let prompt = bus.asked(&fifth);
    let replaced = bus.result(&ids[0]);
    assert_eq!(replaced["ok"], false);
    assert_eq!(replaced["reason"], "replaced by a newer conversation");
    // The others are not disturbed, and answers don't cross over.
    let second = bus.asked(&ids[1]);
    bus.respond(&ids[1], second, WRONG);
    bus.respond(&fifth, prompt, RIGHT);
    assert_eq!(bus.result(&ids[1])["ok"], false);
    assert_eq!(bus.result(&fifth)["ok"], true);
    for id in &ids[2..] {
        assert!(bus.main.events("auth.result", id).is_empty());
    }
}

#[test]
fn a_forgotten_conversation_times_out() {
    let pam = Pam::asking();
    let mut options = pam.options();
    options.idle = Duration::from_millis(1500);
    let mut bus = Bus::new(options);
    let id = bus.begin();
    bus.asked(&id);
    assert_eq!(bus.fails(&id)["reason"], "timed out");
    drop(bus);
    assert!(!pam.recorded());
}

#[test]
fn the_helper_holds_only_its_socket() {
    // Descriptors a careless C library would leak: a listening socket and a plain file.
    let pam = Pam::asking();
    let listener = UnixListener::bind(pam.dir.join("leak")).unwrap();
    let file = fs::File::open("/etc/hostname")
        .or(fs::File::open("/proc/version"))
        .unwrap();
    for fd in [listener.as_raw_fd(), file.as_raw_fd()] {
        // SAFETY: descriptors this test owns.
        assert_eq!(unsafe { libc::fcntl(fd, libc::F_SETFD, 0) }, 0);
    }
    // The daemon's threads block the signals its signalfd reads.
    // SAFETY: an initialized local set; changes this test's thread and those it starts.
    unsafe {
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
    let mut helper = pam.helper();
    helper.inspectable = true;
    let mut bus = Bus::new(with(helper));
    let id = bus.begin();
    bus.asked(&id);

    let pid = helper_pid(&pam.dir);
    let mut sockets = 0;
    for entry in fs::read_dir(format!("/proc/{pid}/fd")).unwrap() {
        let entry = entry.unwrap();
        let target = fs::read_link(entry.path()).unwrap();
        let target = target.to_str().unwrap();
        let number: u32 = entry.file_name().to_str().unwrap().parse().unwrap();
        if target.starts_with("socket:") {
            sockets += 1;
            assert!(number > 2);
        } else {
            assert_eq!(target, "/dev/null", "descriptor {number}");
            assert!(number <= 2);
        }
    }
    assert_eq!(sockets, 1);

    let environ = fs::read(format!("/proc/{pid}/environ")).unwrap();
    for var in environ.split(|b| *b == 0).filter(|var| !var.is_empty()) {
        let name = String::from_utf8_lossy(var);
        let name = name.split('=').next().unwrap();
        let known = [
            "PATH",
            "XDG_RUNTIME_DIR",
            "KRB5CCNAME",
            CONFDIR,
            INSPECTABLE,
        ];
        assert!(known.contains(&name), "{name}");
    }
    assert_eq!(status_line(pid, "SigBlk"), "0000000000000000");
    let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let core = limits.lines().find(|l| l.starts_with("Max core")).unwrap();
    assert_eq!(core.split_whitespace().nth(4), Some("0"), "{core}");
}

#[test]
fn the_helper_is_not_dumpable() {
    let pam = Pam::asking();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut helper = Launcher {
            test: Some(pam.helper()),
        }
        .spawn()
        .unwrap();
        assert!(matches!(helper.frame().await, Ok(ChildFrame::Prompt(_))));
        // The kernel gives the files of such a process to root.
        let owner = std::os::unix::fs::MetadataExt::uid(
            &fs::metadata(format!("/proc/{}/environ", helper.id().unwrap())).unwrap(),
        );
        assert_eq!(owner, 0);
        helper.kill().await;
    });
}

#[test]
fn the_helper_dies_with_the_thread_that_started_it() {
    let pam = Pam::asking();
    let launcher = Launcher {
        test: Some(pam.helper()),
    };
    let (send, receive) = mpsc::channel();
    let starter = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut helper = launcher.spawn().unwrap();
            assert!(matches!(helper.frame().await, Ok(ChildFrame::Prompt(_))));
            send.send(helper.id().unwrap()).unwrap();
            // Neither killed nor cut off by us, so only the kernel can end it.
            std::mem::forget(helper);
        });
    });
    let pid = receive.recv().unwrap().cast_signed();
    starter.join().unwrap();
    let mut status = 0;
    // SAFETY: waits for a child of this process that nobody else waits for.
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
    assert!(libc::WIFSIGNALED(status));
    assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
    assert!(!pam.recorded());
}

/// By hand there is no socket on stdin, and the helper leaves before it uses PAM.
#[test]
fn started_by_hand_it_does_nothing() {
    let pam = Pam::asking();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut command = pam.helper().command();
        command.stdin(std::process::Stdio::null());
        command.stdout(std::process::Stdio::null());
        let status = command.status().await.unwrap();
        assert_eq!(status.code(), Some(1));
    });
    assert!(!pam.recorded());
}

#[test]
fn the_helper_argument_stands_alone() {
    let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(requested(args(&["splinter-shell", HELPER_ARG])));
    assert!(!requested(args(&["splinter-shell"])));
    assert!(!requested(args(&[HELPER_ARG])));
    assert!(!requested(args(&["splinter-shell", HELPER_ARG, "login"])));
    assert!(!requested(args(&["splinter-shell", "ctl", HELPER_ARG])));
}

#[test]
fn a_frame_over_the_limit_is_refused() {
    let pam = Pam::asking();
    let mut helper = pam.helper();
    // A prompt that claims a message of 16 MiB.
    let body = r"printf '\000\000\000\000\000\000\000\000\000\001' >&0; sleep 5";
    helper.program = Some(vec!["/bin/sh".into(), "-c".into(), body.into()]);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut helper = Launcher { test: Some(helper) }.spawn().unwrap();
        assert!(matches!(helper.frame().await, Err(Lost::Protocol(_))));
        helper.kill().await;
    });
}

/// Collects everything the services log, at every level.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_answer_is_never_logged_or_published() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    // For all threads, because the service has its own. The other tests may log here, too.
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let pam = Pam::asking();
    let mut bus = Bus::new(pam.options());
    for (answer, ok) in [(WRONG, false), (RIGHT, true)] {
        let id = bus.begin();
        let prompt = bus.asked(&id);
        assert_eq!(bus.respond("auth-0", prompt, answer)["ok"], false);
        assert_eq!(bus.respond(&id, prompt, answer)["ok"], true);
        assert_eq!(bus.result(&id)["ok"], ok);
        assert_eq!(bus.respond(&id, prompt, answer)["ok"], false);
    }
    // The client subscribed to `auth.*`, as `ctl sub` would.
    let seen = serde_json::to_string(&bus.main.received).unwrap();
    let logged = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
    assert!(logged.contains("started"), "the log is captured: {logged}");
    for secret in [RIGHT, WRONG] {
        assert!(!seen.contains(secret));
        assert!(!logged.contains(secret));
    }
}
