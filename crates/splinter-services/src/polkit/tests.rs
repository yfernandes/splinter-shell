//! The whole service against a private bus, a mock authority and a fake helper.
//!
//! No test can reach polkitd, its helper or an account: see "Testing without touching an account" in
//! [`super`]. The bus is a `dbus-daemon` of the test's own, without any service files. The
//! helper is a shell script that speaks the protocol and compares the answer with a fixed word. It
//! is started as a child process or, for the socket, by a thread here that does what systemd does.
//! The file `recorded` stands for `pam_faillock`: the script writes it for a wrong answer and at the end
//! of its input, as the usual PAM stack does.

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use calloop::EventLoop;
use calloop::channel::Event;
use serde_json::{Value, json};
use splinter_ipc::broker::{Broker, ClientId};
use splinter_ipc::{Envelope, MessageType};
use tokio::runtime::Handle;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, connection, interface};
use zbus_polkit::policykit1::agent::OBJECT_PATH;
use zbus_polkit::policykit1::{Error, Identity, Subject};

use super::helper::{Launcher, TestHelper};
use super::{Options, declare};
use crate::runtime::Services;
use crate::test_log::capture;

const RIGHT: &str = "correct-donkey-battery";
const WRONG: &str = "wrong-stapler-zebu";
const LIMIT: Duration = Duration::from_secs(20);
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const SESSION: &str = "test-7";

/// `$1` is the directory, `$2` the user or `--socket-activated`.
const PRELUDE: &str = r#"
dir=$1
user=$2
if [ "$user" = --socket-activated ]; then read -r user || exit 1; fi
read -r cookie || exit 1
echo "$user $cookie" >> "$dir/started"
fail() { echo x >> "$dir/recorded"; echo FAILURE; exit 2; }
ask() { echo "PAM_PROMPT_ECHO_OFF $1"; IFS= read -r answer || fail; }
"#;

/// Asks once.
const ASKING: &str = r#"
ask 'Password: '
[ "$answer" = correct-donkey-battery ] || fail
echo SUCCESS
"#;

/// Asks twice and looks at the answers only then, like `pam_systemd_home` before `pam_unix`.
const ASKING_TWICE: &str = r#"
ask 'First: '
one=$answer
ask 'Second: '
[ "$answer" = correct-donkey-battery ] || fail
echo SUCCESS
"#;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Child,
    Socket,
}

const BOTH: [Way; 2] = [Way::Child, Way::Socket];

/// A directory with a bus and a helper, gone at the end of the test.
struct Place {
    dir: PathBuf,
    daemon: Child,
}

impl Place {
    fn new(script: &str, way: Way) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "splinter-polkit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("helper"), format!("{PRELUDE}{script}")).unwrap();
        if way == Way::Socket {
            activate(&dir);
        }
        let config = format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\
             <busconfig><type>session</type><listen>unix:path={}/bus</listen>\
             <auth>EXTERNAL</auth><policy context=\"default\">\
             <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
             <allow own=\"*\"/></policy></busconfig>",
            dir.display()
        );
        fs::write(dir.join("bus.conf"), config).unwrap();
        let daemon = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--nopidfile")
            .arg(format!("--config-file={}/bus.conf", dir.display()))
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is installed");
        wait_for("the bus", || dir.join("bus").exists());
        Self { dir, daemon }
    }

    fn address(&self) -> String {
        format!("unix:path={}/bus", self.dir.display())
    }

    fn options(&self) -> Options {
        Options {
            launcher: Launcher {
                test: Some(TestHelper {
                    socket: self.dir.join("socket"),
                    program: vec![
                        "/bin/sh".into(),
                        self.dir.join("helper").into(),
                        self.dir.clone().into(),
                    ],
                }),
            },
            bus: Some(self.address()),
            ..Options::default()
        }
    }

    fn recorded(&self) -> bool {
        self.records() > 0
    }

    /// How many attempts were recorded.
    fn records(&self) -> usize {
        let text = fs::read_to_string(self.dir.join("recorded")).unwrap_or_default();
        text.lines().count()
    }

    /// What the helpers were told: a user and a cookie each.
    fn started(&self) -> Vec<String> {
        let text = fs::read_to_string(self.dir.join("started")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Starts the script for every connection to `socket`, like `polkit-agent-helper.socket`.
fn activate(dir: &Path) {
    let dir = dir.to_owned();
    let listener = UnixListener::bind(dir.join("socket")).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let input = OwnedFd::from(stream.try_clone().unwrap());
            let child = Command::new("/bin/sh")
                .args([&dir.join("helper"), &dir])
                .arg("--socket-activated")
                .stdin(Stdio::from(input))
                .stdout(Stdio::from(OwnedFd::from(stream)))
                .stderr(Stdio::null())
                .spawn();
            // Fails once the test has removed its directory.
            if let Ok(mut child) = child {
                thread::spawn(move || child.wait());
            }
        }
    });
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Runs the mock's side of the bus on a thread of its own.
fn runtime() -> Handle {
    let (send, handle) = mpsc::channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        send.send(runtime.handle().clone()).unwrap();
        // Until the test binary ends.
        runtime.block_on(std::future::pending::<()>());
    });
    handle.recv().unwrap()
}

#[derive(Default)]
struct Registered {
    /// The agent: its unique name and its path.
    agent: Option<(String, String)>,
    /// Another agent holds the session.
    taken: bool,
    registrations: u32,
    refusals: u32,
    unregistrations: u32,
    session: String,
    locale: String,
}

#[derive(Clone, Default)]
struct MockAuthority(Arc<Mutex<Registered>>);

fn session_of(subject: &Subject<'_>) -> String {
    subject.session_id().unwrap_or_default().to_owned()
}

