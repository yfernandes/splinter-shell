//! Blitz events on their way to the JS listeners.
//!
//! Blitz's `EventDriver` holds the document mutably while it calls an `EventHandler`, so JS
//! can't run from there. [`JsEvents`] records each event instead, and `JsHost::dispatch`
//! replays them into JS once the driver has returned. The cost is that `preventDefault()`
//! can't cancel Blitz's default actions. `keydown` is the exception: `JsPage::handle` runs
//! its JS listeners first, and Blitz never sees a prevented key.

use std::rc::Rc;

use blitz_dom::{Document, EventHandler, NodeId};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzWheelDelta, BlitzWheelEvent, DomEvent, DomEventData,
    EventState,
};
use rquickjs::{Ctx, Object};

use super::host::HostState;

/// An event Blitz dispatched, waiting to be replayed into JS.
#[derive(Debug, Clone)]
pub(super) struct RecordedEvent {
    /// Target first, then its ancestors (just the target for events that don't bubble).
    pub chain: Vec<NodeId>,
    pub name: &'static str,
    pub detail: Detail,
}

#[derive(Debug, Clone)]
pub(super) enum Detail {
    Pointer(BlitzPointerEvent),
    Key(BlitzKeyEvent),
    Wheel(BlitzWheelEvent),
    None,
}

/// The Blitz-side event handler: records the events JS has listeners for.
pub(super) struct JsEvents {
    pub state: Rc<HostState>,
    pub queue: Vec<RecordedEvent>,
}

impl EventHandler for &mut JsEvents {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        _: &mut dyn Document,
        _: &mut EventState,
    ) {
        let name = event.name();
        // `JsPage::handle` already ran the keydown listeners.
        if matches!(event.data, DomEventData::KeyDown(_)) || !self.state.is_listening(name) {
            return;
        }
        let chain = if event.bubbles {
            chain.to_vec()
        } else {
            vec![event.target]
        };
        let detail = match &event.data {
            DomEventData::PointerMove(p)
            | DomEventData::PointerDown(p)
            | DomEventData::PointerUp(p)
            | DomEventData::PointerEnter(p)
            | DomEventData::PointerLeave(p)
            | DomEventData::PointerOver(p)
            | DomEventData::PointerOut(p)
            | DomEventData::MouseMove(p)
            | DomEventData::MouseDown(p)
            | DomEventData::MouseUp(p)
            | DomEventData::MouseEnter(p)
            | DomEventData::MouseLeave(p)
            | DomEventData::MouseOver(p)
            | DomEventData::MouseOut(p)
            | DomEventData::Click(p)
            | DomEventData::ContextMenu(p)
            | DomEventData::DoubleClick(p) => Detail::Pointer(p.clone()),
            DomEventData::KeyDown(k) | DomEventData::KeyUp(k) | DomEventData::KeyPress(k) => {
                Detail::Key(k.clone())
            }
            DomEventData::Wheel(w) => Detail::Wheel(w.clone()),
            _ => Detail::None,
        };
        self.queue.push(RecordedEvent {
            chain,
            name,
            detail,
        });
    }
}

/// The fields handlers read off DOM events, as a plain object JS merges into its event.
pub(super) fn detail_object<'js>(ctx: &Ctx<'js>, detail: &Detail) -> rquickjs::Result<Object<'js>> {
    let obj = Object::new(ctx.clone())?;
    match detail {
        Detail::Pointer(p) => {
            obj.set("clientX", p.coords.client_x)?;
            obj.set("clientY", p.coords.client_y)?;
            obj.set("pageX", p.coords.page_x)?;
            obj.set("pageY", p.coords.page_y)?;
            obj.set("screenX", p.coords.screen_x)?;
            obj.set("screenY", p.coords.screen_y)?;
            obj.set("offsetX", p.element.x)?;
            obj.set("offsetY", p.element.y)?;
            obj.set("button", p.button as i32)?;
            obj.set("buttons", p.buttons.bits())?;
            set_mods(&obj, p.mods)?;
        }
        Detail::Key(k) => {
            obj.set("key", k.key.to_string())?;
            obj.set("code", k.code.to_string())?;
            obj.set("repeat", k.is_auto_repeating)?;
            obj.set("isComposing", k.is_composing)?;
            set_mods(&obj, k.modifiers)?;
        }
        Detail::Wheel(w) => {
            // DOM deltas are positive down and right; Blitz's are positive up and left.
            // `deltaMode` is 0 for pixels and 1 for lines.
            let (x, y, mode) = match w.delta {
                BlitzWheelDelta::Lines(x, y) => (x, y, 1),
                BlitzWheelDelta::Pixels(x, y) => (x, y, 0),
            };
            obj.set("deltaX", -x)?;
            obj.set("deltaY", -y)?;
            obj.set("deltaMode", mode)?;
            obj.set("clientX", w.coords.client_x)?;
            obj.set("clientY", w.coords.client_y)?;
            obj.set("buttons", w.buttons.bits())?;
            set_mods(&obj, w.mods)?;
        }
        Detail::None => {}
    }
    Ok(obj)
}

fn set_mods(obj: &Object<'_>, mods: keyboard_types::Modifiers) -> rquickjs::Result<()> {
    use keyboard_types::Modifiers as M;
    obj.set("ctrlKey", mods.contains(M::CONTROL))?;
    obj.set("shiftKey", mods.contains(M::SHIFT))?;
    obj.set("altKey", mods.contains(M::ALT))?;
    obj.set("metaKey", mods.contains(M::META))?;
    Ok(())
}
