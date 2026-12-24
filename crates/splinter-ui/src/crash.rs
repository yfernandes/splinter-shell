//! JS crashes (`docs/architecture.md` → Failure handling): what counts as one, when to give up,
//! and the page the core draws in a stopped surface's place.
//!
//! A crash is `start` throwing (or its promise rejecting), a call into JS running past
//! [`Limits::time`], or the context running out of [`Limits::memory`]. A throw in an event
//! handler, timer or bus message is logged and the page carries on; it is not a crash.
//!
//! A crashed surface is rebuilt through the dev-reload path ([`ShellSurface::reload`]'s
//! [`PageSource`]), so the new page picks its state up from the bus and other surfaces aren't
//! touched. After [`MAX_CRASHES`] in [`WINDOW`] it stays stopped and shows [`error_page`]
//! until a new bundle arrives or [`App::retry_stopped`] (the hook for `splinter-shell ctl
//! reload`) clears the count.
//!
//! [`ShellSurface::reload`]: crate::surface::ShellSurface::reload
//! [`PageSource`]: crate::reload::PageSource
//! [`App::retry_stopped`]: crate::App::retry_stopped

use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use blitz_dom::BaseDocument;

use crate::js::{attr_qual, qual};

/// Crashes in [`WINDOW`] after which a surface stays stopped.
pub const MAX_CRASHES: usize = 3;
/// See [`MAX_CRASHES`].
pub const WINDOW: Duration = Duration::from_secs(60);

/// How the host words a call stopped by the time limit. [`CrashKind::of`] looks for it.
pub(crate) const TIMED_OUT: &str = "ran past its time limit";
/// What QuickJS throws when an allocation would pass the memory limit.
pub(crate) const OUT_OF_MEMORY: &str = "out of memory";
/// The host's words for a lock page that closed its own surface.
pub(crate) const CLOSED_LOCK: &str = "the page closed its lock surface";

/// The crash of a lock page that closed its surface, if it did.
pub(crate) fn refuse_closed(closed: bool) -> Result<(), String> {
    if closed {
        Err(CLOSED_LOCK.into())
    } else {
        Ok(())
    }
}

/// What a surface's JS context may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Longest a single call into JS (including the microtasks it queued) may run.
    pub time: Duration,
    /// Bytes the context's runtime may allocate.
    pub memory: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(5),
            memory: 256 << 20,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashKind {
    /// `start`, or evaluating the bundle, threw.
    Start,
    /// A call into JS ran past [`Limits::time`].
    TimeLimit,
    /// The context hit [`Limits::memory`].
    MemoryLimit,
    /// A lock page closed its surface, which only unlocking may do.
    ClosedLock,
}

impl CrashKind {
    /// The crash an error from the host means, if any. Every error while starting is one;
    /// later only the limits are.
    pub fn of(error: &str, starting: bool) -> Option<Self> {
        if error.contains(TIMED_OUT) {
            Some(Self::TimeLimit)
        } else if error.contains(OUT_OF_MEMORY) {
            Some(Self::MemoryLimit)
        } else if error == CLOSED_LOCK {
            Some(Self::ClosedLock)
        } else {
            starting.then_some(Self::Start)
        }
    }
}

impl fmt::Display for CrashKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "its script failed to start",
            Self::TimeLimit => "its script ran past the time limit",
            Self::MemoryLimit => "its script hit the memory limit",
            Self::ClosedLock => "its script closed the lock surface",
        })
    }
}

/// One crash, as recorded and logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// On the host clock.
    pub at: Duration,
    pub surface: String,
    pub kind: CrashKind,
    /// The error's first line.
    pub error: String,
    /// The rest: the JS stack, when there is one.
    pub stack: String,
}

impl Crash {
    pub fn new(at: Duration, surface: &str, kind: CrashKind, message: &str) -> Self {
        let (error, stack) = message.split_once('\n').unwrap_or((message, ""));
        Self {
            at,
            surface: surface.to_owned(),
            kind,
            error: error.trim().to_owned(),
            stack: stack.trim_end().to_owned(),
        }
    }

