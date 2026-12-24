//! One surface's QuickJS-ng context: evaluating the bundle and calling its exports.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use blitz_dom::{BaseDocument, NodeId};
use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Function, Module, Null, Object, Persistent, Runtime,
    Value, function::IntoArgs,
};

use super::JsResult;
use super::bundle::Bundle;
use super::bus::BusPort;
use super::dom::js_id;
use super::events::{JsEvents, RecordedEvent, detail_object};
use super::functions::install;
use crate::crash::{Limits, OUT_OF_MEMORY, TIMED_OUT};
use crate::input::Clock;
use crate::merged_shape::MergedShapes;

/// Stops a call into JS that runs past its deadline, through the runtime's interrupt handler.
#[derive(Default)]
struct Watchdog {
    /// Set while Rust is inside a call into JS.
    deadline: Cell<Option<Instant>>,
    /// The handler stopped the current call.
    fired: Cell<bool>,
}

/// State the host functions share with the Rust side.
pub(super) struct HostState {
    pub doc: Rc<RefCell<BaseDocument>>,
    /// Set by `__flush()`, at the end of each JS microtask batch that mutated the tree.
    pub dirty: Cell<bool>,
    /// Live listener count per event type.
    pub listening: RefCell<HashMap<String, i32>>,
    /// Nodes JS created minus nodes it dropped: a leak shows up as steady growth.
    pub live_nodes: Cell<i64>,
    pub clock: Rc<Clock>,
    /// When JS wants `runTimers` called, on `clock`.
    pub wake: Cell<Option<Duration>>,
    /// Whether `requestAnimationFrame` callbacks are waiting for a frame.
    pub frame_wanted: Cell<bool>,
    /// Whether the tree changed since layout last ran.
    pub stale: Cell<bool>,
    /// Set once JS asks for its surface to be closed.
    pub closed: Cell<bool>,
    pub bus: BusPort,
    /// A call ran past the time limit or out of memory: the context has to be rebuilt.
    pub fatal: RefCell<Option<String>>,
    pub merged: RefCell<MergedShapes>,
}

impl HostState {
    pub fn is_listening(&self, event: &str) -> bool {
        self.listening.borrow().get(event).is_some_and(|&n| n > 0)
    }

    pub fn created(&self, id: NodeId) -> f64 {
        self.live_nodes.set(self.live_nodes.get() + 1);
        js_id(id)
    }
}

pub(super) struct JsHost {
    // Field order: the exports must drop before the context, and that before its runtime.
    /// The bundle's module namespace, once it has been evaluated.
    exports: OnceCell<Persistent<Object<'static>>>,
    ctx: Context,
    _rt: Runtime,
    pub state: Rc<HostState>,
    /// Whether to complain if a bus message arrives and the bundle can't receive it.
    warn_deaf: Cell<bool>,
    watchdog: Rc<Watchdog>,
    limits: Limits,
}

/// The export that takes bus messages. A bundle that doesn't use the bus can leave it out.
const BUS_RECEIVE: &str = "busReceive";

/// What every bundle has to export besides `start`.
const HOOKS: [&str; 3] = ["dispatch", "runTimers", "runFrame"];

/// The bit `dispatch` sets in its result when a listener called `preventDefault()`.
const PREVENTED: i32 = 1;