#[interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl MockAuthority {
    async fn register_authentication_agent(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        subject: Subject<'_>,
        locale: String,
        object_path: String,
    ) -> Result<(), Error> {
        {
            let mut state = self.0.lock().unwrap();
            if state.taken || state.agent.is_some() {
                state.refusals += 1;
                return Err(Error::Failed(
                    "An authentication agent already exists for the given subject".into(),
                ));
            }
            state.registrations += 1;
            state.agent = Some((header.sender().unwrap().to_string(), object_path));
            state.session = session_of(&subject);
            state.locale = locale;
        }
        let _ = Self::changed(&emitter, 1).await;
        Ok(())
    }

    fn unregister_authentication_agent(
        &self,
        subject: Subject<'_>,
        object_path: String,
    ) -> Result<(), Error> {
        let mut state = self.0.lock().unwrap();
        assert_eq!(session_of(&subject), state.session);
        assert_eq!(state.agent.take().unwrap().1, object_path);
        state.unregistrations += 1;
        Ok(())
    }

    /// polkit 128 sends a number that the interface description doesn't mention.
    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>, mask: u16) -> zbus::Result<()>;
}

struct MockSession;

#[interface(name = "org.freedesktop.login1.Session")]
impl MockSession {
    #[zbus(property)]
    fn id(&self) -> String {
        SESSION.to_owned()
    }
}

/// polkitd and logind.
struct Mock {
    handle: Handle,
    state: MockAuthority,
    conn: Connection,
}

/// The end of a `BeginAuthentication`: nothing, or the error's name.
type Ended = mpsc::Receiver<Result<(), String>>;

impl Mock {
    fn new(handle: &Handle, address: &str) -> Self {
        let state = MockAuthority::default();
        let served = state.clone();
        let address = address.to_owned();
        let conn = wait(handle, async move {
            connection::Builder::address(address.as_str())
                .serve_at(AUTHORITY_PATH, served)
                .serve_at("/org/freedesktop/login1/session/auto", MockSession)
                .name("org.freedesktop.PolicyKit1")
                .name("org.freedesktop.login1")
                .build()
                .await
                .unwrap()
        });
        Self {
            handle: handle.clone(),
            state,
            conn,
        }
    }

    fn state<T>(&self, look: impl FnOnce(&mut Registered) -> T) -> T {
        look(&mut self.state.0.lock().unwrap())
    }

    /// Sends the signal polkitd sends when an agent comes or goes.
    fn changed(&self) {
        let conn = self.conn.clone();
        wait(&self.handle, async move {
            let emitter = SignalEmitter::new(&conn, AUTHORITY_PATH).unwrap();
            MockAuthority::changed(&emitter, 1).await.unwrap();
        });
    }

    fn begin(&self, cookie: &str) -> Ended {
        let me = unsafe { libc::getuid() };
        let identities = vec![
            Identity::new_for_unix_user(0),
            Identity::new_for_unix_user(me),
        ];
        self.begin_with(&self.conn, cookie, identities)
    }

    fn begin_with(
        &self,
        conn: &Connection,
        cookie: &str,
        identities: Vec<Identity<'static>>,
    ) -> Ended {
        let (send, ended) = mpsc::channel();
        let (name, path) = self.state(|state| state.agent.clone()).unwrap();
        let (conn, cookie) = (conn.clone(), cookie.to_owned());
        self.handle.spawn(async move {
            let details = HashMap::from([("polkit.caller-pid", "42")]);
            let body = (
                "org.example.do",
                "Authentication is needed",
                "",
                details,
                cookie,
                identities,
            );
            let interface = Some("org.freedesktop.PolicyKit1.AuthenticationAgent");
            let called = conn.call_method(
                Some(name.as_str()),
                path.as_str(),
                interface,
                "BeginAuthentication",
                &body,
            );
            let _ = send.send(named(called.await));
        });
        ended
    }

    fn cancel(&self, conn: &Connection, cookie: &str) -> Result<(), String> {
        let (name, path) = self.state(|state| state.agent.clone()).unwrap();
        let (conn, cookie) = (conn.clone(), cookie.to_owned());
        wait(&self.handle, async move {
            let interface = Some("org.freedesktop.PolicyKit1.AuthenticationAgent");
            let body = (cookie,);
            let called = conn.call_method(
                Some(name.as_str()),
                path.as_str(),
                interface,
                "CancelAuthentication",
                &body,
            );
            named(called.await)
        })
    }

    /// Leaves the bus, as a polkitd that stops.
    fn stop(self) {
        wait(&self.handle, async move {
            self.conn.close().await.unwrap();
        });
    }
}

fn named(called: zbus::Result<zbus::Message>) -> Result<(), String> {
    match called {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(name, ..)) => {
            let name = name.to_string();
            Err(name.rsplit('.').next().unwrap().to_owned())
        }
        Err(err) => Err(err.to_string()),
    }
}

/// Runs `future` on the mock's thread and waits for it.
fn wait<T: Send + 'static>(handle: &Handle, future: impl Future<Output = T> + Send + 'static) -> T {
    let (send, done) = mpsc::channel();
    handle.spawn(async move { send.send(future.await) });
    done.recv_timeout(LIMIT).expect("the mock's side finishes")
}

/// A broker with the service, and a page.
struct Bus {
    event_loop: EventLoop<'static, Main>,
    main: Main,
    ids: u32,
}

struct Main {
    broker: Broker,
    services: Option<Services>,
    client: ClientId,
    received: Vec<Envelope>,
}

impl Bus {
    fn new(options: Options) -> Self {
        let event_loop: EventLoop<'static, Main> = EventLoop::try_new().unwrap();
        let (services, messages) = Services::spawn().unwrap();
        event_loop
            .handle()
            .insert_source(messages, |event, _, main: &mut Main| {
                if let (Event::Msg(message), Some(services)) = (event, &mut main.services) {
                    services.apply(&mut main.broker, message);
                }
            })
            .unwrap();
        let mut broker = Broker::new();
        let client = broker.connect();
        let mut main = Main {
            broker,
            services: Some(services),
            client,
            received: Vec::new(),
        };
        let services = main.services.as_mut().unwrap();
        services
            .register(&mut main.broker, declare(options))
            .unwrap();
        Self {
            event_loop,
            main,
            ids: 0,
        }
    }

    fn forward(&mut self) {
        while let Some(transition) = self.main.broker.drain_transition() {
            if let Some(services) = &mut self.main.services {
                services.forward(&transition);
            }
        }
    }

