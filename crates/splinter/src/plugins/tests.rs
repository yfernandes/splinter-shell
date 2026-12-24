//! The supervisor's decisions against a fake services thread and fake time. Real processes are
//! in `tests/plugins.rs`.

use serde_json::json;
use splinter_ipc::plugin::codec::decode_line;

use super::*;
use crate::config::packages::fixture::Shell;

const PACKAGE: &str = r#"
id = "test/NAME"
spec = 1
optional = ["system.log@1", "system.exec@1"]

[service]
runtime = "exec"
entry = "hello.py"

[[provides]]
capability = "test.NAME@1"
visibility = "public"
state = ["value"]

[[setting]]
key = "greeting"
type = "string"
default = "hi"
"#;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The supervisor with the test in place of the services thread.
struct Fake {
    shell: Shell,
    plugins: Plugins,
    broker: Broker,
    requests: UnboundedReceiver<Request>,
    events: Events,
    now: Time,
    /// What the supervisor handed each instance so far.
    stdin: BTreeMap<InstanceToken, UnboundedReceiver<Vec<Message>>>,
    launches: Vec<(String, InstanceToken)>,
    ends: Vec<(InstanceToken, Duration)>,
}

impl Fake {
    /// `name` must be unique among the tests. Packages `a`, `b` and `c` exist.
    fn new(name: &str) -> Self {
        let shell = Shell::new(&format!("plugins-{name}"));
        for name in ["a", "b", "c"] {
            shell.package(name, &PACKAGE.replace("NAME", name));
        }
        let (mut plugins, _) = Plugins::new().unwrap();
        let (requests, events) = plugins.service.take().unwrap();
        let now = plugins.epoch;
        Self {
            shell,
            plugins,
            broker: Broker::new(),
            requests,
            events,
            now,
            stdin: BTreeMap::new(),
            launches: Vec::new(),
            ends: Vec::new(),
        }
    }

    fn config(&mut self, toml: &str) {
        self.shell.manifest(toml);
        let loaded = self.shell.load().unwrap();
        let configured = loaded.config.plugins.keys().cloned().collect();
        self.plugins
            .set_target(loaded.plugins, configured, self.now);
        self.turn();
    }

    fn turn(&mut self) {
        self.plugins.receive_at(self.now);
        self.plugins.sync_at(&mut self.broker, self.now);
        while let Ok(request) = self.requests.try_recv() {
            match request {
                Request::Launch(launch, batches) => {
                    self.stdin.insert(launch.token, batches);
                    self.launches.push((launch.id, launch.token));
                }
                Request::End { token, grace } => self.ends.push((token, grace)),
                Request::Alarm(_) => {}
            }
        }
    }

    fn event(&mut self, event: Event) {
        self.events.send(event);
        self.turn();
    }

    fn send(&mut self, token: InstanceToken, line: Value) {
        self.event(Event::Line {
            token,
            line: decode_line(line.to_string().as_bytes(), 1 << 20),
            permit: None,
        });
    }

    fn exit(&mut self, token: InstanceToken) {
        let how = "exit status: 0".to_owned();
        self.event(Event::Exited { token, how });
    }

    /// Messages written to stdin since the last call, and whether it is closed.
    fn read(&mut self, token: InstanceToken) -> (Vec<Message>, bool) {
        let mut all = Vec::new();
        loop {
            match self.stdin.get_mut(&token).unwrap().try_recv() {
                Ok(batch) => {
                    all.extend(batch);
                    self.event(Event::Idle(token));
                }
                Err(TryRecvError::Empty) => return (all, false),
                Err(TryRecvError::Disconnected) => return (all, true),
            }
        }
    }

    fn kinds(&mut self, token: InstanceToken) -> Vec<&'static str> {
        let (messages, _) = self.read(token);
        messages.iter().map(|m| m.kind.as_str()).collect()
    }

    fn hello(&mut self, token: InstanceToken, name: &str) {
        self.send(
            token,
            json!({"v": 1, "type": "hello", "payload": {
                "plugin": format!("test/{name}"),
                "spec": 1,
                "requires": [],
                "optional": ["system.log@1", "system.exec@1"],
            }}),
        );
    }

    fn ready(&mut self, token: InstanceToken, name: &str) {
        self.hello(token, name);
        self.send(token, json!({"v": 1, "type": "ready"}));
        assert_eq!(self.kinds(token), ["welcome"]);
    }

    /// Moves time to the alarm the supervisor asked for, and returns how far that was.
    fn until_alarm(&mut self) -> Duration {
        let at = self.plugins.alarm.expect("an alarm");
        let waited = at - self.now;
        self.now = at;
        self.event(Event::Alarm);
        waited
    }

    fn last(&self) -> InstanceToken {
        self.launches.last().unwrap().1
    }

    fn status(&self, alias: &str) -> Value {
        self.broker
            .last_value(&format!("bus.service.{alias}"))
            .map_or(Value::Null, |v| v["value"].clone())
    }
}

