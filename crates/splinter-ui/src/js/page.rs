//! One surface's page: a Blitz document driven by the shell's bundle.

use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use blitz_dom::{BaseDocument, DocumentConfig, FontContext, NodeId};
use blitz_traits::events::{BlitzImeEvent, BlitzKeyEvent, UiEvent, UiEventData};
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use blitz_traits::time::Timestamp;
use rquickjs::function::IntoArgs;
use splinter_ipc::Envelope;
use splinter_ipc::broker::ClientId;

use super::JsResult;
use super::bundle::Bundle;
use super::bus::{Bus, BusPort};
use super::dom::{caret_area, is_composing, qual, scroll_to_caret, text_input};
use super::events::{Detail, JsEvents, RecordedEvent};
use super::host::JsHost;
use crate::crash::Limits;
use crate::ime::{Edit, Field};
use crate::input::Clock;

/// Page-level CSS the host adds ahead of the bundle's stylesheet. It paints no background:
/// surfaces are see-through wherever the shell draws nothing.
const BASE_CSS: &str = r#"
html, body { margin: 0; padding: 0; height: 100%; }
body {
  color: #cdd6f4;
  font-family: sans-serif;
  font-size: 14px;
  /* A bar is not a document: no I-beam over labels, no drag-selecting them. */
  cursor: default;
}
* { user-select: none; }
input { cursor: text; }
/* Covers the box its panels are placed in, and never takes the pointer from them. */
merged-shape {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  pointer-events: none;
}
"#;

/// A document for a surface of `width` x `height` logical pixels. `font_ctx` holds the shell's
/// own fonts (see [`font_context`](super::font_context)); `None` leaves only the system's.
pub fn new_document(
    width: u32,
    height: u32,
    scale: f32,
    shell_provider: Option<Arc<dyn ShellProvider>>,
    font_ctx: Option<FontContext>,
) -> BaseDocument {
    BaseDocument::new(DocumentConfig {
        viewport: Some(Viewport::new(width, height, scale, ColorScheme::Dark)),
        shell_provider,
        font_ctx,
        ..Default::default()
    })
}

/// What came of calling one of the bundle's hooks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HookRun {
    /// The document needs a new frame.
    pub dirty: bool,
    /// The hook didn't do its job. Calling it again at once would likely fail again.
    pub failed: bool,
}

/// A host-built `<html><head><style/></head><body/></html>` shell, with `<body>` as the
/// `root` the bundle mounts into.
pub struct JsPage {
    pub doc: Rc<RefCell<BaseDocument>>,
    #[cfg(test)]
    pub(super) body: NodeId,
    pub(super) host: JsHost,
    events: JsEvents,
    /// The field the input method last put a preedit in.
    composing: Option<NodeId>,
}

impl JsPage {
    /// A page on a bus of its own, for tests that don't use it.
    #[cfg(test)]
    pub fn new(
        doc: BaseDocument,
        bundle: &Bundle,
        surface: &str,
        output: Option<&str>,
        clock: Rc<Clock>,
    ) -> JsResult<Self> {
        Self::on_bus(
            &Rc::default(),
            doc,
            bundle,
            surface,
            output,
            clock,
            Limits::default(),
        )
    }

    pub fn on_bus(
        bus: &Rc<Bus>,
        mut doc: BaseDocument,
        bundle: &Bundle,
        surface: &str,
        output: Option<&str>,
        clock: Rc<Clock>,
        limits: Limits,
    ) -> JsResult<Self> {
        let body = build_shell(&mut doc, &bundle.css);
        let doc = Rc::new(RefCell::new(doc));
        let host = JsHost::new(doc.clone(), clock, BusPort::new(bus, surface), limits)?;
        host.start(bundle, body, surface, output)?;
        // The host's first configure paints the mounted tree anyway.
        host.take_dirty();
        let events = host.events();
        Ok(Self {
            doc,
            #[cfg(test)]
            body,
            host,
            events,
            composing: None,
        })
    }

    /// Run one UI event through Blitz (hit-testing, :hover, focus, click synthesis), then
    /// through the JS listeners. Returns whether the document needs a new frame.
    pub fn handle(&mut self, event: UiEvent) -> bool {
        if let UiEventData::KeyDown(key) = &event.data
            && self.key_down(key)
        {
            return self.host.take_dirty();
        }
        // Like a browser, a click keeps the composed text as it stands.
        if matches!(event.data, UiEventData::PointerDown(_)) {
            self.finish_compose();
        }
        let is_move = matches!(event.data, UiEventData::PointerMove(_));
        let changed = {
            let mut doc = self.doc.borrow_mut();
            let hover_before = doc.get_hover_node_id();
            blitz_dom::EventDriver::new(&mut *doc, &mut self.events).handle_ui_event(event);
            // Moves are the common case: only repaint when the hovered node changed.
            let changed = !is_move || doc.get_hover_node_id() != hover_before || doc.has_changes();
            doc.clear_changes();
            changed
        };
        if let Err(err) = self.host.dispatch(&mut self.events.queue) {
            tracing::warn!("{err}");
        }
        // Hover, focus and active changes restyle without a host call.
        if changed {
            self.host.state.stale.set(true);
        }
        changed | self.host.take_dirty()
    }