    fn subscribe(&mut self) {
        self.subscribe_to("polkit.*");
    }

    fn subscribe_to(&mut self, pattern: &str) {
        let client = self.main.client;
        self.main.broker.subscribe(client, pattern).unwrap();
        self.forward();
    }

    /// Begins three requests and waits until the first asks and the others are queued.
    fn three(&mut self, mock: &Mock) -> [Ended; 3] {
        ["c-1", "c-2", "c-3"].map(|id| {
            let ended = mock.begin(id);
            self.until("the request", |main| {
                main.events("polkit.request", id).first().cloned()
            });
            if id == "c-1" {
                self.asked(id, 0);
            }
            ended
        })
    }

    /// The page goes away.
    fn leave(&mut self) {
        self.main.broker.disconnect(self.main.client);
        self.forward();
        self.main.client = self.main.broker.connect();
        self.main.received.clear();
    }

    fn turn(&mut self) {
        self.event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut self.main)
            .unwrap();
        while let Some(out) = self.main.broker.drain_one() {
            self.main.received.push(out.envelope);
        }
    }

    fn until<T>(&mut self, what: &str, mut done: impl FnMut(&Main) -> Option<T>) -> T {
        let deadline = Instant::now() + LIMIT;
        loop {
            self.turn();
            if let Some(found) = done(&self.main) {
                return found;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
        }
    }

    /// Lets things happen for a while, for what must not.
    fn idle(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.turn();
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
            Some(reply.payload.clone())
        })
    }

    fn respond(&mut self, id: &str, prompt_id: u64, response: &str) -> Value {
        self.call(
            "polkit.respond",
            json!({ "request_id": id, "prompt_id": prompt_id, "response": response }),
        )
    }

    fn cancel(&mut self, id: &str) -> bool {
        self.call("polkit.cancel", json!({ "request_id": id }))["ok"] == true
    }

    /// Waits for the `n`th question of `id` and returns its number.
    fn asked(&mut self, id: &str, n: usize) -> u64 {
        self.until("a question", |main| {
            main.events("polkit.prompt", id).get(n)?["prompt_id"].as_u64()
        })
    }

    fn completed(&mut self, id: &str) -> bool {
        self.until("the end", |main| {
            let ends = main.events("polkit.completed", id);
            ends.first().map(|end| end["ok"] == true)
        })
    }

    fn ended(&mut self, ended: &Ended) -> Result<(), String> {
        self.until("polkitd's call to return", |_| ended.try_recv().ok())
    }

    /// Waits until the agent is registered.
    fn registered(&mut self, mock: &Mock) {
        self.until("the registration", |_| {
            mock.state(|state| state.agent.is_some()).then_some(())
        });
    }
}

impl Main {
    fn events(&self, channel: &str, id: &str) -> Vec<Value> {
        self.received
            .iter()
            .filter(|e| e.kind == MessageType::Event && e.channel.as_deref() == Some(channel))
            .filter(|e| e.payload["request_id"] == id)
            .map(|e| e.payload.clone())
            .collect()
    }
}

/// Everything, with the agent registered.
fn all(script: &str, way: Way) -> (Bus, Mock, Place) {
    all_with(script, way, |_| {})
}

fn all_with(script: &str, way: Way, change: impl FnOnce(&mut Options)) -> (Bus, Mock, Place) {
    let place = Place::new(script, way);
    let mock = Mock::new(&runtime(), &place.address());
    let mut options = place.options();
    change(&mut options);
    let mut bus = Bus::new(options);
    bus.subscribe();
    bus.registered(&mock);
    (bus, mock, place)
}

fn cancelled() -> Result<(), String> {
    Err("Cancelled".to_owned())
}

fn failed() -> Result<(), String> {
    Err("Failed".to_owned())
}

fn me() -> String {
    let name = crate::auth::child::user_name(unsafe { libc::getuid() });
    name.unwrap().into_string().unwrap()
}

#[test]
fn the_right_answer_ends_in_one_success() {
    for way in BOTH {
        let (mut bus, mock, place) = all(ASKING, way);
        let ended = mock.begin("c-1");
        let prompt = bus.asked("c-1", 0);
        let request = bus.main.events("polkit.request", "c-1")[0].clone();
        assert_eq!(request["action_id"], "org.example.do");
        assert_eq!(request["message"], "Authentication is needed");
        assert_eq!(request["icon_name"], Value::Null);
        assert_eq!(request["details"]["polkit.caller-pid"], "42");
        // The one who is asked comes first, though polkit named root first.
        let asked = format!("unix-user:{}", me());
        assert_eq!(request["identities"], json!([asked, "unix-user:root"]));
        let question = &bus.main.events("polkit.prompt", "c-1")[0];
        assert_eq!(question["message"], "Password: ");
        assert_eq!(question["echo"], false);
        assert!(ended.try_recv().is_err(), "the call returned too early");
        assert_eq!(bus.respond("c-1", prompt, RIGHT)["ok"], true);
        assert!(bus.completed("c-1"), "{way:?}");
        assert_eq!(bus.ended(&ended), Ok(()));
        bus.idle(Duration::from_millis(200));
        assert_eq!(bus.main.events("polkit.completed", "c-1").len(), 1);
        assert_eq!(place.started(), [format!("{} c-1", me())]);
        assert!(!place.recorded());
    }
}

#[test]
fn a_wrong_answer_ends_in_one_failure() {
    for way in BOTH {
        let (mut bus, mock, place) = all(ASKING, way);
        let ended = mock.begin("c-1");
        let prompt = bus.asked("c-1", 0);
        bus.respond("c-1", prompt, WRONG);
        assert!(!bus.completed("c-1"));
        assert_eq!(bus.ended(&ended), failed());
        assert!(place.recorded());
        // The service is ready for the next.
        let ended = mock.begin("c-2");
        let prompt = bus.asked("c-2", 0);
        bus.respond("c-2", prompt, RIGHT);
        assert_eq!(bus.ended(&ended), Ok(()));
    }
}

