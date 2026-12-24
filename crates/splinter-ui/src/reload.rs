//! Dev reload (`SPLINTER_DEV=1`, `docs/architecture.md` → Failure handling): on `dev.changed`,
//! every surface keeps its Wayland surface and gets a new document, JS context and bus client
//! made from the bundle as it is now on disk.
//!
//! The caller reads the files once and hands them to [`App::reload`]. The script is compiled
//! once before any surface is touched, so a syntax error is logged once and every surface keeps
//! its page. A bundle that compiles but throws while starting is caught per surface, which then
//! keeps its old page too.
//!
//! State survives through the bus: the new page is built before the old one is dropped, so its
//! subscriptions reach the broker first and get the cached values, `ui.*` included, while the
//! old client's disconnect follows. A channel never loses its last watcher on the way, so the
//! services behind it don't stop and start again.

use std::rc::Rc;
use std::sync::Arc;

use blitz_dom::FontContext;
use blitz_traits::shell::ShellProvider;
use rquickjs::{CatchResultExt, Context, Module, Runtime};
use splinter_ipc::broker::{Broker, ClientId, Outbound};

use crate::app::App;
use crate::crash::{Limits, refuse_closed};
use crate::input::Clock;
use crate::js::{Bundle, Bus, JsPage, new_document};

/// The channel that triggers a reload.
const CHANGED: &str = "dev.changed";

/// The broker client that listens for `dev.changed` on the UI's behalf.
pub struct DevReload {
    client: ClientId,
}

impl DevReload {
    /// Subscribe to `dev.changed`. Fails if the dev service isn't registered.
    pub fn subscribe(broker: &mut Broker) -> Result<Self, String> {
        let client = broker.connect();
        broker
            .subscribe(client, CHANGED)
            .map_err(|e| format!("subscribing to {CHANGED}: {}", e.message))?;
        Ok(Self { client })
    }

    /// Whether `outbound` is ours: a `dev.changed` asking for a reload. Pass the rest on.
    pub fn is_change(&self, outbound: &Outbound) -> bool {
        outbound.client == self.client
    }
}

/// Compile `bundle`'s script without running it, in a scratch runtime.
pub(crate) fn check(bundle: &Bundle) -> Result<(), String> {
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    ctx.with(|ctx| {
        Module::declare(ctx.clone(), "bundle", bundle.js.as_str())
            .catch(&ctx)
            .map(drop)
            .map_err(|e| e.to_string())
    })
}

/// Everything a surface's page is made from.
pub(crate) struct PageSource<'a> {
    pub bus: &'a Rc<Bus>,
    pub bundle: &'a Bundle,
    pub fonts: Option<&'a FontContext>,
    pub provider: Option<Arc<dyn ShellProvider>>,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub surface: &'a str,
    pub output: Option<&'a str>,
    pub clock: &'a Rc<Clock>,
    pub limits: Limits,
    /// Whether the page may close its surface. If not, one that does so in `start` didn't start.
    pub may_close: bool,
}

impl PageSource<'_> {
    /// A fresh document with the bundle started in it, as a bus client of its own.
    pub fn build(&self) -> Result<JsPage, String> {
        let doc = new_document(
            self.width,
            self.height,
            self.scale,
            self.provider.clone(),
            self.fonts.cloned(),
        );
        let page = JsPage::on_bus(
            self.bus,
            doc,
            self.bundle,
            self.surface,
            self.output,
            self.clock.clone(),
            self.limits,
        )?;
        refuse_closed(!self.may_close && page.is_closed())?;
        Ok(page)
    }
}

