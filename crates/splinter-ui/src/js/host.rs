//! One surface's QuickJS-ng context: evaluating the bundle and calling its exports.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use blitz_dom::{BaseDocument, NodeId};
use rquickjs::{
    CatchResultExt, Context, Ctx, Function, Module, Null, Object, Persistent, Runtime, Value,
    function::IntoArgs,
};

use super::JsResult;
use super::bundle::Bundle;
use super::bus::BusPort;
use super::dom::js_id;
use super::events::{JsEvents, RecordedEvent, detail_object};
use super::functions::install;
use crate::input::Clock;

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
}

/// The export that takes bus messages. A bundle that doesn't use the bus can leave it out.
const BUS_RECEIVE: &str = "busReceive";

/// What every bundle has to export besides `start`.
const HOOKS: [&str; 3] = ["dispatch", "runTimers", "runFrame"];

/// The bit `dispatch` sets in its result when a listener called `preventDefault()`.
const PREVENTED: i32 = 1;

impl JsHost {
    pub fn new(doc: Rc<RefCell<BaseDocument>>, clock: Rc<Clock>, bus: BusPort) -> JsResult<Self> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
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
        });
        ctx.with(|ctx| install(&ctx, &state))
            .map_err(|e| format!("installing host functions: {e}"))?;
        Ok(Self {
            exports: OnceCell::new(),
            ctx,
            _rt: rt,
            state,
            warn_deaf: Cell::new(true),
        })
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
        self.ctx.with(|ctx| {
            self.evaluate(&ctx, &bundle.js)?;
            let start = self.entry(&ctx, "start")?;
            // Fail now: without `runTimers` a due timer would keep waking the loop, and
            // without `dispatch` recorded events would pile up.
            for hook in HOOKS {
                self.entry(&ctx, hook)?;
            }
            let arg = start_arg(&ctx, root, surface, output).map_err(|e| e.to_string())?;
            start
                .call::<_, ()>((arg,))
                .catch(&ctx)
                .map_err(|e| format!("start: {e}"))?;
            drain(&ctx)
        })
    }

    /// Evaluate the bundle as an ES module and keep its exports.
    fn evaluate(&self, ctx: &Ctx<'_>, source: &str) -> JsResult<()> {
        let failed = |e: String| format!("evaluating the bundle: {e}");
        let (module, done) = Module::declare(ctx.clone(), "bundle", source)
            .and_then(Module::eval)
            .catch(ctx)
            .map_err(|e| failed(e.to_string()))?;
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
        self.ctx.with(|ctx| {
            let dispatch = self.entry(&ctx, "dispatch")?;
            for ev in events.drain(..) {
                let chain: Vec<f64> = ev.chain.iter().map(|&id| js_id(id)).collect();
                let detail = detail_object(&ctx, &ev.detail).map_err(|e| e.to_string())?;
                match dispatch
                    .call::<_, i32>((chain, ev.name, detail))
                    .catch(&ctx)
                {
                    Ok(flags) => prevented |= flags & PREVENTED != 0,
                    Err(err) => tracing::warn!("dispatching {}: {err}", ev.name),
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
        self.ctx.with(|ctx| {
            self.entry(&ctx, name)?
                .call::<_, ()>(args)
                .catch(&ctx)
                .map_err(|e| format!("{name}: {e}"))?;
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
        self.ctx
            .with(|ctx| ctx.eval(code).catch(&ctx).map_err(|e| e.to_string()))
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
/// rest still run.
fn drain(ctx: &Ctx<'_>) -> JsResult<()> {
    while let Err(err) = ctx.drain_jobs() {
        match err.into_value(ctx) {
            Ok(value) => tracing::warn!("microtask threw: {}", describe(&value)),
            Err(e) => tracing::warn!("microtask threw, and reading it failed: {e}"),
        }
    }
    Ok(())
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