#[test]
fn the_page_cancels() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let ended = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    assert!(bus.cancel("c-1"));
    assert!(!bus.completed("c-1"));
    assert_eq!(bus.ended(&ended), cancelled());
    assert!(!bus.cancel("c-1"));
    assert_eq!(bus.respond("c-1", prompt, RIGHT)["ok"], false);
    // It was killed, not left to fail.
    bus.idle(Duration::from_millis(300));
    assert!(!place.recorded());
}

/// Pins down what the module docs warn about: there is nothing to kill behind the socket.
#[test]
fn cancelling_with_the_socket_lets_the_helper_run_into_the_end_of_its_input() {
    let (mut bus, mock, place) = all(ASKING, Way::Socket);
    let ended = mock.begin("c-1");
    bus.asked("c-1", 0);
    assert!(bus.cancel("c-1"));
    assert_eq!(bus.ended(&ended), cancelled());
    wait_for("the helper to give up", || place.recorded());
}

#[test]
fn polkit_cancels() {
    for way in BOTH {
        let (mut bus, mock, _place) = all(ASKING, way);
        let ended = mock.begin("c-1");
        bus.asked("c-1", 0);
        assert_eq!(mock.cancel(&mock.conn, "c-1"), Ok(()));
        assert!(!bus.completed("c-1"));
        assert_eq!(bus.ended(&ended), cancelled());
    }
}

#[test]
fn an_answer_counts_even_if_the_request_is_cancelled_right_after() {
    for way in BOTH {
        // Slow, like PAM after a wrong password.
        let slow = ASKING.replace("[ \"$answer\"", "/bin/sleep 0.5; [ \"$answer\"");
        let (mut bus, mock, place) = all(&slow, way);
        let ended = mock.begin("c-1");
        let prompt = bus.asked("c-1", 0);
        bus.respond("c-1", prompt, WRONG);
        assert!(bus.cancel("c-1"));
        assert_eq!(bus.ended(&ended), cancelled());
        assert!(!place.recorded());
        wait_for("the attempt to be recorded", || place.recorded());
    }
}

#[test]
fn cancelling_at_the_second_question_records_the_first_answer() {
    for way in BOTH {
        let (mut bus, mock, place) = all(ASKING_TWICE, way);
        let _ended = mock.begin("c-1");
        let first = bus.asked("c-1", 0);
        bus.respond("c-1", first, WRONG);
        let second = bus.asked("c-1", 1);
        assert_ne!(first, second);
        assert!(!place.recorded());
        assert!(bus.cancel("c-1"));
        wait_for("the attempt to be recorded", || place.recorded());
    }
}

#[test]
fn stopping_records_an_answer_and_gives_the_registration_back() {
    let (mut bus, mock, place) = all(ASKING_TWICE, Way::Child);
    let ended = mock.begin("c-1");
    let first = bus.asked("c-1", 0);
    bus.respond("c-1", first, WRONG);
    bus.asked("c-1", 1);
    let services = bus.main.services.take().unwrap();
    services.shutdown(&mut bus.main.broker, Duration::from_secs(1));
    assert!(place.recorded());
    assert_eq!(ended.recv_timeout(LIMIT).unwrap(), cancelled());
    assert_eq!(mock.state(|state| state.unregistrations), 1);
}

#[test]
fn an_answer_is_taken_only_for_the_open_prompt() {
    let (mut bus, mock, _place) = all(ASKING, Way::Child);
    let ended = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    assert_eq!(bus.respond("c-0", prompt, RIGHT)["ok"], false);
    assert_eq!(bus.respond("c-1", prompt + 1, RIGHT)["ok"], false);
    for bad in ["", "a\0b", "a\nb", &"x".repeat(511)] {
        let reply = bus.respond("c-1", prompt, bad);
        assert_eq!(reply["ok"], false, "{reply}");
        assert!(reply["error"].is_string());
    }
    let without = json!({ "request_id": "c-1", "prompt_id": prompt });
    assert_eq!(bus.call("polkit.respond", without)["ok"], false);
    // None of that used the prompt up.
    assert_eq!(bus.respond("c-1", prompt, RIGHT)["ok"], true);
    assert_eq!(bus.ended(&ended), Ok(()));
}

#[test]
fn a_visible_prompt_takes_an_empty_answer_and_messages_are_shown() {
    let script = r#"
echo 'PAM_TEXT_INFO Touch the \"key\"'
echo 'PAM_ERROR_MSG Contrase\303\261a'
echo 'PAM_PROMPT_ECHO_ON Go on? '
IFS= read -r answer || fail
[ -z "$answer" ] && echo SUCCESS
"#;
    let (mut bus, mock, _place) = all(script, Way::Child);
    let ended = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    assert_eq!(bus.main.events("polkit.prompt", "c-1")[0]["echo"], true);
    let info = &bus.main.events("polkit.info", "c-1")[0];
    assert_eq!(info["message"], "Touch the \"key\"");
    let error = &bus.main.events("polkit.error", "c-1")[0];
    assert_eq!(error["message"], "Contraseña");
    assert_eq!(bus.respond("c-1", prompt, "")["ok"], true);
    assert_eq!(bus.ended(&ended), Ok(()));
}

#[test]
fn only_the_success_line_is_a_success() {
    for script in [
        "exit 0",
        "echo FAILURE; exit 0",
        "echo SUCCESSFUL",
        "printf SUCCESS",
        "echo 'PAM_TEXT_INFO x\\nSUCCESS'",
        "echo garbage; echo SUCCESS",
        "/usr/bin/head -c 20000 /dev/zero; echo; echo SUCCESS",
        "kill -9 $$",
    ] {
        for way in BOTH {
            let (mut bus, mock, _place) = all(script, way);
            let ended = mock.begin("c-1");
            assert!(!bus.completed("c-1"), "{script}");
            assert_eq!(bus.ended(&ended), failed(), "{script}");
        }
    }
}

#[test]
fn a_helper_that_can_not_start_is_a_failure() {
    let (mut bus, mock, _place) = all_with(ASKING, Way::Child, |options| {
        let helper = options.launcher.test.as_mut().unwrap();
        helper.program = vec!["/nonexistent/helper".into()];
    });
    let ended = mock.begin("c-1");
    assert!(!bus.completed("c-1"));
    assert_eq!(bus.ended(&ended), failed());
}