impl JsHost {
    pub fn new(
        doc: Rc<RefCell<BaseDocument>>,
        clock: Rc<Clock>,
        bus: BusPort,
        limits: Limits,
    ) -> JsResult<Self> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(limits.memory);
        let watchdog = Rc::new(Watchdog::default());
        let dog = watchdog.clone();
        // QuickJS polls this every few thousand operations; its "interrupted" error can't be
        // caught by JS.
        rt.set_interrupt_handler(Some(Box::new(move || {
            let late = dog.deadline.get().is_some_and(|due| Instant::now() >= due);
            if late {
                dog.fired.set(true);
            }
            late
        })));
        // An async `start` or listener that rejects would otherwise vanish.
        rt.set_host_promise_rejection_tracker(Some(Box::new(|_ctx, _promise, reason, handled| {
            if !handled {
                tracing::warn!("unhandled promise rejection: {}", describe(&reason));
            }
        })));
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        let state = Rc::new(HostState {
            doc,
            dirty: Cell::new(false),
            listening: RefCell::new(HashMap::new()),
            live_nodes: Cell::new(0),
            clock,
            wake: Cell::new(None),
            frame_wanted: Cell::new(false),
            stale: Cell::new(true),
            closed: Cell::new(false),
            bus,
            fatal: RefCell::new(None),
            merged: RefCell::default(),
        });
        ctx.with(|ctx| install(&ctx, &state))
            .map_err(|e| format!("installing host functions: {e}"))?;
        Ok(Self {
            exports: OnceCell::new(),
            ctx,
            _rt: rt,
            state,
            warn_deaf: Cell::new(true),
            watchdog,
            limits,
        })
    }

    /// Run `f` in the context under the time limit. An error from a limit is also kept in
    /// `state.fatal`, since callers only log hook errors.
    fn guarded<R>(&self, f: impl FnOnce(Ctx<'_>) -> JsResult<R>) -> JsResult<R> {
        let outer = self.watchdog.deadline.get().is_none();
        if outer {
            self.watchdog.fired.set(false);
            self.watchdog
                .deadline
                .set(Some(Instant::now() + self.limits.time));
        }
        let result = self.ctx.with(f);
        if !outer {
            return result;
        }
        self.watchdog.deadline.set(None);
        let result = if self.watchdog.fired.get() {
            let why = match result {
                Err(err) => err,
                Ok(_) => "interrupted in a microtask".into(),
            };
            Err(format!(
                "{TIMED_OUT} ({:.1} s): {why}",
                self.limits.time.as_secs_f64()
            ))
        } else {
            result
        };
        if let Err(err) = &result
            && (err.contains(TIMED_OUT) || err.contains(OUT_OF_MEMORY))
        {
            self.state
                .fatal
                .borrow_mut()
                .get_or_insert_with(|| err.clone());
        }
        result
    }

    pub fn events(&self) -> JsEvents {
        JsEvents {
            state: self.state.clone(),
            queue: Vec::new(),
        }
    }

    /// Evaluate the bundle, then have it mount what `surface` shows on `output` into `root`.
    pub fn start(
        &self,
        bundle: &Bundle,
        root: NodeId,
        surface: &str,
        output: Option<&str>,
    ) -> JsResult<()> {
        self.guarded(|ctx| {
            self.evaluate(&ctx, &bundle.js)?;
            let start = self.entry(&ctx, "start")?;
            // Fail now: without `runTimers` a due timer would keep waking the loop, and
            // without `dispatch` recorded events would pile up.
            for hook in HOOKS {
                self.entry(&ctx, hook)?;
            }
            let arg = start_arg(&ctx, root, surface, output).map_err(|e| e.to_string())?;
            let done = start
                .call::<_, Value>((arg,))
                .catch(&ctx)
                .map_err(|e| format!("start: {}", caught(e)))?;
            drain(&ctx)?;
            // An async `start` that rejected failed to start just the same.
            if let Some(promise) = done.as_promise()
                && let Some(Err(e)) = promise.result::<Value>()
            {
                return Err(format!(
                    "start: {}",
                    caught(CaughtError::from_error(&ctx, e))
                ));
            }
            Ok(())
        })
    }

    /// Evaluate the bundle as an ES module and keep its exports.
    fn evaluate(&self, ctx: &Ctx<'_>, source: &str) -> JsResult<()> {
        let failed = |e: String| format!("evaluating the bundle: {e}");
        let (module, done) = Module::declare(ctx.clone(), "bundle", source)
            .and_then(Module::eval)
            .catch(ctx)
            .map_err(|e| failed(caught(e)))?;
        drain(ctx)?;
        // A throw at the top level rejects this promise.
        done.result::<()>()
            .ok_or_else(|| failed("top-level await is still waiting for the host".into()))?
            .catch(ctx)
            .map_err(|e| failed(e.to_string()))?;
        let exports = module.namespace().map_err(|e| failed(e.to_string()))?;
        self.exports
            .set(Persistent::save(ctx, exports))
            .map_err(|_| "the bundle was already started".into())
    }

    /// A function the bundle exports.
    fn entry<'js>(&self, ctx: &Ctx<'js>, name: &str) -> JsResult<Function<'js>> {
        let exports = self.exports.get().ok_or("no bundle was evaluated")?;
        exports
            .clone()
            .restore(ctx)
            .and_then(|exports| exports.get(name))
            .map_err(|e| format!("the bundle exports no function `{name}`: {e}"))
    }

    /// Replay recorded Blitz events into the JS listeners, then run the microtasks they
    /// queued (UI libraries apply state changes there). Returns whether any was prevented.
    pub fn dispatch(&self, events: &mut Vec<RecordedEvent>) -> JsResult<bool> {
        if events.is_empty() {
            return Ok(false);
        }
        let mut prevented = false;
        self.guarded(|ctx| {
            let dispatch = self.entry(&ctx, "dispatch")?;
            for ev in events.drain(..) {
                let chain: Vec<f64> = ev.chain.iter().map(|&id| js_id(id)).collect();
                let detail = detail_object(&ctx, &ev.detail).map_err(|e| e.to_string())?;
                match dispatch
                    .call::<_, i32>((chain, ev.name, detail))
                    .catch(&ctx)
                {
                    Ok(flags) => prevented |= flags & PREVENTED != 0,
                    Err(err) => {
                        let err = caught(err);
                        if err.contains(OUT_OF_MEMORY) || self.watchdog.fired.get() {
                            return Err(format!("dispatching {}: {err}", ev.name));
                        }
                        tracing::warn!("dispatching {}: {err}", ev.name);
                    }
                }
            }
            drain(&ctx)?;
            Ok(prevented)
        })
    }

    /// Call an exported function, then run the microtasks it queued.
    pub fn call<A>(&self, name: &str, args: A) -> JsResult<()>
    where
        A: for<'js> IntoArgs<'js>,
    {
        self.guarded(|ctx| {
            self.entry(&ctx, name)?
                .call::<_, ()>(args)
                .catch(&ctx)
                .map_err(|e| format!("{name}: {}", caught(e)))?;
            drain(&ctx)
        })
    }

    /// Hand an envelope from the broker to the bundle, then run the microtasks that queued.
    pub fn receive(&self, json: &str) -> JsResult<()> {
        let receives = self.ctx.with(|ctx| {
            let exports = self.exports.get().ok_or("no bundle was evaluated")?;
            exports
                .clone()
                .restore(&ctx)
                .and_then(|exports| exports.get::<_, Option<Value>>(BUS_RECEIVE))
                .map(|export| export.is_some())
                .map_err(|e| e.to_string())
        })?;
        if receives {
            return self.call(BUS_RECEIVE, (json,));
        }
        // Once: a subscription would repeat it for every event.
        if self.warn_deaf.replace(false) {
            return Err(format!(
                "the bundle uses the bus but exports no `{BUS_RECEIVE}`, so it gets no messages"
            ));
        }
        Ok(())
    }

    /// Nodes created through the renderer that haven't been dropped yet.
    #[cfg(test)]
    pub fn live_nodes(&self) -> i64 {
        self.state.live_nodes.get()
    }

    /// Run a script in the bundle's context.
    #[cfg(test)]
    pub fn eval<T: for<'js> rquickjs::FromJs<'js>>(&self, code: &str) -> JsResult<T> {
        self.guarded(|ctx| {
            let value = ctx.eval(code).catch(&ctx).map_err(|e| caught(e))?;
            drain(&ctx)?;
            Ok(value)
        })
    }

    /// Whether JS flushed mutations since the last call.
    pub fn take_dirty(&self) -> bool {
        self.state.dirty.replace(false)
    }
}

