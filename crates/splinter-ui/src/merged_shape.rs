//! `<merged-shape>`: an element that fills the merged outline of other elements of its page, and
//! follows them as they move (D-12). What authors see is in `docs/dom-elements-and-gaps.md`.
//!
//! [`MergedShapes::follow`] runs after layout, before each paint. It reads where the members are,
//! with CSS transforms, and only if that changed works out a new [`outline`]. The path is filled
//! through Blitz's custom widget hook, so it is drawn where the element is in the paint order.

use std::cell::RefCell;
use std::rc::Rc;

use anyrender::{PaintScene, RenderContext, Scene as Recording};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId, Widget, node::ComputedStyles};
use kurbo::{Affine, BezPath, Rect, Size};

use crate::js::transforms;
use crate::outline::{Frame, MAX_SHAPES, Scene, Shape, is_flat, outline};

pub const TAG: &str = "merged-shape";

/// How far the outline may be off, in physical pixels.
const TOLERANCE: f64 = 0.1;

/// The page's merged shapes. Costs nothing while there are none.
#[derive(Default)]
pub struct MergedShapes {
    shapes: Vec<MergedShape>,
}

struct MergedShape {
    id: NodeId,
    /// What `path` was made from, and the scale it was made for.
    drawn: Option<(Scene, f64)>,
    /// In logical pixels. Shared with the element's widget.
    path: Rc<RefCell<BezPath>>,
    /// What was last complained about, so that it is logged once and not each frame.
    complaint: Option<String>,
    /// How many outlines were worked out.
    #[cfg(test)]
    outlines: usize,
}

impl MergedShapes {
    /// Follow a new [`TAG`] element, until it is dropped.
    pub fn add(&mut self, id: NodeId) {
        self.shapes.push(MergedShape {
            id,
            drawn: None,
            path: Rc::default(),
            complaint: None,
            #[cfg(test)]
            outlines: 0,
        });
    }

    /// Match the outlines to a document that was just laid out.
    pub fn follow(&mut self, doc: &mut BaseDocument) {
        self.shapes.retain_mut(|shape| {
            let Some(node) = doc.get_node(shape.id) else {
                return false;
            };
            if node.flags.is_in_document() {
                shape.follow(doc);
            }
            true
        });
    }

    #[cfg(test)]
    pub fn outlines(&self) -> usize {
        self.shapes.iter().map(|shape| shape.outlines).sum()
    }
}

impl MergedShape {
    fn follow(&mut self, doc: &mut BaseDocument) {
        // Blitz drops the widget whenever the element leaves the document.
        let element = doc.get_node(self.id).and_then(Node::element_data);
        if element.is_some_and(|element| element.custom_widget_data().is_none()) {
            let path = self.path.clone();
            doc.set_custom_widget(self.id, Box::new(Fill { path }));
        }

        let mut problem = None;
        let scene = read_scene(doc, self.id, &mut problem);
        if problem != self.complaint {
            if let Some(problem) = &problem {
                tracing::warn!("<{TAG}>: {problem}");
            }
            self.complaint = problem;
        }
        let drawn = scene.map(|scene| (scene, doc.viewport().scale_f64()));
        if drawn == self.drawn {
            return;
        }
        *self.path.borrow_mut() = match &drawn {
            Some((scene, scale)) => {
                #[cfg(test)]
                {
                    self.outlines += 1;
                }
                outline(scene, TOLERANCE / scale)
            }
            None => BezPath::new(),
        };
        self.drawn = drawn;
    }
}

/// Fills the outline with the element's `color`.
struct Fill {
    path: Rc<RefCell<BezPath>>,
}

impl Widget for Fill {
    fn paint(
        &mut self,
        _: &mut dyn RenderContext,
        styles: &ComputedStyles,
        _: u32,
        _: u32,
        scale: f64,
    ) -> Recording {
        let mut recording = Recording::new();
        let path = self.path.borrow();
        if !path.is_empty() {
            let color = styles.clone_color().into_srgb_legacy();
            recording.fill(
                peniko::Fill::EvenOdd,
                Affine::scale(scale),
                peniko::Color::new(*color.raw_components()),
                None,
                &*path,
                anyrender::AntiAliasing::Enabled,
            );
        }
        recording
    }
}

fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.attr(name.into())
}