#[test]
fn a_socket_nobody_listens_on_falls_back_to_the_program() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    drop(UnixListener::bind(place.dir.join("socket")).unwrap());
    let ended = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    bus.respond("c-1", prompt, RIGHT);
    assert_eq!(bus.ended(&ended), Ok(()));
}

#[test]
fn two_requests_run_one_after_the_other() {
    for way in BOTH {
        let (mut bus, mock, place) = all(ASKING, way);
        let first = mock.begin("c-1");
        let prompt = bus.asked("c-1", 0);
        let second = mock.begin("c-2");
        bus.until("the second request", |main| {
            main.events("polkit.request", "c-2").first().cloned()
        });
        bus.idle(Duration::from_millis(200));
        assert!(bus.main.events("polkit.prompt", "c-2").is_empty());
        assert_eq!(place.started().len(), 1);
        bus.respond("c-1", prompt, RIGHT);
        assert_eq!(bus.ended(&first), Ok(()));
        let prompt = bus.asked("c-2", 0);
        assert!(second.try_recv().is_err());
        bus.respond("c-2", prompt, RIGHT);
        assert_eq!(bus.ended(&second), Ok(()));
    }
}

#[test]
fn a_request_cancelled_in_the_queue_never_starts_a_helper() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let first = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    let second = mock.begin("c-2");
    bus.until("the second request", |main| {
        main.events("polkit.request", "c-2").first().cloned()
    });
    assert!(bus.cancel("c-2"));
    assert_eq!(bus.ended(&second), cancelled());
    bus.respond("c-1", prompt, RIGHT);
    assert_eq!(bus.ended(&first), Ok(()));
    bus.idle(Duration::from_millis(200));
    assert_eq!(place.started().len(), 1);
}

#[test]
fn duplicates_and_floods_are_refused() {
    let (mut bus, mock, _place) = all(ASKING, Way::Child);
    let mut open = Vec::new();
    for n in 0..8 {
        let id = format!("c-{n}");
        open.push(mock.begin(&id));
        bus.until("the request", |main| {
            main.events("polkit.request", &id).first().cloned()
        });
    }
    let twice = mock.begin("c-3");
    assert_eq!(bus.ended(&twice), failed());
    let ninth = mock.begin("c-9");
    assert_eq!(bus.ended(&ninth), failed());
    assert!(open.iter().all(|ended| ended.try_recv().is_err()));
    assert!(bus.main.events("polkit.request", "c-9").is_empty());
}

#[test]
fn a_late_verdict_does_not_reach_a_new_request_with_the_same_cookie() {
    for way in BOTH {
        // The first helper succeeds late. The second one waits for an answer.
        let script = r#"
if [ -e "$dir/first" ]; then ask 'Again: '; echo FAILURE; exit 1; fi
: > "$dir/first"
ask 'Password: '
/bin/sleep 0.5
echo SUCCESS
: > "$dir/late"
"#;
        let (mut bus, mock, place) = all(script, way);
        let first = mock.begin("c-1");
        let prompt = bus.asked("c-1", 0);
        bus.respond("c-1", prompt, RIGHT);
        assert!(bus.cancel("c-1"));
        assert_eq!(bus.ended(&first), cancelled());
        let second = mock.begin("c-1");
        let again = bus.asked("c-1", 1);
        assert_ne!(prompt, again);
        wait_for("the first helper", || place.dir.join("late").exists());
        bus.idle(Duration::from_millis(300));
        assert!(second.try_recv().is_err());
        assert_eq!(bus.main.events("polkit.completed", "c-1").len(), 1);
        // An answer to the old question isn't one to the new.
        assert_eq!(bus.respond("c-1", prompt, RIGHT)["ok"], false);
        bus.respond("c-1", again, WRONG);
        assert_eq!(bus.ended(&second), failed());
    }
}

#[test]
fn malformed_requests_are_refused_unseen() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let me = unsafe { libc::getuid() };
    let users = vec![Identity::new_for_unix_user(me)];
    for cookie in ["", "a b", "a\nb", &"x".repeat(513)] {
        let ended = mock.begin_with(&mock.conn, cookie, users.clone());
        assert_eq!(bus.ended(&ended), failed(), "{cookie:?}");
    }
    let groups = vec![Identity::new_for_unix_group(10)];
    let ended = mock.begin_with(&mock.conn, "c-1", groups);
    assert_eq!(bus.ended(&ended), failed());
    assert!(bus.main.received.is_empty());
    assert!(place.started().is_empty());
}

#[test]
fn a_stranger_is_refused() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let address = place.address();
    let stranger = wait(&mock.handle, async move {
        let builder = connection::Builder::address(address.as_str());
        builder.build().await.unwrap()
    });
    let me = unsafe { libc::getuid() };
    let users = vec![Identity::new_for_unix_user(me)];
    let refused = Err("NotAuthorized".to_owned());
    let ended = mock.begin_with(&stranger, "c-1", users);
    assert_eq!(bus.ended(&ended), refused);
    // Nor may they end a real request.
    let ended = mock.begin("c-2");
    let prompt = bus.asked("c-2", 0);
    assert_eq!(mock.cancel(&stranger, "c-2"), refused);
    assert!(bus.main.events("polkit.request", "c-1").is_empty());
    bus.respond("c-2", prompt, RIGHT);
    assert_eq!(bus.ended(&ended), Ok(()));
}

#[test]
fn registers_only_while_somebody_watches() {
    let place = Place::new(ASKING, Way::Child);
    let mock = Mock::new(&runtime(), &place.address());
    let mut bus = Bus::new(place.options());
    bus.idle(Duration::from_millis(300));
    // No dialog can do with only a part.
    for part in ["polkit.completed", "polkit.request"] {
        bus.subscribe_to(part);
        bus.idle(Duration::from_millis(200));
        assert_eq!(mock.state(|state| state.registrations), 0);
    }
    bus.subscribe_to("polkit.prompt");
    bus.registered(&mock);
    mock.state(|state| {
        assert_eq!(state.session, SESSION);
        assert!(!state.locale.is_empty());
        assert_eq!(state.agent.as_ref().unwrap().1, OBJECT_PATH);
    });
    bus.leave();
    bus.until("the agent to leave", |_| {
        mock.state(|state| state.agent.is_none()).then_some(())
    });
    bus.subscribe();
    bus.registered(&mock);
}

