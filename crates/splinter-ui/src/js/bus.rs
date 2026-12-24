//! The bus transport between a page's JS and the broker: `__busSend` out, `busReceive` in.
//!
//! JS and the broker never run inside each other. `__busSend` only parses the envelope and puts it
//! on the [`Bus`] queue, which all pages share. [`Bus::pump`] runs with no JS on the stack: it
//! hands the queue to the broker, then delivers what the broker has for the pages, one envelope at
//! a time. What JS sends while it handles one is queued again and reaches the broker before the
//! next delivery. So a command handler never runs inside the context that called it, whatever it
//! publishes arrives after JS returned, and everything keeps its order.
//!
//! A page becomes a bus client when its first envelope is applied. Dropping it queues its
//! disconnect behind whatever it sent before, so a command sent right before `__close()` still
//! runs.
//!
//! The contract with the broker's owner is on [`App::pump_bus`](crate::App::pump_bus).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use splinter_ipc::Envelope;
use splinter_ipc::broker::{Broker, ClientId, Outbound};
use splinter_ipc::envelope::describe_json_error;

/// Most envelopes one [`Bus::pump`] delivers. A shell that answers every event with a command that
/// causes another would otherwise keep the loop from drawing and reading input.
const MAX_DELIVERIES: usize = 256;

/// What the pages want from the broker, in the order they asked for it.
#[derive(Default)]
pub struct Bus {
    queue: RefCell<VecDeque<(Rc<Peer>, Request)>>,
}

enum Request {
    Send(Envelope),
    Disconnect,
}

/// One page, as the broker knows it.
struct Peer {
    /// For the logs.
    surface: String,
    /// Set from its first envelope until it disconnects.
    client: Cell<Option<ClientId>>,
}

impl Bus {
    /// Whether something waits for the next [`pump`](Self::pump).
    pub fn has_requests(&self) -> bool {
        !self.queue.borrow().is_empty()
    }

    /// Apply what the pages asked for and pass on what the broker has to deliver, until both are
    /// done. Returns `true` if it stopped early and has to be called again soon.
    ///
    /// `settle` runs first and after each request, with the broker free to use. `deliver` may
    /// run JS.
    pub fn pump(
        &self,
        broker: &mut Broker,
        mut settle: impl FnMut(&mut Broker),
        mut deliver: impl FnMut(Outbound),
    ) -> bool {
        settle(broker);
        let mut left = MAX_DELIVERIES;
        loop {
            while let Some((peer, request)) = self.next() {
                peer.apply(broker, request);
                settle(broker);
            }
            if left == 0 {
                return true;
            }
            let Some(outbound) = broker.drain_one() else {
                return false;
            };
            deliver(outbound);
            left -= 1;
        }
    }

    /// A function of its own, so that the queue isn't borrowed while the request is applied.
    fn next(&self) -> Option<(Rc<Peer>, Request)> {
        self.queue.borrow_mut().pop_front()
    }
}

impl Peer {
    fn apply(&self, broker: &mut Broker, request: Request) {
        match request {
            Request::Send(envelope) => {
                let client = self.client.get().unwrap_or_else(|| broker.connect());
                self.client.set(Some(client));
                // Errors that JS can match to a command go back to it instead.
                if let Err(err) = broker.handle(client, envelope) {
                    tracing::warn!(surface = %self.surface, "bus request refused: {}", err.message);
                }
            }
            Request::Disconnect => {
                if let Some(client) = self.client.take() {
                    broker.disconnect(client);
                }
            }
        }
    }
}

/// A page's end of the [`Bus`].
pub(super) struct BusPort {
    bus: Rc<Bus>,
    peer: Rc<Peer>,
}

impl BusPort {
    pub fn new(bus: &Rc<Bus>, surface: &str) -> Self {
        let peer = Peer {
            surface: surface.to_owned(),
            client: Cell::new(None),
        };
        Self {
            bus: bus.clone(),
            peer: Rc::new(peer),
        }
    }

    /// `__busSend`: queue an envelope for the broker, which checks everything but its shape.
    pub fn send(&self, json: &str) {
        match serde_json::from_str(json) {
            Ok(envelope) => self.push(Request::Send(envelope)),
            Err(err) => tracing::warn!(
                surface = %self.peer.surface,
                "__busSend got something that is not an envelope: {}",
                describe_json_error(&err)
            ),
        }
    }

    pub fn disconnect(&self) {
        self.push(Request::Disconnect);
    }

    pub fn client(&self) -> Option<ClientId> {
        self.peer.client.get()
    }