impl App {
    /// Rebuild every surface's page from `bundle` and `fonts`, keeping the Wayland surfaces.
    /// If the script doesn't compile, nothing changes and the error is logged.
    ///
    /// The new pages' bus requests wait for the next [`pump_bus`](App::pump_bus), which the
    /// next [`timeout`](App::timeout) doesn't wait for.
    pub fn reload(&mut self, bundle: Bundle, fonts: Option<FontContext>) {
        if let Err(err) = check(&bundle) {
            tracing::error!("dev reload: the bundle doesn't compile, keeping the old one: {err}");
            return;
        }
        self.config.bundle = bundle;
        self.config.fonts = fonts;
        let mut failed = 0;
        for surface in &mut self.surfaces {
            if !surface.reload(&self.config, &self.qh, &self.compositor) {
                failed += 1;
            }
        }
        self.bus_behind = true;
        let total = self.surfaces.len();
        if failed == 0 {
            tracing::info!("dev reload: rebuilt {total} surface(s)");
        } else {
            tracing::error!("dev reload: {failed} of {total} surface(s) kept their old page");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use serde_json::json;
    use splinter_ipc::ui_state::UiState;

    use super::*;
    use crate::crash::{CrashCount, CrashKind, Verdict};

    /// Subscribes to `system.cpu` and `ui.*` and logs what arrives, tagged with `VERSION`.
    const SHELL: &str = r#"
        globalThis.log = [];
        const send = (type, channel, rest) =>
            __busSend(JSON.stringify({ v: 1, type, channel, ...rest }));
        export function start() {
            send("subscribe", "system.cpu");
            send("subscribe", "ui.*");
        }
        export function dispatch() { return 0; }
        export function runTimers() {}
        export function runFrame() {}
        export function busReceive(json) {
            const m = JSON.parse(json);
            if (m.type === "event") log.push(`${VERSION} ${m.channel} ${JSON.stringify(m.payload)}`);
        }
        globalThis.setDrawer = (value) =>
            send("command", "ui.set", { id: "cmd-1", payload: { key: "drawer", value } });
    "#;

    fn bundle(version: &str) -> Bundle {
        Bundle {
            js: format!("const VERSION = {version:?};\n{SHELL}"),
            css: String::new(),
        }
    }

    /// The broker's owner and one offscreen page, as `App` has them minus Wayland.
    struct Shell {
        bus: Rc<Bus>,
        broker: Broker,
        ui: UiState,
        clock: Rc<Clock>,
        page: JsPage,
    }

    impl Shell {
        fn new() -> Self {
            let mut broker = Broker::new();
            let ui = UiState::register(&mut broker).unwrap();
            let bus = Rc::default();
            let clock = Rc::new(Clock::Manual(Cell::new(Duration::ZERO)));
            let page = source(&bus, &bundle("v0"), &clock).build().unwrap();
            let mut shell = Self {
                bus,
                broker,
                ui,
                clock,
                page,
            };
            shell.pump();
            shell
        }

        fn reload(&mut self, bundle: &Bundle) -> Result<(), String> {
            check(bundle)?;
            // As `ShellSurface::reload`: build first, then drop the old page.
            self.page = source(&self.bus, bundle, &self.clock).build()?;
            self.pump();
            Ok(())
        }

        fn pump(&mut self) {
            let page = &mut self.page;
            self.bus.pump(
                &mut self.broker,
                |broker| {
                    self.ui.run(broker);
                    while broker.drain_transition().is_some() {}
                },
                |out| {
                    if page.bus_client() == Some(out.client) {
                        page.receive(&out.envelope);
                    }
                },
            );
        }

        fn log(&self) -> Vec<String> {
            self.page.eval("log").unwrap()
        }
    }

    fn source<'a>(bus: &'a Rc<Bus>, bundle: &'a Bundle, clock: &'a Rc<Clock>) -> PageSource<'a> {
        PageSource {
            bus,
            bundle,
            fonts: None,
            provider: None,
            width: 100,
            height: 30,
            scale: 1.0,
            surface: "bar",
            output: None,
            clock,
            limits: Limits::default(),
            may_close: true,
        }
    }

