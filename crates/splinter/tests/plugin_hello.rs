//! `examples/plugins/hello` through the real supervisor and broker, without a compositor.
//!
//! One test runs the phases in order. It has to: the kill phase finds its target among the
//! children of this process, which concurrent tests would share.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use splinter_ipc::broker::{Broker, ClientId, Outbound};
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

use support::{Files, Running};

fn package_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/hello")
}

/// Everything the broker queued, by client, in order.
#[derive(Default)]
struct Seen(Vec<Outbound>);

impl Seen {
    fn pump(&mut self, broker: &mut Broker) {
        while let Some(out) = broker.drain_one() {
            self.0.push(out);
        }
    }

    fn on(&self, client: ClientId, channel: &str) -> Vec<&Value> {
        self.0
            .iter()
            .filter(|o| o.client == client && o.envelope.channel.as_deref() == Some(channel))
            .map(|o| &o.envelope.payload)
            .collect()
    }

    fn reply(&self, client: ClientId, id: &str) -> Option<&Envelope> {
        let reply = |o: &&Outbound| {
            o.client == client
                && o.envelope.id.as_deref() == Some(id)
                && matches!(o.envelope.kind, MessageType::Reply | MessageType::Error)
        };
        self.0.iter().find(reply).map(|o| &o.envelope)
    }
}

/// Sends a command and waits for its reply.
fn ask(
    running: &mut Running,
    seen: &mut Seen,
    client: ClientId,
    channel: &str,
    payload: Value,
) -> Envelope {
    let id = format!("{channel}-{}", seen.0.len());
    let command = Envelope {
        v: 1,
        kind: MessageType::Command,
        id: Some(id.clone()),
        channel: Some(channel.into()),
        payload,
    };
    running.broker.handle(client, command).unwrap();
    running.plugins.sync(&mut running.broker);
    running.until(&format!("the reply to {channel}"), |r| {
        seen.pump(&mut r.broker);
        seen.reply(client, &id).is_some()
    });
    seen.reply(client, &id).unwrap().clone()
}

/// The one child of this process that runs the example, found without trusting a pid the
/// plugin reported.
fn hello_pid() -> i32 {
    let me = std::process::id().to_string();
    let found: Vec<i32> = std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|pid: &i32| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            // `pid (comm) state ppid ...`, and comm may hold spaces and parentheses.
            let parent = stat
                .rsplit_once(") ")
                .and_then(|(_, rest)| rest.split(' ').nth(1));
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            parent == Some(me.as_str()) && String::from_utf8_lossy(&cmdline).contains("hello.py")
        })
        .collect();
    assert_eq!(found.len(), 1, "expected one hello.py child, got {found:?}");
    found[0]
}

