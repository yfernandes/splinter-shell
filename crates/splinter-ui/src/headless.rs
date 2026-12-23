//! One surface's page without a compositor: the bundle runs in a Blitz document of a fixed size
//! that nothing draws. For tests of whole shells (`crates/splinter/tests/minimal.rs`).

use std::rc::Rc;
use std::time::Instant;

use splinter_ipc::broker::Broker;

use crate::crash::Limits;
use crate::input::Clock;
use crate::js::{Bundle, Bus, JsPage, new_document};

/// A mounted surface and the bus it shares with the broker handed to [`pump`](Self::pump).
pub struct Headless {
    page: JsPage,
    bus: Rc<Bus>,
}

impl Headless {
    /// Mounts `bundle` as surface `surface` (on `output`) in a `width` x `height` document, at
    /// scale 1, and lays it out.
    pub fn new(
        bundle: &Bundle,
        surface: &str,
        output: Option<&str>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let bus = Rc::new(Bus::default());
        let clock = Rc::new(Clock::new(Instant::now()));
        let doc = new_document(width, height, 1.0, None, None);
        let page = JsPage::on_bus(&bus, doc, bundle, surface, output, clock, Limits::default())
            .map_err(|err| err.to_string())?;
        page.doc.borrow_mut().resolve_at_frame_time();
        Ok(Self { page, bus })
    }

    /// Runs the bus until it is quiet: applies what the page asked of `broker` and hands the page
    /// what the broker has for it. `settle` runs as in [`App::pump_bus`](crate::App::pump_bus), so
    /// a test passes `|broker| ui_state.run(broker)` for the same effect.
    pub fn pump(&mut self, broker: &mut Broker, mut settle: impl FnMut(&mut Broker)) {
        loop {
            let page = &mut self.page;
            let behind = self.bus.pump(broker, &mut settle, |outbound| {
                if page.bus_client() == Some(outbound.client) {
                    page.receive(&outbound.envelope);
                }
            });
            if !behind && !self.bus.has_requests() {
                break;
            }
        }
        self.page.doc.borrow_mut().resolve_at_frame_time();
    }

    /// The text of every element matching the CSS `selector`, in document order.
    pub fn texts(&self, selector: &str) -> Vec<String> {
        let doc = self.page.doc.borrow();
        let ids = doc.query_selector_all(selector).unwrap_or_default();
        ids.iter()
            .filter_map(|&id| doc.get_node(id))
            .map(|node| node.text_content())
            .collect()
    }
}
