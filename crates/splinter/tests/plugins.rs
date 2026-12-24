//! The plugin supervisor with real processes, without a compositor. Decisions and time are
//! tested in `src/plugins/tests.rs`.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use splinter_ipc::plugin::Limits;
use splinter_ipc::{Envelope, MessageType};

// The binary has no library target, so its modules are compiled into this test as well.
#[allow(dead_code, unused_imports)]
#[path = "../src/config/mod.rs"]
mod config;
#[allow(dead_code)]
#[path = "../src/plugins/mod.rs"]
mod plugins;
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;

const MANIFEST: &str = r#"
id = "test/NAME"
spec = 1
optional = ["system.log@1"]

[service]
runtime = "exec"
entry = "service"

[[provides]]
capability = "test.NAME@1"
visibility = "public"
state = ["value", "pids"]
commands = ["echo"]

[[setting]]
key = "secret"
type = "string"
default = "none"
"#;

/// The start of every shell service: `NAME` is the package name. `$line` is then the last line
/// read, and `put KEY JSON` publishes.
const SH: &str = r#"#!/bin/sh
say() { printf '%s\n' "$1"; }
put() { say "{\"v\":1,\"type\":\"set\",\"key\":\"plugin.test/NAME.$1\",\"payload\":$2}"; }
say '{"v":1,"type":"hello","payload":{"plugin":"test/NAME","spec":1,"requires":[],"optional":["system.log@1"]}}'
read -r line
"#;

const READY: &str = "say '{\"v\":1,\"type\":\"ready\"}'\n";

fn sh(name: &str, body: &str) -> String {
    format!("{SH}{body}").replace("NAME", name)
}

/// A service that answers `echo` until it is told to stop.
fn echo(name: &str) -> String {
    let body = r#"
say '{"v":1,"type":"handle","key":"plugin.test/NAME.echo"}'
say '{"v":1,"type":"ready"}'
while read -r line; do
  case $line in
    *'"type":"stop"'*) exit 0 ;;
    *'"type":"call"'*)
      id=${line#*'"id":"'}; id=${id%%'"'*}
      say "{\"v\":1,\"type\":\"result\",\"id\":\"$id\",\"payload\":\"pong\"}" ;;
  esac
done
"#;
    sh(name, body)
}

fn table(name: &str) -> String {
    format!("[plugins.{name}]\npackage = \"plugins/{name}\"\n")
}

fn options(term_ms: u64, kill_ms: u64) -> plugins::Options {
    plugins::Options {
        grace: plugins::Grace {
            term: Duration::from_millis(term_ms),
            kill: Duration::from_millis(kill_ms),
        },
        ..Default::default()
    }
}

/// Whether the process exists. A zombie that nobody reaped counts.
fn alive(pid: &str) -> bool {
    Path::new("/proc").join(pid.trim()).exists()
}