fn plugin(name: &str, extra: &str) -> String {
    format!("[plugins.{name}]\npackage = \"plugins/{name}\"\n{extra}\n")
}

#[test]
fn nothing_happens_without_plugins() {
    let mut fake = Fake::new("none");
    fake.config("");
    assert!(fake.launches.is_empty());
    assert_eq!(fake.plugins.alarm, None);
}

#[test]
fn welcome_grants_only_what_the_host_implements() {
    let mut fake = Fake::new("welcome");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.hello(token, "a");
    let (messages, _) = fake.read(token);
    let welcome = messages[0].payload.clone().unwrap();
    assert_eq!(welcome["caps"], json!({"system.log": 1}));
    assert_eq!(welcome["host"]["name"], "splinter");
    let dirs = &welcome["context"]["dirs"];
    let root = fake.shell.root.to_str().unwrap();
    assert_eq!(dirs["package"], format!("{root}/plugins/a"));
    assert_eq!(
        dirs["data"],
        format!("{root}/home/.local/share/test/plugins/test/a")
    );
    assert_eq!(
        dirs["cache"],
        format!("{root}/home/.cache/test/plugins/test/a")
    );
}

#[test]
fn restarts_back_off_from_1_to_30_seconds_with_fresh_tokens() {
    let mut fake = Fake::new("backoff");
    fake.config(&plugin("a", ""));
    let mut delays = Vec::new();
    for _ in 0..7 {
        let token = fake.last();
        fake.ready(token, "a");
        // Ready for a moment only, and exit code 0 is still a crash.
        fake.now += secs(29);
        fake.exit(token);
        assert_eq!(fake.status("a")["state"], "crashed");
        assert_eq!(fake.status("a")["reason"], "exit");
        let before = fake.launches.len();
        delays.push(fake.until_alarm().as_secs());
        assert_eq!(fake.launches.len(), before + 1);
    }
    assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
    let tokens: BTreeSet<_> = fake.launches.iter().map(|(_, token)| *token).collect();
    assert_eq!(tokens.len(), 8);

    // 30 s after `ready` it counts as healthy.
    let token = fake.last();
    fake.ready(token, "a");
    fake.now += HEALTHY;
    fake.exit(token);
    assert_eq!(fake.until_alarm(), secs(1));
}

#[test]
fn restart_on_exit_false_stays_down() {
    let mut fake = Fake::new("no-restart");
    fake.config(&plugin("a", "restart_on_exit = false"));
    let token = fake.last();
    fake.ready(token, "a");
    fake.exit(token);
    assert_eq!(fake.plugins.alarm, None);
    assert_eq!(fake.launches.len(), 1);
}

#[test]
fn a_rejected_handshake_is_told_why_and_not_retried() {
    let mut fake = Fake::new("rejected");
    fake.config(&(plugin("a", "") + &plugin("b", "")));
    let (a, b) = (fake.launches[0].1, fake.launches[1].1);
    fake.hello(a, "wrong");
    fake.send(b, json!({"v": 1, "type": "ready"}));
    for token in [a, b] {
        assert!(fake.ends.contains(&(token, secs(3))));
        let (messages, closed) = fake.read(token);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].kind.as_str(), "reject");
        assert!(closed, "stdin ends after the reject");
        fake.exit(token);
    }
    assert_eq!(fake.status("a")["state"], "stopped");
    assert_eq!(fake.plugins.alarm, None);
    assert_eq!(fake.launches.len(), 2);
}

#[test]
fn a_missed_start_deadline_is_a_crash_that_restarts() {
    let mut fake = Fake::new("start-timeout");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.hello(token, "a");
    assert_eq!(fake.until_alarm(), secs(30));
    assert_eq!(fake.status("a")["reason"], "start_timeout");
    assert_eq!(fake.ends, [(token, Duration::ZERO)]);
    // The restart counts from the exit, not from the timeout.
    assert_eq!(fake.plugins.alarm, None);
    fake.exit(token);
    assert_eq!(fake.until_alarm(), secs(1));
    assert_eq!(fake.launches.len(), 2);
}

#[test]
fn new_settings_reach_the_running_instance() {
    let mut fake = Fake::new("settings");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.ready(token, "a");
    let watch = json!({"v": 1, "type": "watch", "id": "1", "key": "plugin.test/a.config"});
    fake.send(token, watch);
    let (messages, _) = fake.read(token);
    assert_eq!(messages[0].payload, Some(json!({"greeting": "hi"})));

    fake.config(&plugin("a", "settings = { greeting = \"yo\" }"));
    let (messages, _) = fake.read(token);
    assert_eq!(messages[0].payload, Some(json!({"greeting": "yo"})));
    assert_eq!((fake.launches.len(), fake.ends.len()), (1, 0));
    // Private: the bus never sees it.
    assert_eq!(fake.broker.last_value("ext.a.config"), None);
}

