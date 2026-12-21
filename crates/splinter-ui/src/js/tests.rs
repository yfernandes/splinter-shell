//! The JS host against the fixture shell in `tests/fixture` (its README says how to rebuild it).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use blitz_dom::{BaseDocument, NodeId};
use blitz_traits::events::{
    BlitzPointerEvent, KeyState, MouseEventButton, MouseEventButtons, UiEvent, UiEventData,
};
use blitz_traits::time::Timestamp;
use keyboard_types::Modifiers;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::AxisScroll;

use super::dom::{attr_qual, js_id, qual, rust_id};
use super::page::HookRun;
use super::{Bundle, JsPage, font_context, new_document, transformed_rect};
use crate::ime::{Edit, Field};
use crate::input::{Clock, CursorIcon, key_event, pointer_event, wheel_event};

const JS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixture/bundle.js"
));
const CSS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixture/style.css"
));
const ICONS: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixture/icons.ttf"
));

/// What `bundle.js` is built from, relative to the repository root. Same list as in `build.ts`.
const SOURCES: [&str; 4] = [
    "crates/splinter-ui/tests/fixture/src/dom.ts",
    "crates/splinter-ui/tests/fixture/src/main.ts",
    "packages/sdk/src/dom/host-env.ts",
    "packages/sdk/src/dom/index.ts",
];

const OSD_SIZE: (u32, u32) = (68, 404);
const SEARCH_SIZE: (u32, u32) = (630, 400);

fn fixture() -> Bundle {
    Bundle {
        js: JS.into(),
        css: CSS.into(),
    }
}

fn mount(
    (width, height): (u32, u32),
    surface: &str,
    output: Option<&str>,
    clock: Rc<Clock>,
) -> JsPage {
    let fonts = font_context([ICONS.to_vec()]).expect("fixture font");
    let doc = new_document(width, height, 1.0, None, Some(fonts));
    let page = JsPage::new(doc, &fixture(), surface, output, clock).expect("mount");
    page.resolve(at(0));
    page
}

/// Start a one-off script instead of the fixture.
fn start_script(js: &str) -> Result<JsPage, String> {
    let bundle = Bundle {
        js: js.into(),
        css: String::new(),
    };
    let doc = new_document(100, 100, 1.0, None, None);
    JsPage::new(doc, &bundle, "bar", None, clock())
}

fn counter() -> JsPage {
    mount((1920, 36), "counter", None, clock())
}

fn rail(output: &str) -> JsPage {
    mount((48, 768), "rail", Some(output), clock())
}

fn eval<T: for<'js> rquickjs::FromJs<'js>>(page: &JsPage, code: &str) -> T {
    page.host
        .eval(code)
        .unwrap_or_else(|err| panic!("{code}: {err}"))
}

fn clock() -> Rc<Clock> {
    Rc::new(Clock::Manual(Cell::new(Duration::ZERO)))
}

fn at(ms: u64) -> Timestamp {
    Timestamp::from_duration(Duration::from_millis(ms))
}