    /// Log it at the error level, inside the surface's span.
    pub fn log(&self, count: usize) {
        tracing::error!(
            at = format_args!("{:.3}s", self.at.as_secs_f64()),
            surface = %self.surface,
            "JS crash {count}/{MAX_CRASHES} in {}s: {}: {}\n{}",
            WINDOW.as_secs(),
            self.kind,
            self.error,
            self.stack,
        );
    }
}

/// What to do after a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Rebuild the page.
    Restart,
    /// Too many: stay stopped.
    Stop,
}

/// A surface's recent crashes.
#[derive(Debug, Default)]
pub struct CrashCount {
    times: VecDeque<Duration>,
}

impl CrashCount {
    /// Count a crash at `now`. Crashes older than [`WINDOW`] no longer count.
    pub fn record(&mut self, now: Duration) -> Verdict {
        while self
            .times
            .front()
            .is_some_and(|&at| now.saturating_sub(at) >= WINDOW)
        {
            self.times.pop_front();
        }
        self.times.push_back(now);
        if self.times.len() >= MAX_CRASHES {
            Verdict::Stop
        } else {
            Verdict::Restart
        }
    }

    /// Crashes that still count.
    pub fn len(&self) -> usize {
        self.times.len()
    }

    /// Forget them: a new bundle or a reload tries again.
    pub fn reset(&mut self) {
        self.times.clear();
    }
}