fn gone(pid: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

mod running_plugins {
    use super::support::{Files, Running, capture_log, log};
    use super::*;

    fn start(files: &Files, options: plugins::Options, names: &[&str]) -> Running {
        files.manifest(&names.iter().map(|name| table(name)).collect::<String>());
        let mut running = Running::new(options);
        running.load(files);
        running
    }

    /// Sends `ext.<alias>.echo` and waits for the answer.
    fn round_trip(running: &mut Running, alias: &str) -> Duration {
        let client = running.broker.connect();
        let command = Envelope {
            v: 1,
            kind: MessageType::Command,
            id: Some("1".into()),
            channel: Some(format!("ext.{alias}.echo")),
            payload: json!({}),
        };
        let start = Instant::now();
        running.broker.handle(client, command).unwrap();
        running.plugins.sync(&mut running.broker);
        let mut reply = None;
        running.until("the echo", |running| {
            while let Some(out) = running.broker.drain_one() {
                if out.client == client {
                    reply = Some(out.envelope);
                }
            }
            reply.is_some()
        });
        assert_eq!(reply.unwrap().payload, json!("pong"));
        running.broker.disconnect(client);
        start.elapsed()
    }

    #[test]
    fn a_service_starts_in_its_package_with_its_directories() {
        let files = Files::new("launch");
        let body = r#"
put value "\"$SPP_PLUGIN $(pwd)\""
put pids "\"$(ps -o pgid= -p $$ | tr -d ' ') $$\""
"#;
        files.package(
            "one",
            MANIFEST,
            &sh("one", &format!("{body}{READY}read -r line\n")),
        );
        let mut running = start(&files, options(3000, 2000), &["one"]);
        running.until("running", |r| r.state("one") == "running");
        let root = files.root.display();
        assert_eq!(
            running.value("one.value"),
            Some(json!(format!("test/one {root}/plugins/one")))
        );
        let pids = running.value("one.pids").unwrap();
        let (group, pid) = pids.as_str().unwrap().split_once(' ').unwrap();
        assert_eq!(group, pid, "it leads its own group");
        for dir in ["home/.local/share", "home/.cache"] {
            assert!(files.root.join(dir).join("test/plugins/test/one").is_dir());
        }
        // `stop` is the line it waits for, so this needs no signal.
        assert!(running.stop() < Duration::from_secs(2));
        assert!(gone(pid));
    }

    #[test]
    fn a_crash_restarts_it_after_a_second() {
        let files = Files::new("crash");
        let body = format!("put pids \"\\\"$$\\\"\"\n{READY}read -r line\n");
        files.package("one", MANIFEST, &sh("one", &body));
        let mut running = start(&files, options(3000, 2000), &["one"]);
        running.until("running", |r| r.state("one") == "running");
        let first = running.value("one.pids").unwrap();
        let first = first.as_str().unwrap().to_owned();
        let pid = rustix::process::Pid::from_raw(first.parse().unwrap()).unwrap();
        rustix::process::kill_process(pid, rustix::process::Signal::KILL).unwrap();
        running.until("the crash", |r| r.state("one") == "crashed");
        let crashed = Instant::now();
        assert_eq!(running.status("one")["reason"], "exit");
        assert_eq!(running.value("one.pids"), None, "its state is gone");
        running.until("the restart", |r| r.state("one") == "running");
        assert!(crashed.elapsed() >= Duration::from_millis(990));
        assert_ne!(running.value("one.pids").unwrap(), json!(first));
        running.stop();
    }

    #[test]
    fn a_service_that_cannot_be_executed_is_a_crash() {
        capture_log();
        let files = Files::new("noexec");
        files.package("noexec", MANIFEST, "#!/nonexistent/interpreter\n");
        let mut running = start(&files, options(3000, 2000), &["noexec"]);
        running.until("the crash", |r| r.state("noexec") == "crashed");
        assert_eq!(
            log("test/noexec")
                .iter()
                .filter(|l| l.contains("could not be started"))
                .count(),
            1
        );
        running.stop();
    }

    #[test]
    fn shutdown_gives_the_reason_and_answers_cleanup_calls() {
        capture_log();
        let files = Files::new("cleanup");
        let body = format!(
            r#"{READY}
read -r line
printf '%s' "$line" > stopped
say '{{"v":1,"type":"call","id":"1","key":"system.log.write","payload":{{"level":"info","msg":"cleaning up now"}}}}'
read -r line
printf '%s' "$line" > answered
"#
        );
        files.package("tidy", MANIFEST, &sh("tidy", &body));
        let mut running = start(&files, options(3000, 2000), &["tidy"]);
        running.until("running", |r| r.state("tidy") == "running");
        assert!(running.stop() < Duration::from_secs(2));
        let line = |name: &str| -> Value {
            serde_json::from_str(&files.read(format!("plugins/tidy/{name}")).unwrap()).unwrap()
        };
        assert_eq!(line("stopped")["payload"], json!({"reason": "shutdown"}));
        assert_eq!(line("answered")["type"], "result");
        assert_eq!(log("cleaning up now").len(), 1);
    }

    /// The daemon blocks TERM for its signalfd. A plugin that inherited that would need a KILL.
    #[test]
    fn term_reaches_a_service_although_the_daemon_blocks_it() {
        // SAFETY: plain calls on a local set. Only this test's thread and those it starts.
        unsafe {
            let mut set = std::mem::zeroed();
            libc::sigemptyset(&raw mut set);
            libc::sigaddset(&raw mut set, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &raw const set, std::ptr::null_mut());
        }
        let files = Files::new("term");
        // Ignores `stop`, and doesn't handle TERM. `exec` leaves one process.
        files.package(
            "deaf",
            MANIFEST,
            &sh("deaf", &format!("{READY}exec sleep 1000\n")),
        );
        let mut running = start(&files, options(100, 10_000), &["deaf"]);
        running.until("running", |r| r.state("deaf") == "running");
        let took = running.stop();
        assert!(took >= Duration::from_millis(100), "{took:?}");
        assert!(took < Duration::from_secs(5), "it took a KILL: {took:?}");
    }

    #[test]
    fn a_service_that_ignores_term_is_killed_with_its_group() {
        let files = Files::new("kill");
        let body = format!(
            r#"trap '' TERM
sleep 1000 &
put pids "\"$$ $!\""
{READY}
while :; do sleep 1000; done
"#
        );
        files.package("stubborn", MANIFEST, &sh("stubborn", &body));
        let mut running = start(&files, options(100, 300), &["stubborn"]);
        running.until("running", |r| r.state("stubborn") == "running");
        let pids = running.value("stubborn.pids").unwrap();
        let took = running.stop();
        assert!(took >= Duration::from_millis(400), "{took:?}");
        for pid in pids.as_str().unwrap().split(' ') {
            assert!(gone(pid), "{pid} survived");
        }
    }

    #[test]
    fn what_a_crashed_service_leaves_behind_goes_too() {
        let files = Files::new("leftover");
        // The helper keeps the pipes open, which must not look like a living service.
        let body = format!("sleep 1000 &\nprintf '%s' $! > helper\n{READY}exit 0\n");
        files.package("messy", MANIFEST, &sh("messy", &body));
        let mut running = start(&files, options(3000, 2000), &["messy"]);
        running.until("the crash", |r| r.state("messy") == "crashed");
        let helper = files.read("plugins/messy/helper").unwrap();
        assert!(gone(&helper));
        running.stop();
    }

    #[test]
    fn a_reload_replaces_and_removes_real_processes() {
        let files = Files::new("reload");
        for name in ["one", "two"] {
            files.package(name, MANIFEST, &echo(name));
        }
        let mut running = start(&files, options(3000, 2000), &["one", "two"]);
        running.until("both", |r| {
            r.state("one") == "running" && r.state("two") == "running"
        });
        let since = running.status("two")["since"].clone();

        files.package("one", &format!("version = \"2\"\n{MANIFEST}"), &echo("one"));
        running.load(&files);
        assert_eq!(running.state("one"), "stopping");
        running.until("the replacement", |r| r.state("one") == "running");
        round_trip(&mut running, "one");
        assert_eq!(running.status("two")["since"], since, "untouched");

        files.manifest(&table("two"));
        running.load(&files);
        running.until("the removal", |r| r.status("one") == Value::Null);
        round_trip(&mut running, "two");
        running.stop();
    }

    #[test]
    fn a_service_that_does_not_read_is_overloaded_and_harms_nobody() {
        let files = Files::new("stall");
        // Watches its own state and then only writes: 64 KiB per value, never read.
        let body = format!(
            r#"{READY}
say '{{"v":1,"type":"watch","key":"plugin.test/stall.value"}}'
big=$(head -c 65536 /dev/zero | tr '\0' x)
i=0
while :; do i=$((i+1)); put value "\"$i$big\""; done
"#
        );
        files.package("stall", MANIFEST, &sh("stall", &body));
        files.package("good", MANIFEST, &echo("good"));
        let limits = Limits {
            queue_bytes: 4 << 20,
            ..Limits::default()
        };
        let options = plugins::Options {
            limits,
            ..options(3000, 2000)
        };
        let mut running = start(&files, options, &["good", "stall"]);
        running.until("good", |r| r.state("good") == "running");
        let mut slowest = Duration::ZERO;
        running.until("the overload", |r| {
            slowest = slowest.max(round_trip(r, "good"));
            r.status("stall")["reason"] == "overloaded"
        });
        assert!(slowest < Duration::from_secs(2), "{slowest:?}");
        running.stop();
    }

    #[test]
    fn floods_on_stdout_and_stderr_hold_up_nobody() {
        capture_log();
        let files = Files::new("flood");
        files.package("good", MANIFEST, &echo("good"));
        // No newline at all, valid messages without a reply, and stderr.
        let endless = format!("{READY}exec cat /dev/zero\n");
        files.package("endless", MANIFEST, &sh("endless", &endless));
        let valid = r#"{"v":1,"type":"set","key":"plugin.test/valid.value","payload":1}"#;
        let body = format!("{READY}exec yes '{valid}'\n");
        files.package("valid", MANIFEST, &sh("valid", &body));
        let noisy = format!("{READY}exec yes 'flood on stderr' >&2\n");
        files.package("noisy", MANIFEST, &sh("noisy", &noisy));

        let mut running = start(
            &files,
            options(200, 200),
            &["good", "endless", "valid", "noisy"],
        );
        running.until("all", |r| {
            ["good", "endless", "valid", "noisy"]
                .iter()
                .all(|name| r.state(name) == "running")
        });
        let end = Instant::now() + Duration::from_secs(2);
        let mut slowest = Duration::ZERO;
        while Instant::now() < end {
            slowest = slowest.max(round_trip(&mut running, "good"));
        }
        assert!(slowest < Duration::from_secs(1), "{slowest:?}");
        assert!(
            running.longest_turn < Duration::from_millis(250),
            "{:?}",
            running.longest_turn
        );
        assert_eq!(running.state("valid"), "running");
        running.stop();
        let logged = log("flood on stderr").len();
        assert!((1..=1000).contains(&logged), "{logged} lines");
        assert!(
            log("test/noisy")
                .iter()
                .any(|l| l.contains("lines not logged"))
        );
    }

    #[test]
    fn diagnostics_name_the_plugin_and_never_keys_or_payloads() {
        capture_log();
        let marker = "s3cr3t-marker";
        let files = Files::new("marker");
        let body = format!(
            r#"put {marker} '"{marker}"'
say 'not json {marker}'
say '{{"v":1,"type":"{marker}"}}'
say '{{"v":9,"key":"{marker}"}}'
say '{{"v":1,"type":"call","id":"{marker}","key":"system.nothing.{marker}"}}'
printf 'spoken freely\n' >&2
printf 'last words' >&2
{READY}
put value '"{marker}"'
exit 3
"#
        );
        files.package("leaky", MANIFEST, &sh("leaky", &body));
        files.manifest(&format!(
            "{}settings = {{ secret = \"{marker}\" }}\n",
            table("leaky")
        ));
        let mut running = Running::new(options(3000, 2000));
        running.load(&files);
        running.until("the crash", |r| r.state("leaky") == "crashed");
        running.stop();
        assert_eq!(log(marker), Vec::<String>::new());
        let lines = log("test/leaky");
        for expected in [
            "line is not JSON",
            "unknown message type",
            "unsupported protocol version",
            "spoken freely",
            "last words",
            "exit status: 3",
        ] {
            assert!(
                lines.iter().any(|l| l.contains(expected)),
                "{expected}: {lines:#?}"
            );
        }
    }

    /// Not a test by itself: the daemon that `a_killed_daemon_takes_its_plugins_along` kills.
    #[test]
    #[ignore = "started by a_killed_daemon_takes_its_plugins_along"]
    fn daemon_to_kill() {
        let Ok(name) = std::env::var("SPLINTER_TEST_DAEMON") else {
            return;
        };
        let files = Files::new(&name);
        // Doesn't notice that its stdin closed.
        let body = format!("put pids \"\\\"$$\\\"\"\n{READY}exec sleep 1000\n");
        files.package("orphan", MANIFEST, &sh("orphan", &body));
        let mut running = start(&files, options(3000, 2000), &["orphan"]);
        running.until("running", |r| r.state("orphan") == "running");
        let pid = running.value("orphan.pids").unwrap();
        println!("\npid={}", pid.as_str().unwrap());
        loop {
            running.turn(Duration::from_secs(60));
        }
    }

    #[test]
    fn a_killed_daemon_takes_its_plugins_along() {
        use std::io::{BufRead, BufReader};
        let mut daemon = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--nocapture", "--exact"])
            .arg("running_plugins::daemon_to_kill")
            .env("SPLINTER_TEST_DAEMON", "daemon")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(daemon.stdout.take().unwrap());
        let pid = output
            .lines()
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("pid=").map(str::to_owned))
            .expect("the daemon started its plugin");
        assert!(alive(&pid));
        daemon.kill().unwrap();
        daemon.wait().unwrap();
        let died = gone(&pid);
        let root = std::env::temp_dir().join(format!("splinter-run-{}-daemon", daemon.id()));
        let _ = std::fs::remove_dir_all(root);
        assert!(died, "{pid} outlived the daemon");
    }

    #[test]
    fn an_idle_plugin_causes_no_wakeups() {
        let files = Files::new("idle");
        files.package("calm", MANIFEST, &echo("calm"));
        let mut running = start(&files, options(3000, 2000), &["calm"]);
        running.until("running", |r| r.state("calm") == "running");
        while running.turn(Duration::from_millis(300)) {}
        assert!(
            !running.turn(Duration::from_secs(2)),
            "something woke the loop"
        );
        running.stop();
    }
}