#[test]
fn start_gets_the_root_the_surface_and_the_output() {
    let page = rail("DP-1");
    let context: String = eval(&page, "JSON.stringify(startContext)");
    let root = js_id(page.body);
    assert_eq!(
        context,
        format!(r#"{{"root":{root},"surface":"rail","output":"DP-1"}}"#)
    );
    assert!(eval::<bool>(&counter(), "startContext.output === null"));
}

#[test]
fn a_bundle_that_cannot_start_reports_why() {
    let error = |js: &str| start_script(js).err().expect("an error");
    assert!(error("export function start( {").contains("evaluating the bundle"));
    assert!(error("throw new Error('top level')").contains("top level"));
    assert!(error("await new Promise(() => {})").contains("await"));
    assert!(error("export const dispatch = 1").contains("`start`"));

    let hooks = ["dispatch", "runTimers", "runFrame"];
    let export = |name: &str| format!("export function {name}() {{}}\n");
    let all: String = hooks.map(export).concat();
    let throws = format!("{all}export function start() {{ throw new Error('in start') }}");
    assert!(error(&throws).contains("in start"));
    assert!(start_script(&(all + &export("start"))).is_ok());
    for missing in hooks {
        let rest = hooks.into_iter().filter(|&name| name != missing);
        let js: String = rest.chain(["start"]).map(export).collect();
        assert!(error(&js).contains(&format!("`{missing}`")), "{missing}");
    }
}

/// Hooks that throw after asking to be called again right away.
#[test]
fn hooks_that_throw_report_failure_whatever_they_asked_for() {
    let js = "export function start() { __wake(0); __frame(true); }
              export function dispatch() { return 0; }
              export function runTimers() { __wake(__now() + 1); __flush(); throw new Error('timers'); }
              export function runFrame() { __frame(true); throw new Error('frame'); }";
    let mut page = start_script(js).expect("mount");
    let run = page.run_timers();
    assert!(run.failed && run.dirty);
    assert!(page.run_frame(at(0)).failed);
}

/// The callbacks of a frame hook that threw are still waiting, so it has to be called again.
#[test]
fn a_hook_that_fails_once_recovers() {
    let js = "let calls = 0;
              export function start() { __frame(true); }
              export function dispatch() { return 0; }
              export function runTimers() { __wake(-1); }
              export function runFrame() {
                  if (++calls === 1) throw new Error('once');
                  __frame(false);
              }";
    let mut page = start_script(js).expect("mount");
    assert!(page.run_frame(at(0)).failed);
    assert!(page.wants_frame());
    assert_eq!(page.run_frame(at(100)), HookRun::default());
    assert!(!page.wants_frame());
}

/// A hook that returns but leaves its deadline in the past would be called again at once.
#[test]
fn a_timer_hook_that_leaves_its_deadline_overdue_failed() {
    let js = "export function start() { __wake(0); }
              export function dispatch() { return 0; }
              export function runTimers() {}
              export function runFrame() {}";
    let mut page = start_script(js).expect("mount");
    assert!(page.run_timers().failed);
}

#[test]
fn deadlines_a_clock_cannot_hold_mean_never() {
    let page = counter();
    for deadline in ["Infinity", "NaN", "1e300", "-1", "-Infinity"] {
        eval::<()>(&page, "__wake(5)");
        assert_eq!(page.next_timer(), Some(Duration::from_millis(5)));
        eval::<()>(&page, &format!("__wake({deadline})"));
        assert_eq!(page.next_timer(), None, "{deadline}");
    }
}

/// `cargo test` reads the committed `bundle.js`. Fail loudly instead of testing old sources.
#[test]
fn fixture_bundle_matches_its_sources() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for path in SOURCES {
        for byte in std::fs::read(root.join(path)).unwrap() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert!(
        JS.lines()
            .next()
            .unwrap()
            .ends_with(&format!(" {hash:016x}")),
        "bundle.js is stale: run `bun crates/splinter-ui/tests/fixture/build.ts`"
    );
}

#[test]
fn caller_css_applies_and_caller_fonts_shape_ligatures() {
    let page = rail("DP-1");
    let doc = page.doc.borrow();
    let rail = find(&page, ".rail");
    assert_eq!(
        doc.resolved_style_value(rail, "background-color"),
        "rgb(25, 17, 20)"
    );
    assert_eq!(doc.resolved_style_value(rail, "flex-direction"), "column");
    let rect = doc.get_client_bounding_rect(rail).unwrap();
    assert_eq!((rect.width, rect.height), (48.0, 768.0));

    let element = |selector| {
        let node = doc.get_node(find(&page, selector)).unwrap();
        node.element_data().unwrap()
    };
    assert!(element("svg").svg_data().is_some(), "Blitz parsed the SVG");
    let layout = &element(".icon")
        .inline_layout_data
        .as_ref()
        .expect("icon layout")
        .layout;
    let glyphs: Vec<_> = layout
        .lines()
        .flat_map(|line| line.runs())
        .flat_map(|run| run.clusters().flat_map(|cluster| cluster.glyphs()))
        .collect();
    assert_eq!(glyphs.len(), 1, "icon name should shape as a single glyph");
    assert_eq!(glyphs[0].id, 6, "the icon is the fixture font's last glyph");
}

#[test]
fn unreadable_font_files_are_an_error() {
    assert!(font_context([b"not a font".to_vec()]).is_err());
}

#[test]
fn hover_fades_and_state_is_per_page() {
    let mut primary = rail("DP-1");
    let secondary = rail("HDMI-A-1");
    let id = find(&primary, ".power");
    let rect = primary.doc.borrow().get_client_bounding_rect(id).unwrap();
    let center = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let event = pointer_event(
        center,
        MouseEventButton::Main,
        MouseEventButtons::None,
        Modifiers::empty(),
    );
    assert!(primary.handle(UiEvent::untimed(UiEventData::PointerMove(event))));
    // The overlay fades in over 200 ms.
    primary.resolve(at(0));
    primary.resolve(at(50));
    let id = find(&primary, ".overlay");
    let mid: f32 = primary
        .doc
        .borrow()
        .resolved_style_value(id, "opacity")
        .parse()
        .unwrap();
    assert!(mid > 0.0 && mid < 0.08, "mid-fade opacity {mid}");
    primary.resolve(at(250));
    for (page, opacity) in [(&primary, "0.08"), (&secondary, "0")] {
        let id = find(page, ".overlay");
        assert_eq!(
            page.doc.borrow().resolved_style_value(id, "opacity"),
            opacity
        );
    }

    assert!(click(&mut primary, ".toggle"));
    assert_eq!(text(&primary, ".network"), "wifi");
    assert!(query(&secondary, ".network").is_none());
    assert_eq!(active_workspace(&primary), "1");
    assert_eq!(active_workspace(&secondary), "5");
}

/// No listener is involved, so only Blitz's own hover tracking can ask for the repaint.
#[test]
fn css_hover_repaints_on_enter_and_leave_only() {
    let mut page = counter();
    let button = find(&page, ".counter");
    let rect = page.doc.borrow().get_client_bounding_rect(button).unwrap();
    let pointer = |kind: fn(BlitzPointerEvent) -> UiEventData, x: f64| {
        let event = pointer_event(
            (x, rect.y + rect.height / 2.0),
            MouseEventButton::Main,
            MouseEventButtons::None,
            Modifiers::empty(),
        );
        UiEvent::untimed(kind(event))
    };
    let color = |page: &JsPage| {
        page.resolve(at(0));
        page.doc
            .borrow()
            .resolved_style_value(button, "background-color")
    };
    let (idle, hovered) = ("rgb(69, 71, 90)", "rgb(88, 91, 112)");
    let (middle, outside) = (rect.x + rect.width / 2.0, rect.x + rect.width + 200.0);

    assert_eq!(color(&page), idle);
    assert!(page.handle(pointer(UiEventData::PointerMove, middle)));
    assert_eq!(color(&page), hovered);
    assert!(!page.handle(pointer(UiEventData::PointerMove, middle + 1.0)));
    assert_eq!(color(&page), hovered);
    assert!(page.handle(pointer(UiEventData::PointerMove, outside)));
    assert_eq!(color(&page), idle);
}

#[test]
fn wheel_over_workspaces_moves_both_ways() {
    let mut page = rail("DP-1");
    // Wayland axis values: positive scrolls down. Covers a notched wheel and a touchpad.
    let notch = |value120| AxisScroll {
        value120,
        ..Default::default()
    };
    let finger = |absolute| AxisScroll {
        absolute,
        ..Default::default()
    };
    for (scroll, expected) in [
        (notch(120), "2"),
        (notch(120), "3"),
        (notch(-120), "2"),
        (finger(8.0), "3"),
        (finger(-8.0), "2"),
    ] {
        wheel(&mut page, ".workspace", scroll);
        assert_eq!(active_workspace(&page), expected, "after {scroll:?}");
    }
}

/// The label painted in the active workspace's colour.
fn active_workspace(page: &JsPage) -> String {
    let doc = page.doc.borrow();
    let active = doc
        .query_selector_all(".workspace")
        .unwrap()
        .into_iter()
        .find(|id| doc.resolved_style_value(*id, "color") == "rgb(84, 29, 52)")
        .expect("active workspace label");
    doc.get_node(active).unwrap().text_content()
}

/// Scroll vertically over an element, through the same conversion the seat input uses.
fn wheel(page: &mut JsPage, selector: &str, vertical: AxisScroll) {
    let id = find(page, selector);
    let r = page.doc.borrow().get_client_bounding_rect(id).unwrap();
    let at = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let (none, mods) = (MouseEventButtons::None, Modifiers::empty());
    // Blitz sends wheel events to the hovered node.
    let over = pointer_event(at, MouseEventButton::Main, none, mods);
    let scroll = wheel_event(at, AxisScroll::default(), vertical, none, mods).unwrap();
    page.handle(UiEvent::untimed(UiEventData::PointerMove(over)));
    page.handle(UiEvent::untimed(UiEventData::Wheel(scroll)));
    // Let the colour transitions finish.
    let now = page.doc.borrow().frame_time();
    page.resolve(now);
    page.resolve(now + Duration::from_secs(1));
}

fn query(page: &JsPage, selector: &str) -> Option<NodeId> {
    page.doc.borrow().query_selector(selector).unwrap()
}

fn find(page: &JsPage, selector: &str) -> NodeId {
    query(page, selector).unwrap_or_else(|| panic!("no {selector}"))
}

fn text(page: &JsPage, selector: &str) -> String {
    let id = find(page, selector);
    page.doc.borrow().get_node(id).unwrap().text_content()
}

fn click(page: &mut JsPage, selector: &str) -> bool {
    let id = find(page, selector);
    let r = page.doc.borrow().get_client_bounding_rect(id).unwrap();
    let at = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let main = MouseEventButton::Main;
    let down = pointer_event(at, main, MouseEventButtons::Primary, Modifiers::empty());
    let up = pointer_event(at, main, MouseEventButtons::None, Modifiers::empty());
    let mut redraw = page.handle(UiEvent::untimed(UiEventData::PointerDown(down)));
    redraw |= page.handle(UiEvent::untimed(UiEventData::PointerUp(up)));
    page.doc.borrow_mut().resolve_at_frame_time();
    redraw
}

#[test]
fn start_mounts_into_body() {
    let page = counter();
    assert_eq!(text(&page, "button.counter"), "0 clicks");
    let doc = page.doc.borrow();
    let bar = find(&page, ".bar");
    assert_eq!(doc.get_node(bar).unwrap().parent, Some(page.body));
    assert_eq!(
        doc.resolved_style_value(find(&page, "button.counter"), "background-color"),
        "rgb(69, 71, 90)"
    );
    assert!(query(&page, ".badge").is_none());
}

#[test]
fn clicking_the_counter_updates_the_tree() {
    let mut page = counter();
    assert!(click(&mut page, "button.counter"));
    assert_eq!(text(&page, "button.counter"), "1 click");
    // An odd count opens a block: its nodes go in before an anchor.
    assert_eq!(text(&page, ".badge"), "odd");

    click(&mut page, "button.counter");
    assert_eq!(text(&page, "button.counter"), "2 clicks");
    // ...and an even one closes it again, which drops the nodes on the Rust side.
    assert!(query(&page, ".badge").is_none());

    click(&mut page, "button.counter");
    assert_eq!(text(&page, "button.counter"), "3 clicks");
    assert_eq!(text(&page, ".badge"), "odd");
}

/// Opening and closing a block of several nodes, built through a fragment, must not leave
/// nodes behind.
#[test]
fn toggling_a_block_does_not_leak_nodes() {
    let mut page = counter();
    click(&mut page, "button.counter");
    click(&mut page, "button.counter");
    let settled = page.host.live_nodes();
    for _ in 0..25 {
        click(&mut page, "button.counter");
        click(&mut page, "button.counter");
    }
    assert_eq!(text(&page, "button.counter"), "52 clicks");
    assert_eq!(page.host.live_nodes(), settled);
}

#[test]
fn clicks_elsewhere_reach_no_listener() {
    let mut page = counter();
    click(&mut page, ".title");
    assert_eq!(text(&page, "button.counter"), "0 clicks");
}

#[test]
fn js_ids_round_trip() {
    let doc = new_document(10, 10, 1.0, None, None);
    let id = doc.root_node().id;
    assert_eq!(rust_id(js_id(id)), id);
}

/// An OSD page on a hand-driven clock, stepped the way the Wayland loop steps it.
struct Osd {
    page: JsPage,
    clock: Rc<Clock>,
    /// Frames that repainted.
    paints: u32,
}

impl Osd {
    fn new() -> Self {
        let clock = clock();
        Self {
            page: mount(OSD_SIZE, "osd", Some("DP-1"), clock.clone()),
            clock,
            paints: 0,
        }
    }

    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// Advance in 16 ms frames, running due timers first and then the frame.
    fn run(&mut self, ms: u64) {
        let end = self.now() + ms;
        while self.now() < end {
            let next = Duration::from_millis((self.now() + 16).min(end));
            match &*self.clock {
                Clock::Manual(now) => now.set(next),
                Clock::Real(_) => unreachable!(),
            }
            let mut dirty = false;
            if self.page.next_timer().is_some_and(|due| due <= next) {
                dirty |= self.page.run_timers().dirty;
            }
            let now = self.clock.now();
            dirty |= self.page.run_frame(now).dirty;
            if dirty || self.page.doc.borrow().is_animating() {
                self.page.resolve(now);
                self.paints += 1;
            }
        }
    }

    fn pointer(&mut self, kind: fn(BlitzPointerEvent) -> UiEventData, x: f64, y: f64) {
        let main = MouseEventButton::Main;
        let event = pointer_event((x, y), main, MouseEventButtons::None, Modifiers::empty());
        self.page
            .handle(UiEvent::new(kind(event), self.clock.now()));
        self.page.resolve(self.clock.now());
    }

    fn panel(&self) -> kurbo::Rect {
        let id = find(&self.page, ".panel");
        transformed_rect(&self.page.doc.borrow(), id).unwrap()
    }

    fn opacity(&self) -> f64 {
        let id = find(&self.page, ".panel");
        let doc = self.page.doc.borrow();
        doc.resolved_style_value(id, "opacity").parse().unwrap()
    }

    fn volume(&self) -> f64 {
        let id = find(&self.page, "[role=slider]");
        let doc = self.page.doc.borrow();
        let value = doc.get_node(id).unwrap();
        value.attr("aria-valuenow".into()).unwrap().parse().unwrap()
    }

    fn eval<T: for<'js> rquickjs::FromJs<'js>>(&self, code: &str) -> T {
        eval(&self.page, code)
    }
}

#[test]
fn osd_slides_and_fades_in_then_hides_itself() {
    let mut osd = Osd::new();
    let (width, height) = OSD_SIZE;
    let (width, height) = (f64::from(width), f64::from(height));
    assert_eq!(osd.panel().x0, width, "starts just past the right edge");
    assert_eq!(
        osd.panel().size(),
        (width, height).into(),
        "fits its surface"
    );
    assert_eq!(osd.opacity(), 0.0);

    // Opens at 4 s, for 2 s.
    osd.eval::<()>("setTimeout(showOsd, 4000); undefined");
    osd.run(4000);
    assert_eq!(osd.panel().x0, width);
    osd.run(150);
    let (x, opacity) = (osd.panel().x0, osd.opacity());
    assert!(x > 0.0 && x < width, "mid-slide x {x}");
    assert!(opacity > 0.0 && opacity < 1.0, "mid-fade opacity {opacity}");
    osd.run(650);
    assert_eq!((osd.panel().x0, osd.panel().y0), (0.0, 0.0));
    assert_eq!(osd.opacity(), 1.0);

    osd.run(1350);
    let x = osd.panel().x0;
    assert!(x > 0.0 && x < width, "mid-exit x {x}");
    osd.run(650);
    assert_eq!((osd.panel().x0, osd.opacity()), (width, 0.0));
}

/// The surface must stay see-through around the panel, or closing it leaves a box.
#[test]
fn osd_paints_nothing_outside_its_panel() {
    use anyrender::ImageRenderer;
    let (width, height) = OSD_SIZE;
    let mut osd = Osd::new();
    let paint = |osd: &Osd| {
        let mut pixels = Vec::new();
        anyrender_vello_cpu::VelloCpuImageRenderer::new(width, height).render_to_vec(
            |scene| {
                let mut doc = osd.page.doc.borrow_mut();
                blitz_paint::paint_scene(scene, &mut doc, 1.0, width, height, 0, 0)
            },
            &mut pixels,
        );
        pixels
    };
    assert!(paint(&osd).iter().all(|&b| b == 0), "closed: transparent");

    osd.pointer(UiEventData::PointerMove, 67.5, 200.0);
    osd.run(700);
    let pixels = paint(&osd);
    let alpha = |x: u32, y: u32| pixels[((y * width + x) * 4 + 3) as usize];
    assert_eq!(alpha(0, 0), 0, "rounded corner");
    assert_eq!(alpha(8, 200), 255, "open panel");
}

#[test]
fn osd_is_idle_once_settled() {
    let mut osd = Osd::new();
    // Open and close it once first.
    osd.eval::<()>("setTimeout(showOsd, 100); undefined");
    osd.run(6000);
    assert!(osd.paints > 0);
    osd.paints = 0;
    osd.run(5000);
    assert_eq!(osd.paints, 0);
    assert!(!osd.page.wants_frame(), "no frame callbacks while hidden");
    assert_eq!(osd.page.next_timer(), None);
}

#[test]
fn osd_opens_at_the_screen_edge_and_closes_when_the_pointer_leaves() {
    let mut osd = Osd::new();
    osd.run(1000);
    osd.pointer(UiEventData::PointerMove, 67.5, 200.0);
    osd.run(3000);
    assert_eq!(osd.panel().x0, 0.0, "stays open under the pointer");
    osd.pointer(UiEventData::PointerMove, 30.0, 200.0);
    osd.run(3000);
    assert_eq!(osd.panel().x0, 0.0);
    osd.pointer(UiEventData::PointerLeave, 30.0, 200.0);
    osd.run(700);
    assert_eq!(osd.panel().x0, 68.0);
}

/// The slider turns `clientY` into a value with `__rect`, and follows the drag through
/// `window` listeners.
#[test]
fn dragging_the_slider_uses_the_transformed_rect() {
    let mut osd = Osd::new();
    osd.pointer(UiEventData::PointerMove, 67.5, 100.0);
    osd.run(700);
    let slider = find(&osd.page, "[role=slider]");
    let rect = transformed_rect(&osd.page.doc.borrow(), slider).unwrap();
    assert_eq!((rect.y0, rect.height()), (16.0, 180.0));

    let x = rect.center().x;
    osd.pointer(UiEventData::PointerDown, x, rect.y0 + 45.0);
    assert!((osd.volume() - 0.75).abs() < 0.01, "{}", osd.volume());
    // The pointer may leave the slider, and even the surface, while dragging.
    osd.pointer(UiEventData::PointerMove, -40.0, rect.y0 + 90.0);
    assert!((osd.volume() - 0.5).abs() < 0.01, "{}", osd.volume());
    osd.pointer(UiEventData::PointerUp, -40.0, rect.y0 + 90.0);
    osd.pointer(UiEventData::PointerMove, x, rect.y0 + 10.0);
    assert!(
        (osd.volume() - 0.5).abs() < 0.01,
        "released: {}",
        osd.volume()
    );
}

#[test]
fn element_style_writes_reach_layout_in_the_same_turn() {
    let osd = Osd::new();
    let slider = js_id(find(&osd.page, "[role=slider]"));
    let heights = osd.eval::<Vec<f64>>(&format!(
        "(() => {{
            const heights = [__rect({slider})[3]];
            __style({slider}, 'height', '100px');
            heights.push(__rect({slider})[3]);
            __style({slider}, 'height', '120px');
            heights.push(__rect({slider})[3]);
            __rmStyle({slider}, 'height');
            heights.push(__rect({slider})[3]);
            return heights;
        }})()"
    ));
    assert_eq!(heights, [180.0, 100.0, 120.0, 180.0]);
}