#[test]
fn a_reloaded_page_gets_the_open_requests_again() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let first = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    let second = mock.begin("c-2");
    bus.until("the second request", |main| {
        main.events("polkit.request", "c-2").first().cloned()
    });
    // Back at once, so that the service may never see the moment without a page.
    bus.leave();
    bus.subscribe();
    assert_eq!(bus.asked("c-1", 0), prompt);
    let ids: Vec<_> = bus
        .main
        .received
        .iter()
        .filter(|e| e.channel.as_deref() == Some("polkit.request"))
        .map(|e| e.payload["request_id"].clone())
        .collect();
    assert_eq!(ids, ["c-1", "c-2"]);
    // And after a while.
    bus.leave();
    bus.idle(Duration::from_millis(300));
    bus.subscribe();
    assert_eq!(bus.asked("c-1", 0), prompt);
    assert_eq!(mock.state(|state| state.unregistrations), 0);
    bus.respond("c-1", prompt, RIGHT);
    assert_eq!(bus.ended(&first), Ok(()));
    let prompt = bus.asked("c-2", 0);
    bus.respond("c-2", prompt, RIGHT);
    assert_eq!(bus.ended(&second), Ok(()));
    assert_eq!(place.started().len(), 2);
}

#[test]
fn a_page_that_does_not_come_back_costs_one_attempt_at_most() {
    for way in BOTH {
        let (mut bus, mock, place) = all_with(ASKING, way, |options| {
            options.reload = Duration::from_millis(300);
        });
        let all = bus.three(&mock);
        bus.leave();
        for ended in &all {
            assert_eq!(bus.ended(ended), cancelled());
        }
        bus.until("the agent to leave", |_| {
            mock.state(|state| state.agent.is_none()).then_some(())
        });
        assert_one_attempt(&place, way);
    }
}

#[test]
fn stopping_costs_one_attempt_at_most() {
    for way in BOTH {
        let (mut bus, mock, place) = all(ASKING, way);
        let all = bus.three(&mock);
        let services = bus.main.services.take().unwrap();
        services.shutdown(&mut bus.main.broker, Duration::from_secs(1));
        for ended in all {
            assert_eq!(ended.recv_timeout(LIMIT).unwrap(), cancelled());
        }
        assert_one_attempt(&place, way);
    }
}

/// Only one helper was started, and only the socket's could record its end.
fn assert_one_attempt(place: &Place, way: Way) {
    let expected = usize::from(way == Way::Socket);
    wait_for("the record", || place.records() >= expected);
    // Longer than the next helper would wait.
    thread::sleep(super::SETTLE + Duration::from_millis(200));
    assert_eq!(place.started().len(), 1, "{way:?}");
    assert_eq!(place.records(), expected, "{way:?}");
}

#[test]
fn no_helper_starts_while_nobody_watches() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let [first, second, _third] = bus.three(&mock);
    bus.leave();
    assert_eq!(mock.cancel(&mock.conn, "c-1"), Ok(()));
    assert_eq!(bus.ended(&first), cancelled());
    bus.idle(super::SETTLE + Duration::from_millis(300));
    assert_eq!(place.started().len(), 1);
    bus.subscribe();
    let prompt = bus.asked("c-2", 0);
    bus.respond("c-2", prompt, RIGHT);
    assert_eq!(bus.ended(&second), Ok(()));
}

#[test]
fn another_agent_is_waited_for() {
    let place = Place::new(ASKING, Way::Child);
    let mock = Mock::new(&runtime(), &place.address());
    mock.state(|state| state.taken = true);
    let mut bus = Bus::new(place.options());
    bus.subscribe();
    bus.until("the refusal", |_| {
        (mock.state(|state| state.refusals) == 1).then_some(())
    });
    // Refused once, and not asked again without a reason.
    bus.idle(Duration::from_millis(500));
    assert_eq!(mock.state(|state| state.refusals), 1);
    // The service is alive.
    assert!(!bus.cancel("c-1"));
    mock.state(|state| state.taken = false);
    mock.changed();
    bus.registered(&mock);
    let ended = mock.begin("c-1");
    let prompt = bus.asked("c-1", 0);
    bus.respond("c-1", prompt, RIGHT);
    assert_eq!(bus.ended(&ended), Ok(()));
}

#[test]
fn a_restarted_polkitd_gets_the_agent_back() {
    let (mut bus, mock, place) = all(ASKING, Way::Child);
    let _ended = mock.begin("c-1");
    bus.asked("c-1", 0);
    let handle = mock.handle.clone();
    mock.stop();
    assert!(!bus.completed("c-1"));
    assert!(!place.recorded());
    let mock = Mock::new(&handle, &place.address());
    bus.registered(&mock);
    let ended = mock.begin("c-2");
    let prompt = bus.asked("c-2", 0);
    bus.respond("c-2", prompt, RIGHT);
    assert_eq!(bus.ended(&ended), Ok(()));
}

#[test]
fn polkitd_may_come_late() {
    let place = Place::new(ASKING, Way::Child);
    let mut bus = Bus::new(place.options());
    bus.subscribe();
    bus.idle(Duration::from_millis(300));
    let mock = Mock::new(&runtime(), &place.address());
    bus.registered(&mock);
}