#[test]
fn the_hello_example_runs_through_the_supervisor_and_the_broker() {
    let python = Command::new("python3")
        .arg("--version")
        .stdout(Stdio::null())
        .status();
    assert!(
        python.is_ok_and(|status| status.success()),
        "python3 is required to run examples/plugins/hello and was not found on PATH"
    );

    let files = Files::new("hello");
    files.manifest(&format!(
        "[plugins.hello]\npackage = {:?}\nsettings = {{ greeting = \"ahoy\" }}\n",
        package_dir().canonicalize().unwrap()
    ));
    let mut running = Running::new(plugins::Options::default());
    running.load(&files);
    let mut seen = Seen::default();

    // Handshake and `ready`: the greeting comes from the setting the service read after
    // `welcome`, and the service is `running` only from `ready`.
    running.until("running", |r| r.state("hello") == "running");
    assert_eq!(running.value("hello.greeting"), Some(json!("ahoy")));

    // A watcher on the public state and the event, and a caller.
    let watcher = running.broker.connect();
    let caller = running.broker.connect();
    running.broker.subscribe(watcher, "ext.hello.*").unwrap();
    running
        .broker
        .subscribe(watcher, "ext-event.hello.greeted")
        .unwrap();
    seen.pump(&mut running.broker);
    assert_eq!(
        seen.on(watcher, "ext.hello.greeting"),
        [&json!({"present": true, "value": "ahoy"})],
        "state is replayed to a new watcher"
    );

    // A command round trip changes the state and emits one event.
    let reply = ask(
        &mut running,
        &mut seen,
        caller,
        "ext.hello.greet",
        json!({"name": "Ada"}),
    );
    assert_eq!(reply.kind, MessageType::Reply);
    assert_eq!(reply.payload, json!("hello, Ada!"));
    running.until("the event and the state", |r| {
        seen.pump(&mut r.broker);
        !seen.on(watcher, "ext-event.hello.greeted").is_empty()
            && r.value("hello.greeting") == Some(json!("hello, Ada!"))
    });
    assert_eq!(
        seen.on(watcher, "ext-event.hello.greeted"),
        [&json!({"name": "Ada"})]
    );
    let bad = ask(
        &mut running,
        &mut seen,
        caller,
        "ext.hello.greet",
        json!({}),
    );
    assert_eq!(bad.kind, MessageType::Error);

    // A transient event is not retained, so a late subscriber gets the state but not the event.
    let late = running.broker.connect();
    running
        .broker
        .subscribe(late, "ext.hello.greeting")
        .unwrap();
    running
        .broker
        .subscribe(late, "ext-event.hello.greeted")
        .unwrap();
    seen.pump(&mut running.broker);
    assert_eq!(
        seen.on(late, "ext.hello.greeting"),
        [&json!({"present": true, "value": "hello, Ada!"})]
    );
    assert_eq!(
        seen.on(late, "ext-event.hello.greeted"),
        Vec::<&Value>::new()
    );
    assert_eq!(running.broker.last_value("ext-event.hello.greeted"), None);

    // `visits` is private. Resolving it is denied, no channel exists for it, and the wildcard
    // never carried it. Public keys resolve.
    let resolve = |key: &str, kind: &str| json!({"plugin": "hello", "kind": kind, "key": key});
    let denied = ask(
        &mut running,
        &mut seen,
        late,
        "plugins.resolve",
        resolve("visits", "state"),
    );
    assert_eq!(denied.kind, MessageType::Error);
    assert!(denied.payload.to_string().contains("denied"), "{denied:?}");
    assert!(running.broker.subscribe(late, "ext.hello.visits").is_err());
    assert_eq!(running.broker.last_value("ext.hello.visits"), None);
    assert!(seen.0.iter().all(|o| {
        !format!("{:?}", o.envelope.channel).contains("visits")
            && !o.envelope.payload.to_string().contains("visits")
    }));
    let public = ask(
        &mut running,
        &mut seen,
        late,
        "plugins.resolve",
        resolve("greeted", "event"),
    );
    assert_eq!(
        public.payload,
        json!({"channel": "ext-event.hello.greeted"})
    );

    // Killing the process invalidates its state, and the restart brings it back. The first
    // backoff is a second.
    let pid = hello_pid();
    let target = rustix::process::Pid::from_raw(pid).unwrap();
    rustix::process::kill_process(target, rustix::process::Signal::KILL).unwrap();
    running.until("the crash", |r| r.state("hello") == "crashed");
    let crashed = Instant::now();
    assert_eq!(running.status("hello")["reason"], "exit");
    assert_eq!(running.value("hello.greeting"), None, "absent, not stale");
    seen.pump(&mut running.broker);
    assert_eq!(
        seen.on(watcher, "ext.hello.greeting").last(),
        Some(&&json!({"present": false}))
    );
    running.until("the restart", |r| r.state("hello") == "running");
    assert!(crashed.elapsed() >= Duration::from_millis(990));
    assert_eq!(running.value("hello.greeting"), Some(json!("ahoy")));
    let again = ask(
        &mut running,
        &mut seen,
        caller,
        "ext.hello.greet",
        json!({"name": "Bo"}),
    );
    assert_eq!(again.payload, json!("hello, Bo!"));

    // `stop` ends it cleanly and quickly, without waiting for TERM.
    let pid = hello_pid();
    assert!(running.stop() < Duration::from_secs(2));
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
}