/// While the panel is pushed past the right edge, its slider is too.
#[test]
fn rects_seen_by_js_include_ancestor_transforms() {
    let osd = Osd::new();
    let slider = js_id(find(&osd.page, "[role=slider]"));
    let rect = osd.eval::<Vec<f64>>(&format!("__rect({slider})"));
    assert_eq!(rect, [68.0 + 18.0, 16.0, 32.0, 180.0]);
}

/// A ripple needs the whole host: the pressed element's rect, an
/// animation frame to start the CSS transition, and timers to fade and remove it.
#[test]
fn a_press_ripples() {
    let mut osd = Osd::new();
    osd.pointer(UiEventData::PointerMove, 67.5, 100.0);
    osd.run(1500);
    let width = |osd: &Osd| {
        let id = query(&osd.page, ".ripple")?;
        let doc = osd.page.doc.borrow();
        Some(doc.get_client_bounding_rect(id).unwrap().width)
    };
    assert_eq!(width(&osd), None);

    let id = find(&osd.page, ".ripples");
    let at = transformed_rect(&osd.page.doc.borrow(), id)
        .unwrap()
        .center();
    osd.pointer(UiEventData::PointerDown, at.x, at.y);
    osd.pointer(UiEventData::PointerUp, at.x, at.y);
    assert_eq!(width(&osd), Some(0.0));
    osd.run(150);
    let growing = width(&osd).unwrap();
    osd.run(500);
    // The diagonal of the 32 px box.
    let full = width(&osd).unwrap();
    assert!(growing > 0.0 && growing < full, "{growing} < {full}");
    assert!((full - 45.25).abs() < 0.1, "{full}");
    osd.run(400);
    assert_eq!(width(&osd), None, "removed after fading");
}