/// One to four lengths in pixels, in the order of CSS shorthands: top, right, bottom, left.
fn sides(value: &str) -> Option<[f64; 4]> {
    let lengths: Vec<f64> = value
        .split_whitespace()
        .map(length)
        .collect::<Option<_>>()?;
    match lengths[..] {
        [all] => Some([all; 4]),
        [y, x] => Some([y, x, y, x]),
        [top, x, bottom] => Some([top, x, bottom, x]),
        [top, right, bottom, left] => Some([top, right, bottom, left]),
        _ => None,
    }
}

fn length(value: &str) -> Option<f64> {
    let value = value.trim();
    let number: f64 = value.strip_suffix("px").unwrap_or(value).parse().ok()?;
    (number.is_finite() && number >= 0.0).then_some(number)
}

/// A node's border box as layout placed it, and the transform from there to the surface.
fn placement(doc: &BaseDocument, id: NodeId) -> Option<(Rect, Affine)> {
    let own = doc.get_client_bounding_rect(id)?;
    let layout = Rect::from_origin_size((own.x, own.y), (own.width, own.height));
    Some((layout, transforms(doc, id)?))
}

/// The element's attributes and members as a scene in its own box. `None` if it isn't shown.
fn read_scene(doc: &BaseDocument, id: NodeId, problem: &mut Option<String>) -> Option<Scene> {
    let node = doc.get_node(id)?;
    let (layout, transform) = placement(doc, id)?;
    if layout.is_zero_area() || is_flat(transform) {
        return None;
    }
    let to_element = Affine::translate(-layout.origin().to_vec2()) * transform.inverse();

    let mut read = |name, parse: fn(&str) -> Option<[f64; 4]>| {
        let value = attr(node, name)?;
        let parsed = parse(value);
        if parsed.is_none() {
            *problem = Some(format!("{name}={value:?} is not a length in pixels"));
        }
        parsed
    };
    let single = |value: &str| length(value).map(|length| [length; 4]);
    let blend = read("blend", single).map_or(0.0, |[blend, ..]| blend);
    let radius = read("frame-radius", single).map_or(0.0, |[radius, ..]| radius);
    let frame = read("frame", sides).map(|sides| Frame { sides, radius });

    let selector = attr(node, "members").unwrap_or_default();
    let members = match doc.query_selector_all(selector) {
        Ok(members) => members,
        Err(_) if selector.trim().is_empty() => Default::default(),
        Err(_) => {
            *problem = Some(format!("members={selector:?} is not a CSS selector"));
            Default::default()
        }
    };
    let mut members: Vec<(NodeId, Shape)> = members
        .into_iter()
        .filter(|&member| member != id)
        .filter_map(|member| Some((member, read_shape(doc, member, to_element)?)))
        // Not only does an invisible shape cost time: one that slid out would pull the frame's
        // edge along for good.
        .filter(|(_, shape)| {
            let bounds = shape.transform.transform_rect_bbox(Rect::new(
                -shape.half.x,
                -shape.half.y,
                shape.half.x,
                shape.half.y,
            ));
            bounds.overlaps(layout.size().to_rect())
        })
        .collect();
    if members.len() > MAX_SHAPES {
        *problem = Some(format!(
            "{} members, but only the first {MAX_SHAPES} are drawn",
            members.len()
        ));
        members.truncate(MAX_SHAPES);
    }

    for i in 0..members.len() {
        let member = doc.get_node(members[i].0);
        let Some(apart) = member.and_then(|member| attr(member, "merge-exclude")) else {
            continue;
        };
        let mut excludes = 0;
        for (j, (other, _)) in members.iter().enumerate() {
            match doc.matches_selector(*other, apart) {
                Ok(matches) => excludes |= u64::from(matches) << j,
                Err(_) => {
                    *problem = Some(format!("merge-exclude={apart:?} is not a CSS selector"));
                    break;
                }
            }
        }
        members[i].1.excludes = excludes;
    }

    Some(Scene {
        size: layout.size(),
        blend,
        frame,
        shapes: members.into_iter().map(|(_, shape)| shape).collect(),
    })
}

/// A member's box and corners. `None` if it has no box, or one squashed flat.
fn read_shape(doc: &BaseDocument, id: NodeId, to_element: Affine) -> Option<Shape> {
    let (layout, transform) = placement(doc, id)?;
    let transform = to_element * transform * Affine::translate(layout.center().to_vec2());
    if layout.is_zero_area() || !transform.is_finite() || is_flat(transform) {
        return None;
    }
    Some(Shape {
        half: layout.size().to_vec2() / 2.0,
        transform,
        radii: border_radii(doc.get_node(id)?, layout.size())?,
        excludes: 0,
    })
}