#[test]
fn a_reload_stops_everything_that_goes_before_it_starts_anything() {
    let mut fake = Fake::new("reload");
    fake.config(&(plugin("a", "") + &plugin("b", "")));
    let (a, b) = (fake.launches[0].1, fake.launches[1].1);
    fake.ready(a, "a");
    fake.ready(b, "b");

    // The package of `a` moves to alias `x`, `b` is disabled and `c` is new.
    let moved = "[plugins.x]\npackage = \"plugins/a\"\n".to_owned();
    fake.config(&(moved.clone() + &plugin("b", "enabled = false") + &plugin("c", "")));
    let (messages, _) = fake.read(a);
    assert_eq!(messages[0].payload, Some(json!({"reason": "uninstall"})));
    let (messages, _) = fake.read(b);
    assert_eq!(messages[0].payload, Some(json!({"reason": "disable"})));
    fake.exit(a);
    assert_eq!(fake.launches.len(), 2, "b is still there");
    // Another reload in the meantime only changes the target.
    fake.config(&moved);
    assert_eq!(fake.ends.len(), 2);
    fake.exit(b);
    assert_eq!(fake.launches.len(), 3);
    assert_eq!(fake.launches[2].0, "test/a");
    assert_eq!(fake.status("a"), Value::Null);
    assert_eq!(fake.status("x")["state"], "starting");
}

#[test]
fn a_replaced_plugin_forgets_its_backoff_and_a_waiting_one_goes_at_once() {
    let mut fake = Fake::new("replace");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.exit(token);
    assert!(fake.plugins.alarm.is_some());
    // A different launch, so a replacement, although nothing runs right now.
    fake.config(&plugin("a", "restart_on_exit = false"));
    assert_eq!(fake.launches.len(), 2);
    assert!(fake.ends.is_empty());
}

#[test]
fn stopping_during_the_handshake_says_stop_after_welcome() {
    let mut fake = Fake::new("early-stop");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.config("");
    assert_eq!(fake.ends, [(token, secs(3))]);
    assert_eq!(fake.kinds(token), Vec::<&str>::new());
    fake.hello(token, "a");
    assert_eq!(fake.kinds(token), ["welcome", "stop"]);
    fake.exit(token);
    assert!(fake.plugins.slots.is_empty());
}

#[test]
fn a_stopping_service_can_still_call_the_host() {
    let mut fake = Fake::new("cleanup");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.ready(token, "a");
    fake.config("");
    let call = |id: &str, key: &str, payload: Value| json!({"v": 1, "type": "call", "id": id, "key": key, "payload": payload});
    let bye = json!({"level": "info", "msg": "bye"});
    fake.send(token, call("1", "system.log.write", bye));
    fake.send(
        token,
        call("2", "system.log.write", json!({"level": "info"})),
    );
    fake.send(token, call("3", "system.log.read", json!({})));
    assert_eq!(fake.kinds(token), ["stop", "result", "error", "error"]);
}

#[test]
fn sleep_becomes_suspend_and_resume() {
    let mut fake = Fake::new("sleep");
    fake.config(&plugin("a", ""));
    let token = fake.last();
    fake.ready(token, "a");
    for (sleeping, sleeps) in [(true, 1), (true, 1), (false, 1)] {
        let state = json!({"sleeping": sleeping, "sleeps": sleeps});
        fake.broker.publish("session.sleep", state).unwrap();
        fake.turn();
    }
    assert_eq!(fake.kinds(token), ["suspend", "resume"]);
}

#[test]
fn what_an_old_instance_still_sends_is_ignored() {
    let mut fake = Fake::new("late");
    fake.config(&plugin("a", ""));
    let old = fake.last();
    fake.ready(old, "a");
    fake.exit(old);
    fake.until_alarm();
    let new = fake.last();
    fake.ready(new, "a");
    let set = json!({"v": 1, "type": "set", "key": "plugin.test/a.value", "payload": 1});
    fake.send(old, set);
    fake.exit(old);
    assert_eq!(fake.status("a")["state"], "running");
    let value = fake.broker.last_value("ext.a.value").unwrap();
    assert_eq!(value["present"], false);
}

#[test]
fn a_lost_service_takes_every_plugin_down() {
    let mut fake = Fake::new("lost");
    fake.config(&plugin("a", ""));
    let (queue, _) = unbounded_channel();
    // Drops the only sender the supervisor listens to.
    fake.events.queue = queue;
    fake.turn();
    assert_eq!(fake.status("a")["state"], "crashed");
    assert_eq!(fake.plugins.alarm, None);
    let Fake {
        mut plugins,
        mut broker,
        ..
    } = fake;
    plugins.shutdown(&mut broker);
    assert!(plugins.slots.is_empty());
}

#[test]
fn locales_are_language_tags() {
    assert_eq!(locale("pt_BR.UTF-8").as_deref(), Some("pt-BR"));
    assert_eq!(locale("de").as_deref(), Some("de"));
    for none in ["", "C", "C.UTF-8", "POSIX"] {
        assert_eq!(locale(none), None, "{none}");
    }
}