    /// Run the `keydown` listeners of the focused node and its ancestors, before Blitz edits
    /// text or moves focus. Returns whether one called `preventDefault()`.
    fn key_down(&mut self, key: &BlitzKeyEvent) -> bool {
        if !self.host.state.is_listening("keydown") {
            return false;
        }
        let chain = {
            let doc = self.doc.borrow();
            // Blitz sends keys to the root element when nothing has focus.
            let target = doc.get_focussed_node_id();
            doc.node_chain(target.unwrap_or_else(|| doc.root_element().id))
        };
        let mut event = vec![RecordedEvent {
            chain,
            name: "keydown",
            detail: Detail::Key(key.clone()),
        }];
        self.host.dispatch(&mut event).unwrap_or_else(|err| {
            tracing::warn!("{err}");
            false
        })
    }

    /// Apply one step from the input method to the focused field, then tell JS if its text
    /// changed. Returns whether the document needs a new frame.
    pub fn apply_ime(&mut self, edit: &Edit, now: Timestamp) -> bool {
        let Some(id) = self.doc.borrow().get_focussed_node_id() else {
            return false;
        };
        {
            let mut doc = self.doc.borrow_mut();
            let Some(input) = text_input(&doc, id) else {
                return false;
            };
            if edit.is_empty() && !input.editor.is_composing() {
                return false;
            }
            let before = input.editor.raw_text().to_owned();
            let mut send = |doc: &mut BaseDocument, event| {
                let event = UiEvent::new(UiEventData::Ime(event), now);
                blitz_dom::EventDriver::new(doc, &mut self.events).handle_ui_event(event);
            };
            send(&mut doc, BlitzImeEvent::Preedit(String::new(), None));
            // Blitz ignores `BlitzImeEvent::DeleteSurrounding`.
            doc.with_text_input(id, |mut driver| {
                if let Some(len) = NonZeroUsize::new(edit.delete_before) {
                    driver.delete_bytes_before_selection(len);
                }
                if let Some(len) = NonZeroUsize::new(edit.delete_after) {
                    driver.delete_bytes_after_selection(len);
                }
            });
            // An empty commit would still delete the selection.
            if !edit.commit.is_empty() {
                send(&mut doc, BlitzImeEvent::Commit(edit.commit.clone()));
            }
            if !edit.preedit.is_empty() {
                let preedit = BlitzImeEvent::Preedit(edit.preedit.clone(), edit.cursor);
                send(&mut doc, preedit);
            }
            self.composing = is_composing(&doc, id).then_some(id);
            scroll_to_caret(&mut doc, id);
            doc.clear_changes();

            // Blitz sends `input` for a commit only. Browsers also send it for a preedit, which
            // is part of `value`, and for a deletion. JS runs after the whole step, so one is
            // enough, and only if the text really changed.
            self.events.queue.retain(|event| event.name != "input");
            let after = text_input(&doc, id).map(|input| input.editor.raw_text());
            if after != Some(&before) && self.host.state.is_listening("input") {
                self.events.queue.push(RecordedEvent {
                    chain: doc.node_chain(id),
                    name: "input",
                    detail: Detail::None,
                });
            }
        }
        if let Err(err) = self.host.dispatch(&mut self.events.queue) {
            tracing::warn!("{err}");
        }
        self.host.state.stale.set(true);
        self.host.take_dirty();
        true
    }

    /// Turn the preedit, if any, into ordinary text.
    fn finish_compose(&mut self) {
        if let Some(id) = self.composing.take() {
            let mut doc = self.doc.borrow_mut();
            doc.with_text_input(id, |mut driver| driver.finish_compose());
        }
    }

    /// The focused text field, for the input method. `None` if something else has focus, or if
    /// the field hasn't been laid out yet.
    pub fn text_field(&mut self) -> Option<Field> {
        let id = self.doc.borrow().get_focussed_node_id();
        // JS moved the focus mid-composition.
        if self.composing.is_some() && self.composing != id {
            self.finish_compose();
        }
        let (id, doc) = (id?, self.doc.borrow());
        let input = text_input(&doc, id)?;
        let editor = &input.editor;
        let selection = editor.raw_selection();
        let (cursor, anchor) = match editor.raw_compose() {
            Some(preedit) => (preedit.start, preedit.start),
            None => (selection.focus().index(), selection.anchor().index()),
        };
        Some(Field {
            id,
            text: editor.text().to_string(),
            cursor,
            anchor,
            composing: editor.is_composing(),
            password: doc.get_node(id)?.attr("type".into()) == Some("password"),
            area: caret_area(&doc, id, input)?,
        })
    }