    fn push(&self, request: Request) {
        let entry = (self.peer.clone(), request);
        self.bus.queue.borrow_mut().push_back(entry);
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::{Value, json};
    use splinter_ipc::interest::{Edge, Transition};
    use splinter_ipc::ui_state::UiState;

    use super::*;
    use crate::input::Clock;
    use crate::js::{Bundle, JsPage, new_document};

    /// A bundle that logs what it receives. Tests add `onStart` and `onMessage`.
    const SHELL: &str = r#"
        globalThis.log = [];
        globalThis.send = (type, channel, rest) =>
            __busSend(JSON.stringify({ v: 1, type, channel, ...rest }));
        globalThis.subscribe = (channel) => send("subscribe", channel);
        globalThis.set = (id, key, value) =>
            send("command", "ui.set", { id, payload: { key, value } });
        export function start({ surface }) { globalThis.onStart?.(surface); }
        export function dispatch() { return 0; }
        export function runTimers() {}
        export function runFrame() {}
        export function busReceive(json) {
            const m = JSON.parse(json);
            const name = m.type === "event" ? m.channel : `${m.type} ${m.id}`;
            log.push(`${name} ${JSON.stringify(m.payload)}`);
            globalThis.onMessage?.(m);
        }
    "#;

    /// The broker's owner: `ui.set` comes from the real `UiState`, which publishes back.
    struct Shell {
        bus: Rc<Bus>,
        broker: Broker,
        ui: UiState,
        pages: Vec<JsPage>,
        transitions: Vec<Transition>,
        others: Vec<Outbound>,
        /// Whether any page needed a frame since the last look.
        dirty: bool,
    }

    impl Shell {
        fn new() -> Self {
            let mut broker = Broker::new();
            let ui = UiState::register(&mut broker).unwrap();
            Self {
                bus: Rc::default(),
                broker,
                ui,
                pages: Vec::new(),
                transitions: Vec::new(),
                others: Vec::new(),
                dirty: false,
            }
        }

        fn try_add(&mut self, surface: &str, js: &str) -> Result<(), String> {
            let bundle = Bundle {
                js: js.into(),
                css: String::new(),
            };
            let doc = new_document(100, 100, 1.0, None, None);
            let clock = Rc::new(Clock::Manual(Cell::new(Duration::ZERO)));
            let page = JsPage::on_bus(
                &self.bus,
                doc,
                &bundle,
                surface,
                None,
                clock,
                Default::default(),
            )?;
            self.pages.push(page);
            Ok(())
        }

        fn add(&mut self, surface: &str, js: &str) {
            self.try_add(surface, &format!("{js}\n{SHELL}")).unwrap();
        }

        /// What `App::pump_bus` does, without the Wayland surfaces.
        fn pump(&mut self) -> bool {
            self.bus.pump(
                &mut self.broker,
                |broker| {
                    self.ui.run(broker);
                    self.transitions
                        .extend(std::iter::from_fn(|| broker.drain_transition()));
                },
                |out| {
                    let client = Some(out.client);
                    match self.pages.iter_mut().find(|p| p.bus_client() == client) {
                        Some(page) => self.dirty |= page.receive(&out.envelope),
                        None => self.others.push(out),
                    }
                },
            )
        }

        fn eval(&self, page: usize, code: &str) {
            let code = format!("{code}; undefined");
            self.pages[page].host.eval::<()>(&code).unwrap();
        }

        fn log(&self, page: usize) -> Vec<String> {
            self.pages[page].host.eval("log").unwrap()
        }

        fn publish_cpu(&mut self, percent: f64) {
            let payload = json!({ "percent": percent });
            self.broker.publish("system.cpu", payload).unwrap();
        }
    }

    /// Run `f` and return what it logged.
    fn logged(f: impl FnOnce()) -> String {
        #[derive(Clone, Default)]
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl io::Write for Buffer {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn a_page_subscribes_gets_the_cached_value_and_a_reply() {
        let mut shell = Shell::new();
        shell.publish_cpu(12.5);
        shell.add(
            "bar",
            r#"globalThis.onStart = () => { subscribe("system.cpu"); set("cmd-1", "drawer", 1); };"#,
        );
        assert!(shell.log(0).is_empty(), "nothing arrives during `start`");
        assert!(!shell.pump());
        assert_eq!(
            shell.log(0),
            [
                r#"system.cpu {"percent":12.5}"#,
                r#"reply cmd-1 {"ok":true}"#
            ]
        );
        shell.publish_cpu(20.0);
        shell.pump();
        assert_eq!(shell.log(0)[2], r#"system.cpu {"percent":20}"#);
    }

    #[test]
    fn every_page_is_a_client_of_its_own() {
        let mut shell = Shell::new();
        let other = shell.broker.connect();
        shell.broker.subscribe(other, "system.cpu").unwrap();
        shell.add("bar", "");
        shell.add("osd", "");
        shell.add("idle", "");
        // The same correlation id in two pages, as every SDK counts from 1.
        shell.eval(0, r#"set("cmd-1", "drawer", true)"#);
        shell.eval(1, r#"subscribe("system.cpu"); set("cmd-1", "Bad Key", 1)"#);
        shell.publish_cpu(1.0);
        shell.pump();
        assert_eq!(shell.log(0), [r#"reply cmd-1 {"ok":true}"#]);
        let osd = shell.log(1);
        assert_eq!(osd.len(), 2, "{osd:?}");
        assert!(osd[1].starts_with(r#"error cmd-1 {"code":"invalid_payload""#));
        assert_eq!(shell.others.len(), 1);
        assert_eq!(shell.others[0].client, other);
        assert_ne!(shell.pages[0].bus_client(), shell.pages[1].bus_client());
        assert_eq!(shell.pages[2].bus_client(), None, "it never used the bus");
    }

    #[test]
    fn what_a_command_publishes_back_waits_until_js_returns() {
        let mut shell = Shell::new();
        shell.add(
            "bar",
            r#"let depth = 0;
               globalThis.onMessage = (m) => {
                   if (++depth > 1) log.push("RE-ENTERED");
                   if (m.channel === "ui.a" && m.type === "event") {
                       log.push("in");
                       set("cmd-2", "b", 1);
                       set("cmd-3", "c", 1);
                       Promise.resolve().then(() => log.push("microtask"));
                       log.push("out");
                   }
                   depth--;
               };"#,
        );
        shell.eval(
            0,
            r#"subscribe("ui.*"); set("cmd-1", "a", 1); log.push("sent")"#,
        );
        shell.pump();
        assert_eq!(
            shell.log(0),
            [
                "sent",
                "ui.a 1",
                "in",
                "out",
                "microtask",
                r#"reply cmd-1 {"ok":true}"#,
                "ui.b 1",
                r#"reply cmd-2 {"ok":true}"#,
                "ui.c 1",
                r#"reply cmd-3 {"ok":true}"#,
            ]
        );
    }

    #[test]
    fn requests_from_all_pages_keep_their_order() {
        let mut shell = Shell::new();
        shell.add("bar", "");
        shell.add("osd", "");
        shell.eval(0, r#"subscribe("ui.x")"#);
        for value in 0..4 {
            shell.eval(value % 2, &format!(r#"set("cmd-{value}", "x", {value})"#));
        }
        shell.pump();
        let mut events = shell.log(0);
        events.retain(|line| line.starts_with("ui.x"));
        assert_eq!(events, ["ui.x 0", "ui.x 1", "ui.x 2", "ui.x 3"]);
    }

    #[test]
    fn dropping_a_page_removes_its_subscriptions() {
        let mut shell = Shell::new();
        shell.add("bar", "");
        shell.eval(0, r#"subscribe("system.cpu")"#);
        shell.pump();
        assert_eq!(shell.broker.watchers("system.cpu"), 1);

        // What it sent last still counts, like a launcher that starts an app and closes.
        shell.eval(0, r#"set("cmd-1", "last", 1)"#);
        // An event already under way to it goes nowhere.
        shell.publish_cpu(1.0);
        shell.pages.clear();
        shell.pump();
        assert_eq!(shell.broker.watchers("system.cpu"), 0);
        assert_eq!(shell.broker.last_value("ui.last"), Some(&json!(1)));
        assert!(shell.others.is_empty());
        let edges: Vec<_> = shell.transitions.iter().map(|t| t.edge).collect();
        assert_eq!(edges, [Edge::First, Edge::Last]);
    }

    #[test]
    fn a_dropped_page_takes_its_plugin_subscriptions_along() {
        let mut shell = Shell::new();
        let channels = [
            ("ext.hello.greeting", false),
            ("ext-event.hello.done", true),
            ("ext-key.hello.state.x41", false),
        ];
        for (channel, transient) in channels {
            shell.broker.declare_channel(channel, transient).unwrap();
            shell.broker.publish(channel, json!("old")).unwrap();
        }
        shell.add("bar", "");
        shell.add("osd", "");
        for page in 0..2 {
            for (channel, _) in channels {
                shell.eval(page, &format!("subscribe({channel:?})"));
            }
        }
        shell.pump();
        assert_eq!(
            shell.log(0),
            [
                r#"ext.hello.greeting "old""#,
                r#"ext-key.hello.state.x41 "old""#
            ],
            "state is replayed, the event is not"
        );
        for (channel, _) in channels {
            assert_eq!(shell.broker.watchers(channel), 2);
        }
        shell.pages.remove(0);
        shell.pump();
        for (channel, _) in channels {
            assert_eq!(shell.broker.watchers(channel), 1);
        }
        shell.transitions.clear();
        shell.pages.clear();
        shell.pump();
        let last: Vec<_> = shell.transitions.iter().map(|t| t.edge).collect();
        assert_eq!(last, [Edge::Last; 3]);
    }

    #[test]
    fn refused_plugin_requests_are_logged_without_keys_or_payloads() {
        let marker = "synthetic-marker-7f3a";
        let mut shell = Shell::new();
        shell.add("bar", "");
        let log = logged(|| {
            shell.eval(0, &format!(r#"subscribe("ext.vault.{marker}")"#));
            shell.eval(
                0,
                &format!(r#"send("command", "ext.vault.{marker}", {{ payload: "{marker}" }})"#),
            );
            shell.eval(0, &format!(r#"send("{marker}", "ext.vault.a")"#));
            shell.eval(0, &format!(r#"__busSend("{{{marker}")"#));
            shell.pump();
        });
        assert_eq!(log.matches("WARN").count(), 4, "{log}");
        assert!(!log.contains(marker), "{log}");
    }

    #[test]
    fn a_page_that_fails_to_start_leaves_no_subscriptions() {
        let mut shell = Shell::new();
        let js =
            r#"globalThis.onStart = () => { subscribe("system.cpu"); throw new Error("no"); };"#;
        let err = shell.try_add("bar", &format!("{js}\n{SHELL}")).unwrap_err();
        assert!(err.contains("no"));
        shell.pump();
        assert_eq!(shell.broker.watchers("system.cpu"), 0);
    }

    #[test]
    fn invalid_json_is_logged_with_the_surface_name() {
        let mut shell = Shell::new();
        shell.add("sidebar", "");
        for bad in ["{nope", "", "null", "[1]", r#"{"type":"shout"}"#] {
            let code = format!("__busSend({})", Value::from(bad));
            let log = logged(|| shell.eval(0, &code));
            assert!(
                log.contains("WARN") && log.contains("surface=sidebar"),
                "{bad}: {log}"
            );
        }
        // An envelope the broker can't answer, for lack of an id.
        shell.eval(0, r#"subscribe("no.such_channel")"#);
        let log = logged(|| {
            shell.pump();
        });
        assert!(
            log.contains("surface=sidebar") && log.contains("no.such_channel"),
            "{log}"
        );
        // The page still works.
        shell.eval(0, r#"set("cmd-1", "a", 1)"#);
        shell.pump();
        assert_eq!(shell.log(0), [r#"reply cmd-1 {"ok":true}"#]);
    }

    #[test]
    fn only_an_event_that_changes_the_page_needs_a_frame() {
        let mut shell = Shell::new();
        shell.add(
            "bar",
            "globalThis.onMessage = (m) => { if (m.payload.percent > 50) __flush(); };",
        );
        shell.eval(0, r#"subscribe("system.cpu")"#);
        shell.publish_cpu(10.0);
        shell.pump();
        assert_eq!(shell.log(0).len(), 1);
        assert!(!shell.dirty && !shell.pages[0].wants_frame());
        shell.publish_cpu(90.0);
        shell.pump();
        assert!(shell.dirty);
    }

    #[test]
    fn a_listener_that_throws_does_not_stop_the_rest() {
        let mut shell = Shell::new();
        shell.add(
            "bar",
            "globalThis.onMessage = () => { throw new Error('listener'); };",
        );
        shell.eval(0, r#"subscribe("system.cpu")"#);
        shell.publish_cpu(1.0);
        shell.publish_cpu(2.0);
        let log = logged(|| {
            shell.pump();
        });
        assert!(log.contains("busReceive") && log.contains("listener"));
        shell.publish_cpu(3.0);
        shell.pump();
        assert_eq!(shell.log(0).len(), 2, "the cached value and one event");
    }

    #[test]
    fn a_shell_that_answers_itself_forever_does_not_hang_the_loop() {
        let mut shell = Shell::new();
        shell.add(
            "bar",
            r#"let n = 0;
               globalThis.onMessage = (m) => { if (m.type === "event") set(`cmd-${++n}`, "x", n); };"#,
        );
        shell.eval(0, r#"subscribe("ui.x"); set("cmd-0", "x", 0)"#);
        assert!(shell.pump());
        assert_eq!(shell.log(0).len(), MAX_DELIVERIES);
        assert!(shell.pump(), "the next turn goes on");
        assert_eq!(shell.log(0).len(), 2 * MAX_DELIVERIES);
    }

    #[test]
    fn a_bundle_without_bus_receive_is_told_once_if_it_uses_the_bus() {
        let mut shell = Shell::new();
        let js = SHELL.replace("export function busReceive", "function busReceive");
        shell.try_add("bar", &js).unwrap();
        shell.eval(0, r#"subscribe("system.cpu")"#);
        shell.publish_cpu(1.0);
        shell.publish_cpu(2.0);
        let log = logged(|| {
            shell.pump();
        });
        assert_eq!(log.matches("busReceive").count(), 1, "{log}");
    }
}