/// Plain styles, so it shows on any background and stays inside the surface's own size.
const ERROR_CSS: &str = r#"
html, body { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; }
body {
  background: #1e1e2e;
  color: #cdd6f4;
  font-family: sans-serif;
  font-size: 11px;
  line-height: 1.3;
  cursor: default;
  padding: 2px 6px;
  box-sizing: border-box;
  overflow-wrap: anywhere;
}
.title { color: #f38ba8; font-weight: bold; }
.hint { color: #a6adc8; }
"#;

/// The lines [`error_page`] shows.
pub fn error_lines(crash: &Crash) -> [String; 3] {
    [
        format!(
            "Surface \"{}\" stopped: {} {MAX_CRASHES} times in {} s.",
            crash.surface,
            crash.kind,
            WINDOW.as_secs()
        ),
        crash.error.clone(),
        "The stack and earlier crashes are in splinter-shell's log (its stderr, or \
         journalctl --user if it runs as a service). Run `splinter-shell ctl reload` to try again \
         with the same bundle, or save a fixed one in dev mode (SPLINTER_DEV=1)."
            .to_owned(),
    ]
}

/// Fill an empty document with the error for a stopped surface. No JS is involved.
pub fn error_page(doc: &mut BaseDocument, crash: &Crash) {
    let root = doc.root_node().id;
    let mut m = doc.mutate();
    let html = m.create_element(qual("html"), vec![]);
    let head = m.create_element(qual("head"), vec![]);
    let style = m.create_element(qual("style"), vec![]);
    let body = m.create_element(qual("body"), vec![]);
    m.append_children(root, &[html]);
    m.append_children(html, &[head, body]);
    m.append_children(head, &[style]);
    let css = m.create_text_node(ERROR_CSS);
    m.append_children(style, &[css]);
    // Inline, so a short bar shows as much of all three as fits.
    for (i, (line, class)) in error_lines(crash)
        .iter()
        .zip(["title", "error", "hint"])
        .enumerate()
    {
        if i > 0 {
            let gap = m.create_text_node(" \u{2014} ");
            m.append_children(body, &[gap]);
        }
        let class = blitz_dom::Attribute {
            name: attr_qual("class"),
            value: class.to_owned(),
        };
        let span = m.create_element(qual("span"), vec![class]);
        let text = m.create_text_node(line);
        m.append_children(span, &[text]);
        m.append_children(body, &[span]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    #[test]
    fn three_crashes_in_a_minute_stop_the_surface() {
        let mut count = CrashCount::default();
        assert_eq!(count.record(s(0)), Verdict::Restart);
        assert_eq!(count.record(s(10)), Verdict::Restart);
        assert_eq!(count.record(s(59)), Verdict::Stop);
    }

    #[test]
    fn crashes_older_than_the_window_do_not_count() {
        let mut count = CrashCount::default();
        assert_eq!(count.record(s(0)), Verdict::Restart);
        assert_eq!(count.record(s(30)), Verdict::Restart);
        // The first is exactly 60 s old: out of the window.
        assert_eq!(count.record(s(60)), Verdict::Restart);
        assert_eq!(count.len(), 2);
        assert_eq!(count.record(s(89)), Verdict::Stop);
    }

    #[test]
    fn crashes_spread_out_never_stop_it() {
        let mut count = CrashCount::default();
        for minute in 0..20 {
            assert_eq!(count.record(s(minute * 31)), Verdict::Restart);
        }
    }

    #[test]
    fn reset_clears_the_count() {
        let mut count = CrashCount::default();
        count.record(s(0));
        count.record(s(1));
        count.reset();
        assert_eq!(count.len(), 0);
        assert_eq!(count.record(s(2)), Verdict::Restart);
        assert_eq!(count.record(s(3)), Verdict::Restart);
        assert_eq!(count.record(s(4)), Verdict::Stop);
    }

    #[test]
    fn only_limits_are_crashes_after_start() {
        let timed_out = format!("runTimers: {TIMED_OUT} (5 s)");
        assert_eq!(CrashKind::of(&timed_out, false), Some(CrashKind::TimeLimit));
        assert_eq!(
            CrashKind::of("dispatch: InternalError: out of memory", false),
            Some(CrashKind::MemoryLimit)
        );
        assert_eq!(
            CrashKind::of("click: TypeError: x is undefined", false),
            None
        );
        assert_eq!(
            CrashKind::of("start: Error: boom", true),
            Some(CrashKind::Start)
        );
        assert_eq!(CrashKind::of(&timed_out, true), Some(CrashKind::TimeLimit));
    }

    #[test]
    fn a_crash_splits_error_and_stack() {
        let crash = Crash::new(
            s(3),
            "bar",
            CrashKind::Start,
            "start: Error: boom\n    at start (bundle:4:9)\n",
        );
        assert_eq!(crash.error, "start: Error: boom");
        assert_eq!(crash.stack, "    at start (bundle:4:9)");
        let none = Crash::new(s(3), "bar", CrashKind::Start, "no stack");
        assert_eq!(none.stack, "");
    }

    #[test]
    fn the_error_page_names_the_surface_and_the_way_out() {
        let crash = Crash::new(s(1), "bar", CrashKind::TimeLimit, "start: interrupted");
        let mut doc = crate::js::new_document(300, 100, 1.0, None, None);
        error_page(&mut doc, &crash);
        let text = doc.root_element().text_content();
        assert!(text.contains("Surface \"bar\" stopped"), "{text}");
        assert!(text.contains("start: interrupted"), "{text}");
        assert!(text.contains("log"), "{text}");
        assert!(text.contains("SPLINTER_DEV=1"), "{text}");
    }

    mod limits {
        use std::cell::Cell;
        use std::rc::Rc;

        use super::*;
        use crate::input::Clock;
        use crate::js::{Bundle, JsPage, new_document};

        const HOOKS: &str = "
            export function dispatch() { return 0; }
            export function runFrame() {}
        ";

        fn page(js: &str, limits: Limits) -> Result<JsPage, String> {
            let bundle = Bundle {
                js: format!("{HOOKS}\n{js}"),
                css: String::new(),
            };
            let clock = Rc::new(Clock::Manual(Cell::new(Duration::ZERO)));
            JsPage::on_bus(
                &Rc::default(),
                new_document(100, 30, 1.0, None, None),
                &bundle,
                "bar",
                None,
                clock,
                limits,
            )
        }

        fn tight() -> Limits {
            Limits {
                time: Duration::from_millis(50),
                memory: 16 << 20,
            }
        }

        #[test]
        fn a_start_that_never_returns_is_stopped() {
            let js = "export function start() { for (;;) {} }\nexport function runTimers() {}";
            let err = page(js, tight()).err().unwrap();
            assert_eq!(
                CrashKind::of(&err, true),
                Some(CrashKind::TimeLimit),
                "{err}"
            );
        }

        #[test]
        fn js_cannot_catch_the_time_limit() {
            let js = "export function start() { for (;;) { try { for (;;) {} } catch {} } }
                      export function runTimers() {}";
            let err = page(js, tight()).err().unwrap();
            assert_eq!(
                CrashKind::of(&err, true),
                Some(CrashKind::TimeLimit),
                "{err}"
            );
        }

        #[test]
        fn a_hanging_timer_after_start_is_a_crash() {
            let js = "export function start() {}
                      export function runTimers() { for (;;) {} }";
            let mut page = page(js, tight()).unwrap();
            assert_eq!(page.take_crash(), None);
            page.run_timers_now();
            let err = page.take_crash().expect("a crash");
            assert_eq!(
                CrashKind::of(&err, false),
                Some(CrashKind::TimeLimit),
                "{err}"
            );
        }

        #[test]
        fn a_hanging_microtask_is_a_crash() {
            let js = "export function start() {}
                      export function runTimers() { Promise.resolve().then(() => { for (;;) {} }); }";
            let mut page = page(js, tight()).unwrap();
            page.run_timers_now();
            let err = page.take_crash().expect("a crash");
            assert_eq!(
                CrashKind::of(&err, false),
                Some(CrashKind::TimeLimit),
                "{err}"
            );
        }

        #[test]
        fn running_out_of_memory_on_start_is_a_crash() {
            let js =
                "export function start() { const a = []; for (;;) a.push(new Array(1e5).fill(1)); }
                      export function runTimers() {}";
            let err = page(
                js,
                Limits {
                    time: Duration::from_secs(30),
                    ..tight()
                },
            )
            .err()
            .unwrap();
            assert_eq!(
                CrashKind::of(&err, true),
                Some(CrashKind::MemoryLimit),
                "{err}"
            );
        }

        #[test]
        fn running_out_of_memory_later_is_a_crash() {
            let js = "export function start() {}
                      export function runTimers() { const a = []; for (;;) a.push(new Array(1e5).fill(1)); }";
            let mut page = page(
                js,
                Limits {
                    time: Duration::from_secs(30),
                    ..tight()
                },
            )
            .unwrap();
            page.run_timers_now();
            let err = page.take_crash().expect("a crash");
            assert_eq!(
                CrashKind::of(&err, false),
                Some(CrashKind::MemoryLimit),
                "{err}"
            );
        }

        #[test]
        fn a_throwing_timer_is_not_a_crash() {
            let js = "export function start() {}
                      export function runTimers() { throw new Error('tick'); }";
            let mut page = page(js, tight()).unwrap();
            page.run_timers_now();
            assert_eq!(page.take_crash(), None);
        }

        #[test]
        fn an_async_start_that_rejects_fails_to_start() {
            let js = "export async function start() { await null; throw new Error('later'); }
                      export function runTimers() {}";
            let err = page(js, tight()).err().unwrap();
            assert!(err.contains("later"), "{err}");
            assert_eq!(CrashKind::of(&err, true), Some(CrashKind::Start));
        }

        #[test]
        fn a_start_that_throws_fails_to_start() {
            let js = "export function start() { throw new Error('boom'); }
                      export function runTimers() {}";
            let err = page(js, tight()).err().unwrap();
            let crash = Crash::new(
                Duration::ZERO,
                "bar",
                CrashKind::of(&err, true).unwrap(),
                &err,
            );
            assert_eq!(crash.kind, CrashKind::Start);
            assert!(crash.error.contains("boom"), "{crash:?}");
            assert!(crash.stack.contains("bundle"), "{crash:?}");
        }
    }
}