#[test]
fn timers_and_animation_frames_follow_the_host_clock() {
    let mut osd = Osd::new();
    osd.run(6000);
    osd.eval::<()>(
            "globalThis.log = [];
             const start = performance.now();
             const note = (name) => log.push(name + '@' + Math.round(performance.now() - start));
             setTimeout(note, 100, 'timeout');
             clearTimeout(setTimeout(note, 50, 'cleared'));
             let n = 0;
             const every = setInterval(() => { note('tick'); if (++n === 2) clearInterval(every); }, 160);
             requestAnimationFrame((t) => {
                 log.push('frame ' + Math.round(t - start));
                 requestAnimationFrame((t) => log.push('frame ' + Math.round(t - start)));
             });
             const dead = [0];
             requestAnimationFrame(() => cancelAnimationFrame(dead[0]));
             dead[0] = requestAnimationFrame(() => log.push('cancelled'));",
        );
    assert!(osd.page.wants_frame());
    osd.run(1000);
    assert_eq!(
        osd.eval::<Vec<String>>("log"),
        [
            "frame 16",
            "frame 32",
            "timeout@112",
            "tick@160",
            "tick@320"
        ]
    );
    assert!(!osd.page.wants_frame());
    assert_eq!(osd.page.next_timer(), None);
}