    #[test]
    fn reloading_twice_replaces_the_client_and_keeps_bus_state() {
        let mut shell = Shell::new();
        shell
            .broker
            .publish("system.cpu", json!({ "percent": 5 }))
            .unwrap();
        shell.page.eval::<()>("setDrawer(true)").unwrap();
        shell.pump();
        let first = shell.page.bus_client().unwrap();
        assert_eq!(shell.broker.watchers("system.cpu"), 1);

        let mut clients = vec![first];
        for version in ["v1", "v2"] {
            shell.reload(&bundle(version)).unwrap();
            let client = shell.page.bus_client().unwrap();
            assert!(!clients.contains(&client), "a new bus client");
            clients.push(client);
            // Only the new page watches: the old one's subscriptions are gone.
            assert_eq!(shell.broker.watchers("system.cpu"), 1);
            let mut log = shell.log();
            log.sort();
            assert_eq!(
                log,
                [
                    format!("{version} system.cpu {{\"percent\":5}}"),
                    format!("{version} ui.drawer true"),
                ],
                "the new context got the cached values"
            );
        }

        // An event now reaches the current page once, and nothing is left for old clients.
        shell
            .broker
            .publish("system.cpu", json!({ "percent": 9 }))
            .unwrap();
        let mut stray = Vec::new();
        shell
            .bus
            .pump(&mut shell.broker, |_| {}, |out| stray.push(out.client));
        assert_eq!(stray, [clients[2]]);
        // `ui.*` isn't counted by `watchers`: check who an update goes to instead.
        shell.page.eval::<()>("setDrawer(false)").unwrap();
        let mut ui = Vec::new();
        let state = &mut shell.ui;
        shell.bus.pump(
            &mut shell.broker,
            |broker| state.run(broker),
            |out| {
                if out.envelope.channel.as_deref() == Some("ui.drawer") {
                    ui.push(out.client);
                }
            },
        );
        assert_eq!(ui, [clients[2]]);
    }

    /// Each rebuild of a lock page that closes in `start` is one more crash, so it ends on the error
    /// page. If it counted as started, it would be a surface with a closed page.
    #[test]
    fn a_lock_page_that_closes_in_start_never_starts() {
        let shell = Shell::new();
        let closes = Bundle {
            js: "export function start() { __close(); }
export function dispatch() { return 0; }
export function runTimers() {}
export function runFrame() {}
export function busReceive() {}"
                .into(),
            css: String::new(),
        };
        let mut page = source(&shell.bus, &closes, &shell.clock);
        assert!(page.build().expect("others may close").is_closed());

        page.may_close = false;
        let mut crashes = CrashCount::default();
        let verdicts = [0, 0, 0].map(|at| {
            let err = page.build().err().expect("it closed its lock surface");
            assert_eq!(CrashKind::of(&err, true), Some(CrashKind::ClosedLock));
            crashes.record(Duration::from_secs(at))
        });
        assert_eq!(
            verdicts,
            [Verdict::Restart, Verdict::Restart, Verdict::Stop]
        );
    }

    #[test]
    fn a_bundle_that_does_not_compile_keeps_the_old_page() {
        let mut shell = Shell::new();
        let client = shell.page.bus_client();
        let broken = Bundle {
            js: "export function start( {".into(),
            css: String::new(),
        };
        let err = shell.reload(&broken).unwrap_err();
        assert!(err.contains("bundle:1"), "{err}");
        assert_eq!(shell.page.bus_client(), client);
        assert_eq!(shell.broker.watchers("system.cpu"), 1);
    }

    #[test]
    fn a_bundle_that_throws_on_start_keeps_the_old_page() {
        let mut shell = Shell::new();
        let client = shell.page.bus_client();
        let throws = Bundle {
            js: format!("{}\nthrow new Error(\"boom\");", bundle("v1").js),
            css: String::new(),
        };
        let err = shell.reload(&throws).unwrap_err();
        assert!(err.contains("boom"), "{err}");
        shell.pump();
        assert_eq!(shell.page.bus_client(), client);
        assert_eq!(shell.broker.watchers("system.cpu"), 1);
        shell
            .broker
            .publish("system.cpu", json!({ "percent": 1 }))
            .unwrap();
        shell.pump();
        assert_eq!(shell.log(), [r#"v0 system.cpu {"percent":1}"#]);
    }
}