#[test]
fn the_helper_gets_a_clean_start() {
    let script = r#"
/usr/bin/env > "$dir/env"
/usr/bin/readlink /proc/$$/fd/* > "$dir/fds"
/usr/bin/grep -E '^(Sig(Blk|Ign)|NoNewPrivs)' /proc/self/status > "$dir/status"
echo SUCCESS
"#;
    let (mut bus, mock, place) = all(script, Way::Child);
    // One without close-on-exec, as a C library might open it.
    let leaked = place.dir.join("leaked");
    fs::write(&leaked, "").unwrap();
    fs::set_permissions(&leaked, fs::Permissions::from_mode(0o600)).unwrap();
    let path = std::ffi::CString::new(leaked.to_str().unwrap()).unwrap();
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY) };
    assert!(fd >= 0);
    let ended = mock.begin("c-1");
    assert_eq!(bus.ended(&ended), Ok(()));
    unsafe { libc::close(fd) };

    let read = |name: &str| fs::read_to_string(place.dir.join(name)).unwrap();
    // The shell adds the last three itself.
    let known = [
        "LANG",
        "LANGUAGE",
        "LC_MESSAGES",
        "PWD",
        "SHLVL",
        "_",
        "OLDPWD",
    ];
    for line in read("env").lines() {
        let name = line.split('=').next().unwrap();
        assert!(known.contains(&name), "{line}");
    }
    let fds = read("fds");
    assert!(!fds.contains("leaked"), "{fds}");
    assert_eq!(fds.matches("socket:").count(), 2, "{fds}");
    let status = read("status");
    for line in [
        "SigBlk:\t0000000000000000",
        "SigIgn:\t0000000000000000",
        "NoNewPrivs:\t0",
    ] {
        assert!(status.contains(line), "{status}");
    }
}

#[test]
fn neither_answer_nor_cookie_is_logged_and_no_answer_published() {
    let log = capture();
    for way in BOTH {
        let (mut bus, mock, _place) = all(ASKING, way);
        for (cookie, answer) in [("cookie-zq81", WRONG), ("cookie-zq82", RIGHT)] {
            let ended = mock.begin(cookie);
            let prompt = bus.asked(cookie, 0);
            assert_eq!(bus.respond("c-0", prompt, answer)["ok"], false);
            assert_eq!(bus.respond(cookie, prompt, answer)["ok"], true);
            bus.ended(&ended).ok();
            assert_eq!(bus.respond(cookie, prompt, answer)["ok"], false);
            assert!(!bus.cancel(cookie));
        }
        let twice = mock.begin("cookie-zq83");
        bus.asked("cookie-zq83", 0);
        let again = mock.begin("cookie-zq83");
        assert_eq!(bus.ended(&again), failed());
        assert_eq!(mock.cancel(&mock.conn, "cookie-zq83"), Ok(()));
        assert_eq!(bus.ended(&twice), cancelled());
        // The client subscribed to `polkit.*`, as `ctl sub` would.
        let seen = serde_json::to_string(&bus.main.received).unwrap();
        for secret in [RIGHT, WRONG] {
            assert!(!seen.contains(secret));
        }
    }
    let logged = log.text();
    assert!(logged.contains("polkit request for"), "the log is captured");
    for secret in [RIGHT, WRONG, "cookie-zq8"] {
        assert!(!logged.contains(secret), "{secret}");
    }
}

#[test]
fn without_a_bus_of_its_own_a_test_connects_to_nothing() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert!(runtime.block_on(Options::default().connect()).is_err());
}

/// Without a bus, under tokio's paused clock: hours pass in no time.
mod paused {
    use std::cell::RefCell;
    use std::future::pending;
    use std::rc::Rc;

    use calloop::channel::{Channel, channel};
    use splinter_ipc::schema::polkit::{PolkitRequest, PolkitRespondArgs};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixListener;
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
    use tokio::sync::{oneshot, watch};
    use tokio::task::{JoinSet, LocalSet};
    use tokio::time::sleep;
    use zbus::names::OwnedUniqueName;
    use zbus_polkit::policykit1::Error;

    use super::super::agent::{Authority, Call, Incoming};
    use super::super::{SETTLE, State, serve};
    use super::*;
    use crate::ctx::{Commands, Origin, ServiceCtx, ServiceMessage};

    const HOUR: Duration = Duration::from_secs(60 * 60);
    const MINUTE: Duration = Duration::from_secs(60);

    type Result = std::result::Result<(), Error>;

    /// What the helpers behind the socket do after the greeting.
    #[derive(Clone, Copy, PartialEq)]
    enum Does {
        Nothing,
        /// Asks once and never says anything to the answer.
        Ask,
    }

    struct Rig {
        state: Rc<State>,
        calls: UnboundedSender<Call>,
        /// The cookies that helpers were started for.
        started: Rc<RefCell<Vec<String>>>,
        /// Helpers whose input ended at the open prompt, which PAM records.
        records: Rc<RefCell<u32>>,
        dir: PathBuf,
        _watched: watch::Sender<bool>,
        _messages: Channel<ServiceMessage>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn name(text: &str) -> OwnedUniqueName {
        text.try_into().unwrap()
    }

    fn incoming(cookie: &str, sender: &str) -> (Incoming, oneshot::Receiver<Result>) {
        let (answer, ended) = oneshot::channel();
        let payload = PolkitRequest {
            request_id: cookie.to_owned(),
            action_id: "org.example.do".to_owned(),
            message: String::new(),
            icon_name: None,
            identities: vec!["unix-user:nobody".to_owned()],
            details: Default::default(),
        };
        let incoming = Incoming {
            payload,
            user: "nobody".to_owned(),
            answer,
            sender: name(sender),
        };
        (incoming, ended)
    }

    impl Rig {
        /// Runs the service's loop and a helper socket on the current `LocalSet`.
        fn new(does: Does) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name_of = format!("splinter-polkit-p{}-{number}", std::process::id());
            let dir = std::env::temp_dir().join(name_of);
            fs::create_dir(&dir).unwrap();
            let listener = UnixListener::bind(dir.join("socket")).unwrap();
            let started = Rc::new(RefCell::new(Vec::new()));
            let records = Rc::new(RefCell::new(0));
            let (starts_seen, recorded) = (Rc::clone(&started), Rc::clone(&records));
            tokio::task::spawn_local(async move {
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    let (starts_seen, recorded) = (Rc::clone(&starts_seen), Rc::clone(&recorded));
                    tokio::task::spawn_local(async move {
                        let (input, mut output) = stream.into_split();
                        let mut input = BufReader::new(input).lines();
                        let _user = input.next_line().await.unwrap();
                        let cookie = input.next_line().await.unwrap().unwrap();
                        starts_seen.borrow_mut().push(cookie);
                        if does == Does::Ask {
                            let question = b"PAM_PROMPT_ECHO_OFF Password: \n";
                            output.write_all(question).await.unwrap();
                        }
                        let answer = input.next_line().await.unwrap();
                        if answer.is_none() && does == Does::Ask {
                            *recorded.borrow_mut() += 1;
                        }
                        // Silent until the connection closes.
                        let _ = input.next_line().await;
                    });
                }
            });

            let options = Options {
                launcher: Launcher {
                    test: Some(TestHelper {
                        socket: dir.join("socket"),
                        program: vec!["/nonexistent/helper".into()],
                    }),
                },
                ..Options::default()
            };
            let (out, messages) = channel();
            let (watched_in, watched) = watch::channel(true);
            let ctx = ServiceCtx::new(Origin::new(0, 1, out), watched.clone());
            let authority = Authority::default();
            authority.set(Some(name(":1.1")));
            let (calls, mut calls_out) = unbounded_channel();
            let (to_starts, mut starts) = unbounded_channel();
            let state = Rc::new(State::new(ctx, options, authority, to_starts));
            let served = Rc::clone(&state);
            tokio::task::spawn_local(async move {
                let (_commands_in, queue) = unbounded_channel();
                let mut commands = Commands::new(queue, watched);
                let mut helpers = JoinSet::new();
                serve(
                    &served,
                    &mut commands,
                    &mut calls_out,
                    &mut starts,
                    &mut helpers,
                    pending(),
                )
                .await
            });
            Self {
                state,
                calls,
                started,
                records,
                dir,
                _watched: watched_in,
                _messages: messages,
            }
        }

        fn begin(&self, cookie: &str) -> oneshot::Receiver<Result> {
            let (incoming, ended) = incoming(cookie, ":1.1");
            assert!(self.calls.send(Call::Begin(incoming)).is_ok());
            ended
        }

        fn cancel(&self, cookie: &str, sender: &str) {
            let call = Call::Cancel {
                cookie: cookie.to_owned(),
                sender: name(sender),
            };
            assert!(self.calls.send(call).is_ok());
        }

        fn started(&self) -> Vec<String> {
            self.started.borrow().clone()
        }

        fn records(&self) -> u32 {
            *self.records.borrow()
        }
    }

    fn run(test: impl AsyncFnOnce()) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        LocalSet::new().block_on(&runtime, test());
    }

    #[test]
    fn unanswered_requests_wait_for_hours_and_cost_nothing() {
        run(async || {
            let rig = Rig::new(Does::Ask);
            let mut all = ["c-1", "c-2", "c-3"].map(|id| rig.begin(id));
            sleep(12 * HOUR).await;
            assert!(all.iter_mut().all(|ended| ended.try_recv().is_err()));
            assert_eq!(rig.started(), ["c-1"]);
            assert_eq!(rig.records(), 0);
        });
    }

    #[test]
    fn a_program_that_goes_away_with_several_requests_costs_one_attempt() {
        run(async || {
            let rig = Rig::new(Does::Ask);
            let _all = ["c-1", "c-2", "c-3"].map(|id| rig.begin(id));
            sleep(MINUTE).await;
            for id in ["c-1", "c-2", "c-3"] {
                rig.cancel(id, ":1.1");
                sleep(SETTLE / 2).await;
            }
            sleep(MINUTE).await;
            assert_eq!(rig.started(), ["c-1"]);
            assert_eq!(rig.records(), 1);
            // The next request isn't held up.
            let _next = rig.begin("c-4");
            sleep(SETTLE).await;
            assert_eq!(rig.started(), ["c-1", "c-4"]);
        });
    }

    #[test]
    fn a_helper_that_never_asks_ends_everything_after_a_while() {
        run(async || {
            let rig = Rig::new(Does::Nothing);
            let mut all = ["c-1", "c-2", "c-3"].map(|id| rig.begin(id));
            sleep(4 * MINUTE).await;
            assert!(all.iter_mut().all(|ended| ended.try_recv().is_err()));
            sleep(2 * MINUTE).await;
            for ended in &mut all {
                assert!(matches!(ended.try_recv(), Ok(Err(Error::Cancelled(_)))));
            }
            assert_eq!(rig.started(), ["c-1"]);
        });
    }

    #[test]
    fn a_helper_that_ignores_the_answer_ends_everything_after_a_while() {
        run(async || {
            let rig = Rig::new(Does::Ask);
            let mut all = ["c-1", "c-2"].map(|id| rig.begin(id));
            sleep(HOUR).await;
            let args = json!({ "request_id": "c-1", "prompt_id": 0, "response": WRONG });
            let args: PolkitRespondArgs = serde_json::from_value(args).unwrap();
            assert_eq!(rig.state.respond(args), Ok(()));
            sleep(4 * MINUTE).await;
            assert!(all.iter_mut().all(|ended| ended.try_recv().is_err()));
            sleep(2 * MINUTE).await;
            for ended in &mut all {
                assert!(matches!(ended.try_recv(), Ok(Err(Error::Cancelled(_)))));
            }
            assert_eq!(rig.started(), ["c-1"]);
        });
    }

    #[test]
    fn calls_from_before_a_restart_of_polkitd_do_nothing() {
        run(async || {
            let rig = Rig::new(Does::Ask);
            // Sent by the old one, and looked at after the new one accepted the agent.
            let (late, mut ended) = incoming("c-1", ":1.1");
            rig.state.authority.set(Some(name(":1.2")));
            assert!(rig.calls.send(Call::Begin(late)).is_ok());
            sleep(MINUTE).await;
            assert!(matches!(ended.try_recv(), Ok(Err(Error::Cancelled(_)))));
            assert!(rig.started().is_empty());

            let (new, mut ended) = incoming("c-1", ":1.2");
            assert!(rig.calls.send(Call::Begin(new)).is_ok());
            rig.cancel("c-1", ":1.1");
            sleep(MINUTE).await;
            assert!(ended.try_recv().is_err());
            assert_eq!(rig.started(), ["c-1"]);
        });
    }
}