/// A search field, typed into the way the Wayland loop does it.
struct Search {
    page: JsPage,
    clock: Rc<Clock>,
}

const FIELD: &str = "input";
const CLEAR: &str = ".clear";

impl Search {
    fn new() -> Self {
        let clock = clock();
        let mut search = Self {
            page: mount(SEARCH_SIZE, "search", None, clock.clone()),
            clock,
        };
        // The field takes focus 50 ms after it opens.
        search.wait(60);
        search
    }

    fn wait(&mut self, ms: u64) {
        let Clock::Manual(now) = &*self.clock else {
            unreachable!()
        };
        now.set(now.get() + Duration::from_millis(ms));
        self.page.run_timers();
        self.page.resolve(self.clock.now());
    }

    fn key(&mut self, mods: Modifiers, keysym: Keysym, utf8: Option<&str>) {
        let event = KeyEvent {
            time: 0,
            raw_code: 0,
            keysym,
            utf8: utf8.map(str::to_owned),
        };
        let key = key_event(&event, KeyState::Pressed, mods);
        self.page
            .handle(UiEvent::new(UiEventData::KeyDown(key), self.clock.now()));
        self.page.resolve(self.clock.now());
    }

    /// A key that produces no text.
    fn press(&mut self, mods: Modifiers, keysym: Keysym) {
        self.key(mods, keysym, None);
    }