    /// Why the context has to be rebuilt, once a call ran past the time limit or out of
    /// memory. Other errors are logged and the page carries on.
    pub fn take_crash(&self) -> Option<String> {
        self.host.state.fatal.borrow_mut().take()
    }

    /// Whether JS asked for this surface to be closed.
    pub fn is_closed(&self) -> bool {
        self.host.state.closed.get()
    }

    /// When [`run_timers`](Self::run_timers) is next due, on the host clock.
    pub fn next_timer(&self) -> Option<Duration> {
        self.host.state.wake.get()
    }

    /// Run the JS timers that are due.
    pub fn run_timers(&mut self) -> HookRun {
        let started = self.host.state.clock.elapsed();
        let mut run = self.enter("runTimers", ());
        // A working hook runs everything that was due, so its next deadline is later: even a
        // zero delay counts from the moment JS asks for it.
        run.failed |= self.next_timer().is_some_and(|due| due <= started);
        run
    }

    /// Whether `requestAnimationFrame` callbacks are waiting for a frame callback.
    pub fn wants_frame(&self) -> bool {
        self.host.state.frame_wanted.get()
    }

    /// Run the `requestAnimationFrame` callbacks for the frame at `now`.
    pub fn run_frame(&mut self, now: Timestamp) -> HookRun {
        // Calling the hook uses up the request.
        if !self.host.state.frame_wanted.replace(false) {
            return HookRun::default();
        }
        let run = self.enter("runFrame", (now.since_origin().as_secs_f64() * 1000.0,));
        if run.failed {
            // The callbacks may still be waiting, so the caller can try again.
            self.host.state.frame_wanted.set(true);
        }
        run
    }

    /// Call `runTimers` whether or not a timer is due.
    #[cfg(test)]
    pub fn run_timers_now(&mut self) -> HookRun {
        self.enter("runTimers", ())
    }

    /// Run a script in the page's context.
    #[cfg(test)]
    pub fn eval<T: for<'js> rquickjs::FromJs<'js>>(&self, code: &str) -> JsResult<T> {
        self.host.eval(code)
    }

    #[cfg(test)]
    pub fn merged_shapes(&self) -> std::cell::Ref<'_, crate::merged_shape::MergedShapes> {
        self.host.state.merged.borrow()
    }

    /// How many outlines the page's merged shapes worked out.
    #[cfg(test)]
    pub fn outlines(&self) -> usize {
        self.merged_shapes().outlines()
    }

    /// The page's identity on the bus, once it has used it.
    pub fn bus_client(&self) -> Option<ClientId> {
        self.host.state.bus.client()
    }

    /// Hand the bundle an envelope the broker addressed to [`bus_client`](Self::bus_client).
    /// Returns whether the document needs a new frame.
    pub fn receive(&mut self, envelope: &Envelope) -> bool {
        let json = envelope.encode_string().map_err(|e| e.to_string());
        if let Err(err) = json.and_then(|json| self.host.receive(&json)) {
            tracing::warn!("{err}");
        }
        self.host.take_dirty()
    }

    /// Call into the bundle.
    fn enter<A>(&mut self, name: &str, args: A) -> HookRun
    where
        A: for<'js> IntoArgs<'js>,
    {
        let result = self.host.call(name, args);
        if let Err(err) = &result {
            tracing::warn!("{err}");
        }
        HookRun {
            dirty: self.host.take_dirty(),
            failed: result.is_err(),
        }
    }

    /// Advance CSS animations to `now`, then run style and layout, and bring the merged shapes
    /// up to date with it.
    pub fn resolve(&self, now: Timestamp) {
        let mut doc = self.doc.borrow_mut();
        doc.resolve_frame(now);
        self.host.state.merged.borrow_mut().follow(&mut doc);
        self.host.state.stale.set(false);
    }
}

/// Build the shell. The stylesheet goes into the `<style>` element at startup; Blitz turns
/// `<style>` text into an author stylesheet when the mutator flushes.
fn build_shell(doc: &mut BaseDocument, bundle_css: &str) -> NodeId {
    let root = doc.root_node().id;
    let mut m = doc.mutate();
    let html = m.create_element(qual("html"), vec![]);
    let head = m.create_element(qual("head"), vec![]);
    let style = m.create_element(qual("style"), vec![]);
    let body = m.create_element(qual("body"), vec![]);
    m.append_children(root, &[html]);
    m.append_children(html, &[head, body]);
    m.append_children(head, &[style]);
    let css = m.create_text_node(&format!("{BASE_CSS}\n{bundle_css}"));
    m.append_children(style, &[css]);
    body
}