/// The corners of `border-radius`, in the order it lists them. An elliptical corner counts as
/// round, with its shorter radius.
fn border_radii(node: &Node, size: Size) -> Option<[f64; 4]> {
    let styles = node.primary_styles()?;
    let border = styles.get_border();
    let radius = |corner: &style::values::computed::BorderCornerRadius| {
        let resolve = |length: &style::values::computed::NonNegativeLengthPercentage, of: f64| {
            f64::from(
                length
                    .0
                    .resolve(style::values::computed::Length::new(of as f32))
                    .px(),
            )
        };
        resolve(&corner.0.width, size.width).min(resolve(&corner.0.height, size.height))
    };
    Some([
        radius(&border.border_top_left_radius),
        radius(&border.border_top_right_radius),
        radius(&border.border_bottom_right_radius),
        radius(&border.border_bottom_left_radius),
    ])
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use anyrender::ImageRenderer;
    use blitz_traits::time::Timestamp;

    use super::*;
    use crate::input::Clock;
    use crate::js::{Bundle, JsPage, new_document};

    const SIZE: (u32, u32) = (400, 300);

    /// A page with two panels 10 pixels apart. `el` adds an element with attributes to the page.
    const JS: &str = r#"
        globalThis.el = (name, attrs, parent = root) => {
            const id = __el(name);
            for (const [key, value] of Object.entries(attrs)) __attr(id, key, value);
            __insert(parent, [id], null);
            return id;
        };
        globalThis.frames = 0;
        export function start(ctx) {
            globalThis.root = ctx.root;
            if (ctx.surface === "merged") {
                globalThis.shape = el("merged-shape", { members: ".panel", blend: "32" });
            }
            globalThis.a = el("div", { class: "panel", id: "a" });
            globalThis.b = el("div", { class: "panel", id: "b" });
            el("div", { class: "content" }, a);
        }
        export function dispatch() { return 0; }
        export function runTimers() {}
        export function runFrame() { frames++; }
    "#;
    const CSS: &str = "
        merged-shape { color: rgb(255, 0, 0); }
        .panel { position: absolute; border-radius: 20px; }
        #a { left: 50px; top: 50px; width: 200px; height: 80px; transition: transform 100ms linear; }
        #b { left: 80px; top: 140px; width: 240px; height: 80px; }
        .content { margin: 30px; height: 20px; background: rgb(0, 0, 255); }
    ";

    struct Page(JsPage, f64);

    impl Page {
        fn new(surface: &str, scale: f64) -> Self {
            let bundle = Bundle {
                js: JS.into(),
                css: CSS.into(),
            };
            let size = |side| (f64::from(side) * scale) as u32;
            let doc = new_document(size(SIZE.0), size(SIZE.1), scale as f32, None, None);
            let clock = Rc::new(Clock::Manual(Cell::new(Duration::ZERO)));
            let page = JsPage::new(doc, &bundle, surface, None, clock).expect("mount");
            let page = Self(page, scale);
            page.at(0);
            page
        }

        fn at(&self, ms: u64) {
            let now = Timestamp::from_duration(Duration::from_millis(ms));
            self.0.resolve(now);
        }

        fn js(&self, code: &str) {
            self.0
                .eval::<()>(&format!("{code}; undefined"))
                .expect(code);
        }

        /// The colour at each point, in logical pixels.
        fn paint<const N: usize>(&self, points: [(f64, f64); N]) -> [[u8; 4]; N] {
            let (width, height) = {
                let viewport = self.0.doc.borrow().viewport().clone();
                viewport.window_size
            };
            let mut pixels = Vec::new();
            anyrender_vello_cpu::VelloCpuImageRenderer::new(width, height).render_to_vec(
                |scene| {
                    let mut doc = self.0.doc.borrow_mut();
                    blitz_paint::paint_scene(scene, &mut doc, self.1, width, height, 0, 0)
                },
                &mut pixels,
            );
            points.map(|(x, y)| {
                let (x, y) = ((x * self.1) as usize, (y * self.1) as usize);
                pixels[(y * width as usize + x) * 4..][..4]
                    .try_into()
                    .unwrap()
            })
        }
    }

    const NONE: [u8; 4] = [0; 4];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    /// Between the two panels, in the first one's content, and beside its rounded corner.
    const POINTS: [(f64, f64); 3] = [(165.0, 135.0), (100.0, 90.0), (51.0, 51.0)];

    #[test]
    fn it_fills_the_joined_panels_behind_their_content() {
        for scale in [1.0, 1.5, 2.0] {
            let page = Page::new("merged", scale);
            assert_eq!(page.paint(POINTS), [RED, BLUE, NONE], "scale {scale}");
        }
    }

    #[test]
    fn it_follows_a_css_transition_without_js_and_rests_when_nothing_moves() {
        let page = Page::new("merged", 1.0);
        assert_eq!(page.0.outlines(), 1);

        page.js("__style(a, 'transform', 'translateY(-40px)')");
        for ms in [1000, 1025, 1050, 1075, 1100] {
            page.at(ms);
        }
        // The first frame starts the transition where the panel was.
        assert_eq!(page.0.outlines(), 5);
        assert_eq!(page.paint(POINTS), [NONE, NONE, RED]);
        assert_eq!(page.0.eval::<i32>("frames"), Ok(0));

        // Other changes repaint the page but leave the outline alone.
        for ms in 1101..1120 {
            page.js("__style(b, 'opacity', String(Math.random()))");
            page.at(ms);
        }
        page.js("__style(shape, 'color', 'rgb(0, 0, 255)')");
        page.at(1200);
        assert_eq!(page.paint([(100.0, 20.0)]), [BLUE]);
        assert_eq!(page.0.outlines(), 5);
    }

    #[test]
    fn a_page_without_one_computes_nothing() {
        let page = Page::new("plain", 1.0);
        page.js("__style(a, 'transform', 'translateY(-40px)')");
        for ms in [10, 50, 200] {
            page.at(ms);
        }
        assert_eq!(page.0.outlines(), 0);
        assert!(page.0.doc.borrow().custom_widget_node_ids().is_empty());
    }

    #[test]
    fn members_can_be_squashed_excluded_and_hidden() {
        let page = Page::new("merged", 1.0);
        let between = [POINTS[0]];
        page.js("__attr(a, 'merge-exclude', '#b')");
        page.at(1);
        assert_eq!(page.paint(between), [NONE]);

        // Squashed around its centre, 16 pixels shorter.
        page.js("__style(b, 'transform', 'scale(1, 0.8)')");
        page.at(2);
        let ends = [
            (200.0, 143.0),
            (200.0, 150.0),
            (200.0, 210.0),
            (200.0, 217.0),
        ];
        assert_eq!(page.paint(ends), [NONE, RED, RED, NONE]);

        page.js("__style(b, 'display', 'none')");
        page.at(3);
        assert_eq!(page.paint([(200.0, 180.0)]), [NONE]);
    }

    #[test]
    fn a_frame_fills_the_edges() {
        let page = Page::new("merged", 1.0);
        page.js("__attr(shape, 'frame', '10 20 30px'); __attr(shape, 'frame-radius', '25')");
        page.at(1);
        let points = [
            (0.0, 0.0),
            (200.0, 5.0),
            (15.0, 100.0),
            (390.0, 285.0),
            (350.0, 100.0),
        ];
        assert_eq!(page.paint(points), [RED, RED, RED, RED, NONE]);
    }

    #[test]
    fn it_survives_being_moved_and_goes_away_with_its_node() {
        let page = Page::new("merged", 1.0);
        page.js("__insert(root, [shape], a)");
        page.at(1);
        assert_eq!(page.paint(POINTS), [RED, BLUE, NONE]);
        page.js("__detach(shape)");
        page.at(2);
        assert_eq!(page.paint(POINTS), [NONE, BLUE, NONE]);
        page.js("__insert(root, [shape], a)");
        page.at(3);
        assert_eq!(page.paint(POINTS), [RED, BLUE, NONE]);
        page.js("__remove(shape)");
        page.at(4);
        assert_eq!(page.paint(POINTS), [NONE, BLUE, NONE]);
        assert_eq!(page.0.outlines(), 0, "no longer followed");
    }

    #[test]
    fn a_shape_in_a_moved_box_still_matches_its_members() {
        let page = Page::new("merged", 1.0);
        page.js("__style(shape, 'inset', '20px 0 0 30px')");
        page.js("__style(root, 'transform', 'translate(10px, 5px)')");
        page.at(1);
        let moved = POINTS.map(|(x, y)| (x + 10.0, y + 5.0));
        assert_eq!(page.paint(moved), [RED, BLUE, NONE]);
    }

    #[test]
    fn mistakes_are_reported_once_and_ignored() {
        let page = Page::new("merged", 1.0);
        let complaint = || {
            let shapes = page.0.merged_shapes();
            shapes.shapes[0].complaint.clone().unwrap_or_default()
        };
        assert_eq!(complaint(), "");
        page.js("__attr(shape, 'blend', '2em')");
        page.at(1);
        assert_eq!(complaint(), r#"blend="2em" is not a length in pixels"#);
        assert_eq!(page.paint(POINTS), [NONE, BLUE, NONE]);
        page.js("__attr(shape, 'blend', '32'); __attr(shape, 'members', '..')");
        page.at(2);
        assert_eq!(complaint(), r#"members=".." is not a CSS selector"#);
        page.js("__attr(shape, 'members', '.panel')");
        page.at(3);
        assert_eq!(complaint(), "");
    }

    #[test]
    fn lengths_follow_css_shorthands() {
        assert_eq!(sides("10"), Some([10.0; 4]));
        assert_eq!(sides("10 20px"), Some([10.0, 20.0, 10.0, 20.0]));
        assert_eq!(sides(" 1 2 3 "), Some([1.0, 2.0, 3.0, 2.0]));
        assert_eq!(sides("1 2 3 4"), Some([1.0, 2.0, 3.0, 4.0]));
        for bad in ["", "1 2 3 4 5", "-1", "1em", "NaN", "inf"] {
            assert_eq!(sides(bad), None, "{bad:?}");
        }
    }

    /// Frame times for `metrics/runs/laptop/w2-14-merged-shape/`, without a compositor:
    /// `cargo test --release -p splinter-ui merged_shape::tests::frame_times -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, for release builds"]
    fn frame_times() {
        use std::time::Instant;
        const SHELL: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../metrics/runs/laptop/w2-14-merged-shape/shell/"
        );
        let read = |name| std::fs::read_to_string(format!("{SHELL}{name}")).expect(name);
        let bundle = Bundle {
            js: read("app.js"),
            css: read("app.css"),
        };
        let (width, height) = (1920, 1200);
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(width, height);
        let mut pixels = vec![0; (width * height * 4) as usize];
        for surface in ["merged", "bare", "plain"] {
            let doc = new_document(width, height, 1.0, None, None);
            let time = Rc::new(Clock::Manual(Cell::new(Duration::ZERO)));
            let mut page = JsPage::new(doc, &bundle, surface, None, time.clone()).expect("mount");
            let mut frames: [Vec<f64>; 4] = Default::default();
            for frame in 0..900 {
                let now = Duration::from_micros(frame * 16_667);
                if let Clock::Manual(time) = &*time {
                    time.set(now);
                }
                if page.next_timer().is_some_and(|due| due <= now) {
                    page.run_timers();
                }
                let started = Instant::now();
                let outlines = page.outlines();
                page.resolve(Timestamp::from_duration(now));
                let resolved = started.elapsed();
                // Measured apart, on the same scene.
                let mut outlined = Duration::ZERO;
                if page.outlines() > outlines {
                    let shapes = page.merged_shapes();
                    let (scene, scale) = shapes.shapes[0].drawn.as_ref().expect("a scene");
                    let started = Instant::now();
                    std::hint::black_box(outline(scene, TOLERANCE / scale));
                    outlined = started.elapsed();
                }
                if !page.doc.borrow().is_animating() {
                    continue;
                }
                let started = Instant::now();
                renderer.reset();
                renderer.render(
                    |scene| {
                        let mut doc = page.doc.borrow_mut();
                        blitz_paint::paint_scene(scene, &mut doc, 1.0, width, height, 0, 0)
                    },
                    &mut pixels,
                );
                let painted = started.elapsed();
                for (column, time) in
                    frames
                        .iter_mut()
                        .zip([outlined, resolved, painted, resolved + painted])
                {
                    column.push(time.as_secs_f64() * 1000.0);
                }
            }
            print!("{surface}: {} frames", frames[0].len());
            for (name, column) in ["outline", "resolve", "paint", "frame"]
                .iter()
                .zip(&mut frames)
            {
                column.sort_by(f64::total_cmp);
                let at = |q: f64| column[((column.len() - 1) as f64 * q) as usize];
                print!(", {name} {:.2}/{:.2}/{:.2}", at(0.5), at(0.95), at(1.0));
            }
            println!(" ms p50/p95/max");
        }
    }
}