    /// Ctrl plus a letter, which xkb turns into a control character.
    fn ctrl(&mut self, letter: char) {
        let text = char::from(letter as u8 & 0x1f).to_string();
        let keysym = Keysym::from_char(letter);
        self.key(Modifiers::CONTROL, keysym, Some(&text));
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let mods = Modifiers::empty();
            self.key(mods, Keysym::from_char(c), Some(&c.to_string()));
        }
    }

    /// One step from the input method.
    fn ime(&mut self, edit: Edit) {
        self.page.apply_ime(&edit, self.clock.now());
        self.page.resolve(self.clock.now());
    }

    fn preedit(&mut self, text: &str) {
        self.ime(preedit(text));
    }

    fn field(&mut self) -> Field {
        self.page.text_field().expect("a focused field")
    }

    fn pointer(&mut self, kind: fn(BlitzPointerEvent) -> UiEventData, x: f64, buttons: bool) {
        let field = self.rect(FIELD);
        let buttons = match buttons {
            true => MouseEventButtons::Primary,
            false => MouseEventButtons::None,
        };
        let at = (field.x0 + x, field.center().y);
        let event = pointer_event(at, MouseEventButton::Main, buttons, Modifiers::empty());
        self.page
            .handle(UiEvent::new(kind(event), self.clock.now()));
        self.page.resolve(self.clock.now());
    }

    fn rect(&self, selector: &str) -> kurbo::Rect {
        transformed_rect(&self.page.doc.borrow(), find(&self.page, selector)).unwrap()
    }

    fn focused(&self) -> bool {
        self.page.doc.borrow().get_focussed_node_id() == Some(find(&self.page, FIELD))
    }

    fn input<T>(&self, read: impl FnOnce(&blitz_dom::node::TextInputData) -> T) -> T {
        let doc = self.page.doc.borrow();
        let node = doc.get_node(find(&self.page, FIELD)).unwrap();
        read(node.element_data().unwrap().text_input_data().unwrap())
    }

    fn text(&self) -> String {
        self.input(|input| input.editor.raw_text().to_owned())
    }

    fn selected(&self) -> Option<String> {
        self.input(|input| input.editor.selected_text().map(str::to_owned))
    }

    /// The names of the results, with the highlighted one marked.
    fn results(&self) -> Vec<String> {
        let doc = self.page.doc.borrow();
        let name = |id: &NodeId| {
            let node = doc.get_node(*id).unwrap();
            let mark = match node.attr("class".into()) {
                Some("row active") => "> ",
                _ => "",
            };
            format!("{mark}{}", node.text_content())
        };
        doc.query_selector_all(".row")
            .unwrap()
            .iter()
            .map(name)
            .collect()
    }
}

const NONE: Modifiers = Modifiers::empty();
const SHIFT: Modifiers = Modifiers::SHIFT;

#[test]
fn typing_in_a_field_filters_the_results() {
    let mut search = Search::new();
    assert!(search.focused());
    assert_eq!(search.results().len(), 9);
    search.type_text("fi");
    assert_eq!(search.results(), ["> Firefox", "Files"]);
    search.type_text("r");
    assert_eq!(search.results(), ["> Firefox"]);
    search.press(NONE, Keysym::BackSpace);
    assert_eq!(search.text(), "fi");
    assert_eq!(search.results(), ["> Firefox", "Files"]);
    search.type_text("zz");
    assert!(search.results().is_empty());
}

#[test]
fn the_caret_moves_and_edits_in_place() {
    let mut search = Search::new();
    search.type_text("fles");
    for _ in 0..3 {
        search.press(NONE, Keysym::Left);
    }
    // Each edit also writes the same value back from JS: the caret must stay put.
    search.type_text("ix");
    assert_eq!(search.text(), "fixles");
    search.press(NONE, Keysym::BackSpace);
    assert_eq!(search.text(), "files");
    search.press(NONE, Keysym::Home);
    search.press(NONE, Keysym::Delete);
    search.press(NONE, Keysym::End);
    search.type_text("!");
    assert_eq!(search.text(), "iles!");
}

#[test]
fn keyboard_selection_is_replaced_by_typing() {
    let mut search = Search::new();
    search.type_text("htop now");
    search.press(SHIFT | Modifiers::CONTROL, Keysym::Left);
    assert_eq!(search.selected().as_deref(), Some("now"));
    search.press(SHIFT, Keysym::Left);
    search.type_text("x");
    assert_eq!(search.text(), "htopx");
    search.ctrl('a');
    assert_eq!(search.selected().as_deref(), Some("htopx"));
    search.press(NONE, Keysym::BackSpace);
    assert_eq!(search.text(), "");
    assert_eq!(search.results().len(), 9);
}

#[test]
fn the_pointer_places_the_caret_and_selects() {
    let mut search = Search::new();
    search.type_text("files");
    search.pointer(UiEventData::PointerMove, 1.0, false);
    let cursor = search.page.doc.borrow().get_cursor();
    assert_eq!(cursor, Some(CursorIcon::Text));
    search.pointer(UiEventData::PointerDown, 1.0, true);
    search.pointer(UiEventData::PointerMove, 200.0, true);
    search.pointer(UiEventData::PointerUp, 200.0, false);
    assert_eq!(search.selected().as_deref(), Some("files"));
    search.wait(1000);
    search.pointer(UiEventData::PointerDown, 1.0, true);
    search.pointer(UiEventData::PointerUp, 1.0, false);
    search.type_text("x");
    assert_eq!(search.text(), "xfiles");
}

/// The fixture prevents these keys: they move the highlight, not focus or the caret.
#[test]
fn prevented_keys_do_not_reach_the_field() {
    let mut search = Search::new();
    search.type_text("fi");
    search.press(NONE, Keysym::Tab);
    assert!(search.focused());
    assert_eq!(search.results(), ["Firefox", "> Files"]);
    search.press(NONE, Keysym::Up);
    assert_eq!(search.results(), ["> Firefox", "Files"]);
    search.type_text("l");
    assert_eq!(search.text(), "fil");
    assert!(!search.page.is_closed());
    search.press(NONE, Keysym::Escape);
    assert!(search.page.is_closed());
}

#[test]
fn js_can_close_the_surface_on_enter() {
    let mut search = Search::new();
    search.type_text("fi");
    search.press(NONE, Keysym::Return);
    assert!(search.page.is_closed());
}

#[test]
fn the_clear_button_empties_the_field_and_keeps_focus() {
    let mut search = Search::new();
    search.type_text("fi");
    click(&mut search.page, CLEAR);
    assert_eq!(search.text(), "");
    assert!(search.focused());
    assert_eq!(search.results().len(), 9);
    search.type_text("h");
    assert_eq!(search.text(), "h");
}