impl Drop for JsHost {
    /// Also after a failed `start`, which may have subscribed already.
    fn drop(&mut self) {
        self.state.bus.disconnect();
    }
}

/// `{ root, surface, output }`. `output` is `null`, not `undefined`, when there is none.
fn start_arg<'js>(
    ctx: &Ctx<'js>,
    root: NodeId,
    surface: &str,
    output: Option<&str>,
) -> rquickjs::Result<Object<'js>> {
    let arg = Object::new(ctx.clone())?;
    arg.set("root", js_id(root))?;
    arg.set("surface", surface)?;
    match output {
        Some(output) => arg.set("output", output)?,
        None => arg.set("output", Null)?,
    }
    Ok(arg)
}

/// Run queued jobs (microtasks) until none are left. A throwing job is logged and the
/// rest still run, unless it ran out of memory.
fn drain(ctx: &Ctx<'_>) -> JsResult<()> {
    while let Err(err) = ctx.drain_jobs() {
        let message = match err.into_value(ctx) {
            Ok(value) if value.is_null() => OUT_OF_MEMORY.to_owned(),
            Ok(value) => describe(&value),
            Err(e) => format!("reading it failed: {e}"),
        };
        if message.contains(OUT_OF_MEMORY) {
            return Err(format!("microtask: {message}"));
        }
        tracing::warn!("microtask threw: {message}");
    }
    Ok(())
}

/// An error caught from JS, as text. QuickJS throws `null` when it is too short of memory to
/// make an error object.
fn caught(err: CaughtError<'_>) -> String {
    match err {
        CaughtError::Value(value) if value.is_null() => OUT_OF_MEMORY.to_owned(),
        err => err.to_string(),
    }
}

fn describe(value: &Value<'_>) -> String {
    if let Some(exc) = value.as_exception() {
        format!(
            "{}\n{}",
            exc.message().unwrap_or_default(),
            exc.stack().unwrap_or_default()
        )
    } else {
        format!("{value:?}")
    }
}