/// Accents typed with Compose or a dead key reach the field once, composed.
#[test]
fn compose_sequences_type_one_character() {
    let mut search = Search::new();
    search.press(NONE, Keysym::Multi_key);
    search.press(NONE, Keysym::apostrophe);
    search.key(NONE, Keysym::e, Some("é"));
    assert_eq!(search.text(), "é");
}

/// Choosing the `calc` action rewrites the query, ready for the expression.
#[test]
fn writing_the_value_moves_the_caret_to_the_end() {
    let mut search = Search::new();
    search.type_text(":ca");
    search.press(NONE, Keysym::Return);
    search.wait(60);
    search.type_text("2");
    assert_eq!(search.text(), ":calc 2");

    search.ctrl('a');
    search.type_text(&"m".repeat(80));
    assert!(search.input(|input| input.scroll_offset) > 0.0);
    click(&mut search.page, CLEAR);
    assert_eq!(search.input(|input| input.scroll_offset), 0.0);
}

/// Filtering empties and refills the list, which re-inserts a removed node.
#[test]
fn filtering_does_not_leak_nodes() {
    let mut search = Search::new();
    let mut cycle = || {
        search.type_text("fizz");
        search.ctrl('a');
        search.press(NONE, Keysym::BackSpace);
        assert_eq!(search.results().len(), 9);
        search.page.host.live_nodes()
    };
    cycle();
    let settled = cycle();
    for _ in 0..10 {
        assert_eq!(cycle(), settled);
    }
}

#[test]
fn a_focused_field_is_idle_while_waiting_for_input() {
    let mut search = Search::new();
    search.wait(2000);
    assert!(!search.page.doc.borrow().is_animating());
    assert_eq!(search.page.next_timer(), None);
    assert!(!search.page.wants_frame());
}

/// A preedit with its caret at the end.
fn preedit(text: &str) -> Edit {
    let mut edit = Edit::default();
    edit.set_preedit(Some(text.into()), text.len() as i32, text.len() as i32);
    edit
}

fn commit(text: &str) -> Edit {
    Edit {
        commit: text.into(),
        ..Edit::default()
    }
}

/// The field takes focus from a JS timer, so focus has to be read, not caught in an event.
#[test]
fn the_input_method_sees_the_field_once_it_has_focus() {
    let mut search = Search::new();
    let field = search.field();
    assert_eq!((field.text.as_str(), field.cursor), ("", 0));
    assert!(!field.composing && !field.password);
    search.page.doc.borrow_mut().clear_focus();
    assert_eq!(search.page.text_field(), None);
}

/// As in a browser, the value includes the preedit, so the results follow it.
#[test]
fn preedit_shows_inline_and_commit_replaces_it() {
    let mut search = Search::new();
    search.type_text("fs");
    search.press(NONE, Keysym::Left);
    search.preedit("i");
    assert_eq!(search.text(), "fis");
    search.preedit("ile");
    assert_eq!(search.text(), "files");
    assert_eq!(search.results(), ["> Files"]);
    // JS wrote the value back, which must not have ended the composition.
    let field = search.field();
    assert!(field.composing);
    assert_eq!((field.text.as_str(), field.cursor), ("fs", 1));
    search.ime(commit("仮"));
    assert_eq!(search.text(), "f仮s");
    let field = search.field();
    assert!(!field.composing);
    assert_eq!((field.text.as_str(), field.cursor), ("f仮s", 4));
    assert!(search.results().is_empty());
}

#[test]
fn one_step_can_commit_and_start_the_next_preedit() {
    let mut search = Search::new();
    search.preedit("ni");
    search.ime(Edit {
        commit: "你".into(),
        ..preedit("h")
    });
    assert_eq!(search.text(), "你h");
    assert_eq!(search.field().text, "你");
    // Losing the surface drops the preedit only.
    search.ime(Edit::default());
    assert_eq!(search.text(), "你");
}

#[test]
fn preedit_replaces_the_selection_and_an_empty_step_does_not() {
    let mut search = Search::new();
    search.type_text("fi");
    search.ctrl('a');
    search.ime(Edit::default());
    assert_eq!(search.selected().as_deref(), Some("fi"));
    search.preedit("x");
    assert_eq!(search.text(), "x");
}

/// Blitz ignores this event, so the host does it and tells JS.
#[test]
fn surrounding_text_is_deleted() {
    let mut search = Search::new();
    search.type_text("fi仮zz");
    search.press(NONE, Keysym::Left);
    assert!(search.results().is_empty());
    search.ime(Edit {
        delete_before: "仮z".len(),
        delete_after: 1,
        ..Edit::default()
    });
    assert_eq!(search.text(), "fi");
    assert_eq!(search.results(), ["> Firefox", "Files"]);
    // Lengths are counted from the preedit's edges, not from the caret inside it.
    search.preedit("abc");
    search.ime(Edit {
        delete_before: 1,
        ..commit("o")
    });
    assert_eq!(search.text(), "fo");
}

#[test]
fn a_click_keeps_the_preedit_as_text() {
    let mut search = Search::new();
    search.preedit("fi");
    search.pointer(UiEventData::PointerDown, 1.0, true);
    search.pointer(UiEventData::PointerUp, 1.0, false);
    let field = search.field();
    assert!(!field.composing);
    assert_eq!((field.text.as_str(), field.cursor), ("fi", 0));

    search.preedit("x");
    click(&mut search.page, CLEAR);
    assert_eq!(search.text(), "");
    assert!(!search.field().composing);
    search.preedit("y");
    assert_eq!(search.text(), "y");
}

#[test]
fn focus_leaving_mid_composition_ends_it() {
    let mut search = Search::new();
    search.preedit("fi");
    search.page.doc.borrow_mut().clear_focus();
    assert_eq!(search.page.text_field(), None);
    assert!(!search.input(|input| input.editor.is_composing()));
    assert_eq!(search.text(), "fi");
}

#[test]
fn the_caret_area_follows_the_text_inside_the_field() {
    let mut search = Search::new();
    let mut area = || {
        // The clear button narrows the field once there is text.
        let bounds = search.rect(FIELD).expand();
        let (x, y, width, height) = search.field().area;
        let origin = (f64::from(x), f64::from(y));
        let area = kurbo::Rect::from_origin_size(origin, (width.into(), height.into()));
        assert!(area.width() > 0.0 && area.height() > 0.0);
        assert_eq!(area.union(bounds), bounds, "{area:?} is outside the field");
        search.preedit(&"m".repeat(10));
        search.ime(commit(&"m".repeat(10)));
        (area, bounds)
    };
    let ((empty, _), (short, _)) = (area(), area());
    assert!(short.x0 > empty.x0 + 50.0);
    for _ in 0..8 {
        area();
    }
    // Text longer than the field scrolls, and the caret stays at its right edge.
    let (long, bounds) = area();
    assert!(search.input(|input| input.scroll_offset) > 0.0);
    assert_eq!(long.x1, bounds.x1);
}

/// Gaps shell authors run into (`docs/sdk.md` → What authors give up). If a Blitz upgrade fails this test, update the list.
#[test]
fn known_blitz_text_input_gaps() {
    let mut search = Search::new();
    search.type_text("ab");
    search.key(Modifiers::ALT, Keysym::z, Some("z"));
    assert_eq!(search.text(), "abz", "Alt shortcuts type their letter");
    search.ctrl('z');
    assert_eq!(search.text(), "abz", "there is no undo");
    search.ctrl('a');
    search.ctrl('x');
    assert_eq!(search.text(), "", "a cut deletes even if copying failed");
}

#[test]
fn the_cursor_is_an_arrow_over_labels_and_a_hand_over_a_button() {
    let mut page = counter();
    let mut hover = |selector| {
        let rect = transformed_rect(&page.doc.borrow(), find(&page, selector)).unwrap();
        let event = pointer_event(
            rect.center().into(),
            MouseEventButton::Main,
            MouseEventButtons::None,
            Modifiers::empty(),
        );
        page.handle(UiEvent::untimed(UiEventData::PointerMove(event)));
        page.doc.borrow().get_cursor()
    };
    assert_eq!(hover(".title"), Some(CursorIcon::Default));
    assert_eq!(hover(".counter"), Some(CursorIcon::Pointer));
}

/// A 100x40 box whose class the animation tests switch.
fn animated_box(css: &str) -> (BaseDocument, NodeId) {
    let mut doc = new_document(400, 100, 1.0, None, None);
    let root = doc.root_node().id;
    let mut m = doc.mutate();
    let html = m.create_element(qual("html"), vec![]);
    let style = m.create_element(qual("style"), vec![]);
    let target = m.create_element(qual("div"), vec![]);
    m.set_attribute(target, attr_qual("class"), "box");
    m.append_children(root, &[html]);
    m.append_children(html, &[style, target]);
    let base = ".box { width: 100px; height: 40px; }";
    let css = m.create_text_node(&format!("{base}\n{css}"));
    m.append_children(style, &[css]);
    drop(m);
    (doc, target)
}

/// CSS `transition` interpolates transform, opacity and height against the
/// frame clock, retargets from the current value, and stops asking for frames.
#[test]
fn css_transitions_follow_the_frame_clock() {
    let (mut doc, id) = animated_box(
        ".box { transform: translateX(100px); opacity: 0;
                    transition: transform 600ms linear, opacity 600ms linear, height 600ms linear; }
             .box.open { transform: translateX(0px); opacity: 1; height: 80px; }",
    );
    let state = |doc: &BaseDocument| {
        let x = doc
            .get_node(id)
            .unwrap()
            .transform()
            .as_deref()
            .map(|t| t.translation().x);
        let opacity: f64 = doc.resolved_style_value(id, "opacity").parse().unwrap();
        let height = doc.get_client_bounding_rect(id).unwrap().height;
        (
            x.unwrap_or(0.0).round(),
            (opacity * 100.0).round(),
            height.round(),
        )
    };
    doc.resolve_frame(at(1000));
    assert_eq!(state(&doc), (100.0, 0.0, 40.0));
    assert!(!doc.is_animating());

    doc.mutate()
        .set_attribute(id, attr_qual("class"), "box open");
    doc.resolve_frame(at(1000));
    assert!(doc.is_animating());
    doc.resolve_frame(at(1300));
    assert_eq!(state(&doc), (50.0, 50.0, 60.0));

    // Closing halfway starts from where it is, not from the open state.
    doc.mutate().set_attribute(id, attr_qual("class"), "box");
    doc.resolve_frame(at(1300));
    assert_eq!(state(&doc), (50.0, 50.0, 60.0));
    doc.resolve_frame(at(2000));
    doc.resolve_frame(at(2016));
    assert_eq!(state(&doc), (100.0, 0.0, 40.0));
    assert!(!doc.is_animating());
}

#[test]
fn css_keyframes_follow_the_frame_clock() {
    let (mut doc, id) = animated_box(
        "@keyframes pulse { from { opacity: 0; } to { opacity: 1; } }
             .box.on { animation: pulse 400ms linear 2 alternate both; }",
    );
    doc.resolve_frame(at(1000));
    doc.mutate().set_attribute(id, attr_qual("class"), "box on");
    doc.resolve_frame(at(1000));
    for (ms, expected) in [
        (1100, 0.25),
        (1300, 0.75),
        (1500, 0.75),
        (1700, 0.25),
        (1900, 0.0),
    ] {
        doc.resolve_frame(at(ms));
        let opacity: f64 = doc.resolved_style_value(id, "opacity").parse().unwrap();
        assert!((opacity - expected).abs() < 0.02, "{ms} ms: {opacity}");
    }
    doc.resolve_frame(at(1916));
    assert!(!doc.is_animating());
}
