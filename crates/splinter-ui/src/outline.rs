//! The outline of rounded boxes that flow into each other, and into a frame around them, as if
//! they were liquid. Pure maths, no document: see [`merged_shape`](crate::merged_shape).
//!
//! The shape is where a signed distance function is negative. Drawing it that way needs the
//! function at every pixel; this walks its zero line instead (adaptive marching squares) and
//! returns a path, so the renderer only has to fill it.
//!
//! The function comes from Caelestia's `blob.frag`, through `svelte-shell/src/lib/blob/shader.ts`.
//! The tests hold a direct port of that shader to compare with. Caelestia
//! (<https://github.com/caelestia-dots/shell>) is GPL-3.0, so this file can't be relicensed.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use kurbo::{Affine, BezPath, Point, Size, Vec2};

/// How many shapes a [`Scene`] can hold: one bit each in [`Shape::excludes`].
pub const MAX_SHAPES: usize = u64::BITS as usize;

/// The largest side of a [`Scene`] that is traced.
const MAX_SIZE: f64 = 16_384.0;

/// The size of the cells the outline is first traced in. A gap or a sliver thinner than this can
/// be missed.
const CELL: f64 = 4.0;

/// How often a segment of the first trace can be halved to follow a tighter curve or a corner.
const REFINE: u32 = 5;

/// A shape that shrinks below this fraction of its size, along any axis, is left out: the maths
/// has no use for a flat one.
const FLAT: f64 = 0.01;

/// A rounded box, possibly squashed, stretched, rotated or skewed.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Half the box's size before the transform.
    pub half: Vec2,
    /// Maps the box, centred on the origin, to its place in the scene.
    pub transform: Affine,
    /// Top left, top right, bottom right, bottom left, before the transform. Each is at most half
    /// the box's shorter side.
    pub radii: [f64; 4],
    /// The shapes this one doesn't blend with, by index. One side of a pair is enough.
    pub excludes: u64,
}

/// A border that fills the scene's edges and leaves a rounded hole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Top, right, bottom, left.
    pub sides: [f64; 4],
    /// Of the hole's corners.
    pub radius: f64,
}

/// What to merge, in a box from the origin to `size`. Nothing is drawn outside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub size: Size,
    /// How far apart shapes start to flow into each other, and the radius of the joint.
    pub blend: f64,
    pub frame: Option<Frame>,
    /// At most [`MAX_SHAPES`].
    pub shapes: Vec<Shape>,
}

/// The outline of the merged shape, within about `tolerance`. Fill it with the even-odd rule.
pub fn outline(scene: &Scene, tolerance: f64) -> BezPath {
    let mut path = BezPath::new();
    // Also false for NaN.
    if !(scene.size.width > 0.0 && scene.size.height > 0.0) {
        return path;
    }
    let size = Size::new(
        scene.size.width.min(MAX_SIZE),
        scene.size.height.min(MAX_SIZE),
    );
    let field = Field::new(scene, size);
    if field.shapes.is_empty() && field.frame.is_none() {
        return path;
    }
    let mut tracer = Tracer::new(&field, size, tolerance);
    tracer.trace();
    for line in tracer.lines() {
        let line = simplify(&clip(line, size));
        for (i, &point) in line.iter().enumerate() {
            match i {
                0 => path.move_to(point),
                _ => path.line_to(point),
            }
        }
        if !line.is_empty() {
            path.close_path();
        }
    }
    path
}

/// 0 at `from`, 1 at `to`, smooth in between. `from` may be the larger one.
fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `hypot` is several times slower, for precision that doesn't matter here.
fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// `min(a, b)`, with a circular arc of radius `k` where both are smaller than `k`.
fn smin(a: f64, b: f64, k: f64) -> f64 {
    a.min(b).max(k) - length((k - a).max(0.0), (k - b).max(0.0))
}

fn smax(a: f64, b: f64, k: f64) -> f64 {
    -smin(-a, -b, k)
}

/// The distance to a rounded box around the origin.
fn rounded_box(p: Vec2, half: Vec2, radius: f64) -> f64 {
    let (x, y) = (p.x.abs() - half.x + radius, p.y.abs() - half.y + radius);
    length(x.max(0.0), y.max(0.0)) + x.max(y).min(0.0) - radius
}

/// A [`Shape`] with everything that doesn't depend on the point worked out.
struct Placed {
    center: Point,
    half: Vec2,
    radii: [f64; 4],
    /// Undoes the transform, without its translation.
    inverse: Affine,
    /// The least the transform stretches anything. Scaling by it keeps the distance from
    /// overshooting.
    stretch: f64,
    /// Half the size of the transformed box's bounding box.
    extent: Vec2,
    /// How close the shape is to the frame along each axis: 0 away from it, 1 touching.
    near: Vec2,
    /// The most [`boost`](Self::boost) returns.
    most: f64,
    /// How far each side of the frame recedes beside this shape, once the shape is inside it.
    sinks: Option<[f64; 4]>,
    excludes: u64,
}

struct PlacedFrame {
    /// Half the scene's size, which is also its centre.
    outer: Vec2,
    center: Point,
    half: Vec2,
    radius: f64,
    blend: f64,
}

type Distances = [f64; MAX_SHAPES];

/// The parts of a scene that can matter in some area.
#[derive(Clone, Copy)]
struct Near {
    /// By index, as in [`Shape::excludes`].
    shapes: u64,
    frame: bool,
}

/// The indices of the bits that are set.
fn bits(mut set: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let index = set.trailing_zeros() as usize;
        set &= set.wrapping_sub(1);
        (index < MAX_SHAPES).then_some(index)
    })
}

/// The signed distance function of a scene: negative inside the merged shape.
struct Field {
    blend: f64,
    shapes: Vec<Placed>,
    frame: Option<PlacedFrame>,
}

impl Field {
    fn new(scene: &Scene, size: Size) -> Self {
        // The formula divides by it.
        let blend = scene.blend.max(0.01);
        let frame = scene.frame.map(|frame| {
            let [top, right, bottom, left] = frame.sides.map(|side| side.max(0.0));
            let half = Vec2::new(
                ((size.width - left - right) / 2.0).max(0.0),
                ((size.height - top - bottom) / 2.0).max(0.0),
            );
            let thinnest = top.min(right).min(bottom).min(left);
            PlacedFrame {
                outer: size.to_vec2() / 2.0,
                center: Point::new(left + half.x, top + half.y),
                half,
                radius: frame.radius.clamp(0.0, half.x.min(half.y)),
                // Not past the thinnest side, so the hole's edge keeps its radius.
                blend: (thinnest - 1.0).max(1.0).min(blend),
            }
        });
        let shapes = scene
            .shapes
            .iter()
            .take(MAX_SHAPES)
            .map(|shape| Placed::new(shape, blend, frame.as_ref()))
            .collect();
        Self {
            blend,
            shapes,
            frame,
        }
    }

    /// Merge the distances to the shapes in `near` and to the frame.
    fn merge(&self, near: u64, distances: &Distances, frame: Option<f64>) -> f64 {
        let k = self.blend;
        let mut merged = 1e10f64;
        for i in bits(near) {
            let a = distances[i];
            merged = merged.min(a);
            if a >= k {
                continue;
            }
            for j in bits(near & !self.shapes[i].excludes & (u64::MAX - 1) << i) {
                let b = distances[j];
                if b < k && self.shapes[j].excludes >> i & 1 == 0 {
                    merged = merged.min(smin(a, b, k));
                }
            }
        }
        match frame {
            Some(frame) => smin(merged, frame, k),
            None => merged,
        }
    }

    /// The function at `p`, from the parts that are `near` it.
    fn at(&self, p: Point, near: Near) -> f64 {
        let mut distances = [0.0; MAX_SHAPES];
        for i in bits(near.shapes) {
            let d = self.shapes[i].distance(p);
            // Further off the boost can't move the outline.
            let close = d.abs() < self.blend;
            distances[i] = if close {
                d * self.shapes[i].boost(p)
            } else {
                d
            };
        }
        let frame = self.frame.as_ref().filter(|_| near.frame).map(|frame| {
            let outer = frame.outer_distance(p);
            let hole = self.sink(frame, p, 0.0) - frame.hole_distance(p);
            // A circular maximum that stays sharp along the outer edge.
            let sharp = outer.max(hole);
            sharp
                + (smax(outer, hole, frame.blend) - sharp)
                    * smoothstep(0.0, frame.blend * 0.5, -outer)
        });
        self.merge(near.shapes, &distances, frame)
    }

    /// Bounds on the function within `r` of `p`, and the parts of `near` that matter there. Every
    /// step of it either rises with its inputs or changes no faster than the distance moved, so
    /// bounds carry through.
    fn bounds(&self, p: Point, r: f64, mut near: Near) -> (f64, f64, Near) {
        let (mut low, mut high) = ([0.0; MAX_SHAPES], [0.0; MAX_SHAPES]);
        for i in bits(near.shapes) {
            let shape = &self.shapes[i];
            let d = shape.distance(p);
            // What is further off than `blend` neither covers a point nor bends the outline.
            if d - r >= self.blend {
                near.shapes &= !(1 << i);
                continue;
            }
            let scale = |d: f64, grow: bool| if (d > 0.0) == grow { d * shape.most } else { d };
            low[i] = scale(d - r, false);
            high[i] = scale(d + r, true);
        }
        let frame = self.frame.as_ref().filter(|_| near.frame).map(|frame| {
            let (outer, hole) = (frame.outer_distance(p), frame.hole_distance(p));
            (
                (outer - r).max(self.sink(frame, p, -r) - hole - r),
                smax(outer + r, self.sink(frame, p, r) - hole + r, frame.blend),
            )
        });
        let frame = frame.filter(|(low, _)| *low < self.blend);
        near.frame = frame.is_some();
        (
            self.merge(near.shapes, &low, frame.map(|f| f.0)),
            self.merge(near.shapes, &high, frame.map(|f| f.1)),
            near,
        )
    }

    /// How far the hole's edge recedes at `p`, so that a shape sliding away into the frame takes
    /// the edge along. With `slack`, the most it can be within that distance; negative, the least.
    fn sink(&self, frame: &PlacedFrame, p: Point, slack: f64) -> f64 {
        let k = self.blend;
        let mut deepest = 0.0f64;
        for shape in &self.shapes {
            let Some([top, right, bottom, left]) = shape.sinks else {
                continue;
            };
            let beside = |distance: f64, extent: f64| {
                smoothstep(2.0 * k, 0.0, (distance.abs() - extent - slack).max(0.0))
            };
            // 1 in the frame, fading to 0 at `k` into the hole.
            let zone = |depth: f64| smoothstep(k, 0.0, depth - slack);
            let (low, high) = (frame.center - frame.half, frame.center + frame.half);
            let horizontal = beside(p.x - shape.center.x, shape.extent.x);
            let vertical = beside(p.y - shape.center.y, shape.extent.y);
            deepest = deepest
                .max(top * horizontal * zone(p.y - low.y))
                .max(bottom * horizontal * zone(high.y - p.y))
                .max(left * vertical * zone(p.x - low.x))
                .max(right * vertical * zone(high.x - p.x));
        }
        deepest
    }
}

/// How much more steeply the distance to a shape rises towards a frame it touches. It narrows the
/// joint there.
const BOOST: f64 = 3.0;

impl Placed {
    fn new(shape: &Shape, blend: f64, frame: Option<&PlacedFrame>) -> Self {
        let [a, b, c, d, x, y] = shape.transform.as_coeffs();
        let half = shape.half;
        let extent = Vec2::new(
            a.abs() * half.x + c.abs() * half.y,
            b.abs() * half.x + d.abs() * half.y,
        );
        let largest = half.x.min(half.y);
        let mut placed = Self {
            center: Point::new(x, y),
            half,
            radii: shape.radii.map(|radius| radius.clamp(0.0, largest)),
            inverse: Affine::new([a, b, c, d, 0.0, 0.0]).inverse(),
            stretch: least_stretch(shape.transform),
            extent,
            near: Vec2::ZERO,
            most: 1.0,
            sinks: None,
            excludes: shape.excludes,
        };
        let Some(frame) = frame else { return placed };
        let (low, high) = (frame.center - frame.half, frame.center + frame.half);
        let (first, last) = (placed.center - extent, placed.center + extent);
        let near = |to_low: f64, to_high: f64| {
            1.0 - smoothstep(0.0, blend, to_low).min(smoothstep(0.0, blend, to_high))
        };
        placed.near = Vec2::new(
            near(last.x - low.x, high.x - first.x),
            near(last.y - low.y, high.y - first.y),
        );
        placed.most = 1.0 + BOOST * placed.near.hypot();
        // Two parallel edges this far apart meet, so the edge starts to recede only after that.
        let overlap = blend * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
        let sink = |depth: f64, side: f64| (depth - overlap).clamp(0.0, side.max(0.0));
        let sinks = [
            sink(low.y - last.y, low.y),
            sink(first.x - high.x, 2.0 * frame.outer.x - high.x),
            sink(first.y - high.y, 2.0 * frame.outer.y - high.y),
            sink(low.x - last.x, low.x),
        ];
        placed.sinks = sinks.iter().any(|&sink| sink > 0.0).then_some(sinks);
        placed
    }

    /// The distance to the shape's edge, or less.
    fn distance(&self, p: Point) -> f64 {
        let p = (self.inverse * (p - self.center).to_point()).to_vec2();
        let [top_left, top_right, bottom_right, bottom_left] = self.radii;
        let radius = match (p.x > 0.0, p.y > 0.0) {
            (true, true) => bottom_right,
            (true, false) => top_right,
            (false, true) => bottom_left,
            (false, false) => top_left,
        };
        rounded_box(p, self.half, radius) * self.stretch
    }

    /// What to scale the distance by, from 1 up.
    fn boost(&self, p: Point) -> f64 {
        if self.near == Vec2::ZERO {
            return 1.0;
        }
        let from_center = p - self.center;
        let q = Vec2::new(
            from_center.x.abs() - self.extent.x,
            from_center.y.abs() - self.extent.y,
        );
        // Beside a corner the weights follow the direction to it, elsewhere the nearer face.
        let corner = Vec2::new(q.x.max(0.0), q.y.max(0.0));
        let distance = length(corner.x, corner.y);
        let direction = corner / distance.max(0.001);
        let face_y = smoothstep(-4.0, 4.0, q.y - q.x);
        let face = Vec2::new(1.0 - face_y, face_y);
        let weight = face.lerp(direction, smoothstep(0.0, 2.0, distance));
        1.0 + BOOST * self.near.dot(weight)
    }
}

impl PlacedFrame {
    /// The extra pixel keeps the scene's own edge filled.
    fn outer_distance(&self, p: Point) -> f64 {
        rounded_box(p.to_vec2() - self.outer, self.outer, 0.0) - 1.0
    }

    fn hole_distance(&self, p: Point) -> f64 {
        rounded_box(p - self.center, self.half, self.radius)
    }
}

/// The least an affine map stretches a vector: its smaller singular value.
fn least_stretch(transform: Affine) -> f64 {
    let [a, b, c, d, ..] = transform.as_coeffs();
    let sum = (a * a + b * b + c * c + d * d) / 2.0;
    let det = a * d - b * c;
    (sum - (sum * sum - det * det).max(0.0).sqrt())
        .max(0.0)
        .sqrt()
}

/// Whether a transform squashes a shape too much to merge it.
pub fn is_flat(transform: Affine) -> bool {
    let least = least_stretch(transform);
    least.is_nan() || least < FLAT
}

/// Hashes the small integers that number grid points and edges.
#[derive(Default)]
struct IndexHasher(u64);

impl Hasher for IndexHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("only u32 keys")
    }
    fn write_u32(&mut self, index: u32) {
        // The map takes its bucket from the low bits and a tag from the high ones.
        self.0 = u64::from(index)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(32);
    }
}

type IndexMap<T> = HashMap<u32, T, BuildHasherDefault<IndexHasher>>;

/// Marching squares over a grid that reaches one cell past the scene. Out there the function
/// keeps the value it has at the scene's edge, and the outermost points count as outside, so every
/// line closes. [`clip`] cuts that part off.
struct Tracer<'a> {
    field: &'a Field,
    size: Size,
    tolerance: f64,
    /// Cells per row and column. There is one more point than cells.
    columns: u32,
    rows: u32,
    samples: IndexMap<f64>,
    /// Where the outline crosses a grid edge.
    crossings: IndexMap<Point>,
    /// Pairs of crossed edges, in the order found, with what is near them.
    segments: Vec<(u32, (u32, Option<Near>))>,
}

#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl<'a> Tracer<'a> {
    fn new(field: &'a Field, size: Size, tolerance: f64) -> Self {
        Self {
            field,
            size,
            tolerance,
            columns: (size.width / CELL).ceil() as u32 + 2,
            rows: (size.height / CELL).ceil() as u32 + 2,
            samples: IndexMap::default(),
            crossings: IndexMap::default(),
            segments: Vec::new(),
        }
    }

    fn trace(&mut self) {
        let all = Near {
            shapes: (0..self.field.shapes.len()).fold(0, |set, i| set | 1 << i),
            frame: true,
        };
        let size = self.columns.max(self.rows).next_power_of_two();
        self.block(0, 0, size, Some(all));
    }

    /// Trace a square of `size` cells, skipping it if the outline can't pass through. `near` is
    /// `None` once the square is known to be filled.
    fn block(&mut self, i: u32, j: u32, size: u32, mut near: Option<Near>) {
        if i >= self.columns || j >= self.rows {
            return;
        }
        if size == 1 {
            return self.cell(i, j, near);
        }
        let half = size / 2;
        if let Some(outer) = near {
            let radius = f64::from(half) * CELL * std::f64::consts::SQRT_2;
            let center = self.clamped(self.point(i + half, j + half));
            let (low, high, inner) = self.field.bounds(center, radius, outer);
            if low > 0.0 {
                return;
            }
            near = (high >= 0.0).then_some(inner);
        }
        // The outermost points are outside, whatever the function says.
        let at_edge = i == 0 || j == 0 || i + size >= self.columns || j + size >= self.rows;
        if near.is_none() && !at_edge {
            return;
        }
        for (x, y) in [(0, 0), (half, 0), (0, half), (half, half)] {
            self.block(i + x, j + y, half, near);
        }
    }

    fn cell(&mut self, i: u32, j: u32, near: Option<Near>) {
        use Side::{Bottom, Left, Right, Top};
        let outside = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
            .map(|(i, j)| self.sample(i, j, near) > 0.0)
            .into_iter()
            .rev()
            .fold(0, |bits, outside| bits << 1 | u8::from(outside));
        let segments: &[(Side, Side)] = match outside {
            1 => &[(Top, Left)],
            2 => &[(Right, Top)],
            3 => &[(Right, Left)],
            4 => &[(Bottom, Right)],
            5 => &[(Top, Left), (Bottom, Right)],
            6 => &[(Bottom, Top)],
            7 => &[(Bottom, Left)],
            8 => &[(Left, Bottom)],
            9 => &[(Top, Bottom)],
            10 => &[(Right, Top), (Left, Bottom)],
            11 => &[(Right, Bottom)],
            12 => &[(Left, Right)],
            13 => &[(Top, Right)],
            14 => &[(Left, Top)],
            _ => &[],
        };
        for &(from, to) in segments {
            let mut edge = |side| match side {
                Top => self.crossing(i, j, false, near),
                Bottom => self.crossing(i, j + 1, false, near),
                Left => self.crossing(i, j, true, near),
                Right => self.crossing(i + 1, j, true, near),
            };
            let segment = (edge(from), edge(to));
            self.segments.push((segment.0, (segment.1, near)));
        }
    }

    fn point(&self, i: u32, j: u32) -> Point {
        Point::new((f64::from(i) - 1.0) * CELL, (f64::from(j) - 1.0) * CELL)
    }

    fn clamped(&self, p: Point) -> Point {
        Point::new(
            p.x.clamp(0.0, self.size.width),
            p.y.clamp(0.0, self.size.height),
        )
    }

    fn is_outermost(&self, i: u32, j: u32) -> bool {
        i == 0 || j == 0 || i == self.columns || j == self.rows
    }

    fn index(&self, i: u32, j: u32) -> u32 {
        j * (self.columns + 1) + i
    }

    fn sample(&mut self, i: u32, j: u32, near: Option<Near>) -> f64 {
        if self.is_outermost(i, j) {
            return 1.0;
        }
        let Some(near) = near else { return -1.0 };
        let (index, p) = (self.index(i, j), self.clamped(self.point(i, j)));
        let field = self.field;
        *self
            .samples
            .entry(index)
            .or_insert_with(|| field.at(p, near))
    }

    /// The number of the edge that starts at a point and goes down or right. The outline is known
    /// to cross it.
    fn crossing(&mut self, i: u32, j: u32, down: bool, near: Option<Near>) -> u32 {
        let edge = 2 * self.index(i, j) + u32::from(down);
        if self.crossings.contains_key(&edge) {
            return edge;
        }
        let (i2, j2) = if down { (i, j + 1) } else { (i + 1, j) };
        let (mut a, mut b) = (self.point(i, j), self.point(i2, j2));
        let (mut at_a, mut at_b) = (self.sample(i, j, near), self.sample(i2, j2, near));
        let mut p = a.lerp(b, at_a / (at_a - at_b));
        if let Some(near) = near
            && !self.is_outermost(i, j)
            && !self.is_outermost(i2, j2)
        {
            // The function bends between the points, so close in on the crossing.
            for _ in 0..4 {
                let at_p = self.field.at(self.clamped(p), near);
                if at_p.abs() < self.tolerance / 4.0 {
                    break;
                }
                if (at_p > 0.0) == (at_a > 0.0) {
                    (a, at_a) = (p, at_p);
                } else {
                    (b, at_b) = (p, at_p);
                }
                p = a.lerp(b, at_a / (at_a - at_b));
            }
        }
        self.crossings.insert(edge, p);
        edge
    }

    /// The closed lines the segments form.
    fn lines(&self) -> Vec<Vec<Point>> {
        let mut next: IndexMap<(u32, Option<Near>)> = self.segments.iter().copied().collect();
        let mut lines = Vec::new();
        let mut traced = Vec::new();
        for &(start, _) in &self.segments {
            traced.clear();
            let mut from = start;
            while let Some((to, near)) = next.remove(&from) {
                traced.push((self.crossings[&from], near));
                from = to;
            }
            let count = traced.len();
            let mut line = Vec::new();
            for (i, &(a, near)) in traced.iter().enumerate() {
                line.push(a);
                let b = traced[(i + 1) % count].0;
                let (before, after) =
                    (traced[(i + count - 1) % count].0, traced[(i + 2) % count].0);
                // Most of an outline is straight.
                let straight = is_on_line(a, before, b) && is_on_line(b, a, after);
                if let Some(near) = near.filter(|_| !straight) {
                    self.refine(a, b, near, REFINE, &mut line);
                }
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        lines
    }

    /// Add points between `a` and `b` until the line follows the outline.
    fn refine(&self, a: Point, b: Point, near: Near, depth: u32, line: &mut Vec<Point>) {
        let middle = a.midpoint(b);
        if depth == 0 || self.clamped(middle) != middle {
            return;
        }
        let value = self.field.at(middle, near);
        if value.abs() < 1e-3 {
            return;
        }
        const STEP: f64 = 0.01;
        let slope = |step: Vec2| {
            (self.field.at(middle + step, near) - self.field.at(middle - step, near)) / (2.0 * STEP)
        };
        let gradient = Vec2::new(slope(Vec2::new(STEP, 0.0)), slope(Vec2::new(0.0, STEP)));
        let offset = gradient * (-value / gradient.hypot2());
        let distance = offset.hypot();
        // Not a number or far off where the function has a crease: keep the line as it is.
        if !(distance > self.tolerance && distance < a.distance(b)) {
            return;
        }
        let middle = middle + offset;
        self.refine(a, middle, near, depth - 1, line);
        line.push(middle);
        self.refine(middle, b, near, depth - 1, line);
    }
}

/// Cut a closed line off at the scene's edges (Sutherland-Hodgman).
fn clip(line: Vec<Point>, size: Size) -> Vec<Point> {
    let bounds = size.to_rect();
    if line
        .iter()
        .all(|&p| (bounds.x0..=bounds.x1).contains(&p.x) && (bounds.y0..=bounds.y1).contains(&p.y))
    {
        return line;
    }
    // How far inside each edge a point is.
    let edges: [&dyn Fn(Point) -> f64; 4] = [&|p| p.x, &|p| p.y, &|p| size.width - p.x, &|p| {
        size.height - p.y
    }];
    edges.iter().fold(line, |line, inside| {
        let mut kept = Vec::with_capacity(line.len());
        let Some(&(mut a)) = line.last() else {
            return kept;
        };
        for b in line {
            let (at_a, at_b) = (inside(a), inside(b));
            if (at_a < 0.0) != (at_b < 0.0) {
                kept.push(a.lerp(b, at_a / (at_a - at_b)));
            }
            if at_b >= 0.0 {
                kept.push(b);
            }
            a = b;
        }
        kept
    })
}

/// Whether `p` can be left out between `a` and `b`.
fn is_on_line(p: Point, a: Point, b: Point) -> bool {
    let along = b - a;
    along.cross(p - a).abs() <= 1e-3 * along.hypot() && along.dot(p - a) >= 0.0
}

/// Drop the points along straight stretches.
fn simplify(line: &[Point]) -> Vec<Point> {
    let mut kept: Vec<Point> = Vec::with_capacity(line.len() / 4);
    for (i, &p) in line.iter().enumerate() {
        let next = line[(i + 1) % line.len()];
        let previous = kept.last().copied().unwrap_or(line[line.len() - 1]);
        if !is_on_line(p, previous, next) {
            kept.push(p);
        }
    }
    // Nothing is left of a line that is flat against an edge.
    if kept.len() < 3 { Vec::new() } else { kept }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{PathEl, Shape as _};

    const TOLERANCE: f64 = 0.1;

    fn shape(x: f64, y: f64, width: f64, height: f64, radii: [f64; 4]) -> Shape {
        let half = Vec2::new(width / 2.0, height / 2.0);
        Shape {
            half,
            transform: Affine::translate(Vec2::new(x, y) + half),
            radii,
            excludes: 0,
        }
    }

    fn deformed(mut shape: Shape, by: Affine) -> Shape {
        shape.transform *= by;
        shape
    }

    fn scene(frame: Option<Frame>, shapes: Vec<Shape>) -> Scene {
        Scene {
            size: Size::new(640.0, 400.0),
            blend: 32.0,
            frame,
            shapes,
        }
    }

    const FRAME: Option<Frame> = Some(Frame {
        sides: [10.0, 10.0, 10.0, 48.0],
        radius: 25.0,
    });

    /// `main()` of `svelte-shell/src/lib/blob/shader.ts` up to `mergedSdf`, line by line and with
    /// its names, so that it can be checked against the original.
    fn shader(scene: &Scene, pixel: Point) -> f64 {
        let length = |x: f64, y: f64| (x * x + y * y).sqrt();
        let mix = |a: f64, b: f64, t: f64| a * (1.0 - t) + b * t;
        let sd_box = |p: Point, c: Point, half: Vec2, r: f64| {
            let d = (
                (p.x - c.x).abs() - half.x + r,
                (p.y - c.y).abs() - half.y + r,
            );
            length(d.0.max(0.0), d.1.max(0.0)) + d.0.max(d.1).min(0.0) - r
        };
        let smin =
            |a: f64, b: f64, k: f64| k.max(a.min(b)) - length((k - a).max(0.0), (k - b).max(0.0));
        let smooth_factor = scene.blend;
        let (w, h) = (scene.size.width, scene.size.height);
        let inverted = scene.frame.map(|f| {
            let [top, right, bottom, left] = f.sides;
            let half = Vec2::new((w - left - right) / 2.0, (h - top - bottom) / 2.0);
            (Point::new(left + half.x, top + half.y), half, f.radius)
        });

        let mut d_arr = Vec::new();
        for s in &scene.shapes {
            let [a, b, c, d, cx, cy] = s.transform.as_coeffs();
            let center = Point::new(cx, cy);
            let sh = Vec2::new(
                a.abs() * s.half.x + c.abs() * s.half.y,
                b.abs() * s.half.x + d.abs() * s.half.y,
            );
            let extent = sh + Vec2::new(smooth_factor * 1.5, smooth_factor * 1.5);
            let from = pixel - center;
            if from.x.abs() > extent.x || from.y.abs() > extent.y {
                d_arr.push(1e10);
                continue;
            }
            let det = a * d - b * c;
            let p = Point::new(
                (d * from.x - c * from.y) / det,
                (a * from.y - b * from.x) / det,
            );
            let r = s.radii[match (p.x > 0.0, p.y > 0.0) {
                (false, false) => 0,
                (true, false) => 1,
                (true, true) => 2,
                (false, true) => 3,
            }];
            let sum = a * a + b * b + c * c + d * d;
            let min_eig = ((sum - (sum * sum - 4.0 * det * det).sqrt()) / 2.0).sqrt();
            let mut dist = sd_box(p, Point::ZERO, s.half, r) * min_eig;
            if let Some((inner, half, _)) = inverted {
                let step = |x: f64| smoothstep(0.0, smooth_factor, x);
                let dist_y0 = (center.y + sh.y) - (inner.y - half.y);
                let dist_y1 = (inner.y + half.y) - (center.y - sh.y);
                let dist_x0 = (center.x + sh.x) - (inner.x - half.x);
                let dist_x1 = (inner.x + half.x) - (center.x - sh.x);
                let y_prox = 1.0 - step(dist_y0).min(step(dist_y1));
                let x_prox = 1.0 - step(dist_x0).min(step(dist_x1));
                let q = (from.x.abs() - sh.x, from.y.abs() - sh.y);
                let qp = (q.0.max(0.0), q.1.max(0.0));
                let corner_len = length(qp.0, qp.1);
                let grad_x = qp.0 / corner_len.max(0.001);
                let grad_y = qp.1 / corner_len.max(0.001);
                let face_y = smoothstep(-4.0, 4.0, q.1 - q.0);
                let face_x = 1.0 - face_y;
                let t = smoothstep(0.0, 2.0, corner_len);
                let x_weight = mix(face_x, grad_x, t);
                let y_weight = mix(face_y, grad_y, t);
                dist *= 1.0 + (x_prox * x_weight + y_prox * y_weight) * 3.0;
            }
            d_arr.push(dist);
        }

        let mut merged = d_arr.iter().copied().fold(1e10, f64::min);
        for i in 0..d_arr.len() {
            for j in i + 1..d_arr.len() {
                let excluded = scene.shapes[i].excludes & 1 << j != 0;
                if !excluded && d_arr[i].max(d_arr[j]) < smooth_factor {
                    merged = merged.min(smin(d_arr[i], d_arr[j], smooth_factor));
                }
            }
        }
        let Some((inner, half, radius)) = inverted else {
            return merged;
        };
        let middle = Point::new(w / 2.0, h / 2.0);
        let d_outer = sd_box(pixel, middle, middle.to_vec2(), 0.0) - 1.0;
        let mut d_inner = sd_box(pixel, inner, half, radius);
        let (inner_top, inner_bot) = (inner.y - half.y, inner.y + half.y);
        let (inner_left, inner_right) = (inner.x - half.x, inner.x + half.x);
        let mut sink_value = 0.0f64;
        for s in &scene.shapes {
            let [a, b, c, d, x, y] = s.transform.as_coeffs();
            let sh = Vec2::new(
                a.abs() * s.half.x + c.abs() * s.half.y,
                b.abs() * s.half.x + d.abs() * s.half.y,
            );
            let pre_off = smooth_factor * (2.0 - 2f64.sqrt()) * 0.5;
            let top_pen = (inner_top - (y + sh.y) - pre_off).clamp(0.0, inner_top);
            let bot_pen = ((y - sh.y) - inner_bot - pre_off).clamp(0.0, h - inner_bot);
            let left_pen = (inner_left - (x + sh.x) - pre_off).clamp(0.0, inner_left);
            let right_pen = ((x - sh.x) - inner_right - pre_off).clamp(0.0, w - inner_right);
            let h_lat = ((pixel.x - x).abs() - sh.x).max(0.0);
            let v_lat = ((pixel.y - y).abs() - sh.y).max(0.0);
            let top_zone = 1.0 - smoothstep(inner_top, inner_top + smooth_factor, pixel.y);
            let bot_zone = smoothstep(inner_bot - smooth_factor, inner_bot, pixel.y);
            let left_zone = 1.0 - smoothstep(inner_left, inner_left + smooth_factor, pixel.x);
            let right_zone = smoothstep(inner_right - smooth_factor, inner_right, pixel.x);
            let s = smooth_factor * 2.0;
            let sink = (top_pen * smoothstep(s, 0.0, h_lat) * top_zone)
                .max(bot_pen * smoothstep(s, 0.0, h_lat) * bot_zone)
                .max(left_pen * smoothstep(s, 0.0, v_lat) * left_zone)
                .max(right_pen * smoothstep(s, 0.0, v_lat) * right_zone);
            sink_value = sink_value.max(sink);
        }
        d_inner -= sink_value;
        let min_thick = inner_top
            .min(h - inner_bot)
            .min(inner_left)
            .min(w - inner_right);
        let k_frame = smooth_factor.min(min_thick - 1.0).clamp(1.0, smooth_factor);
        let (a, b, k) = (d_outer, -d_inner, k_frame);
        let sm = (-k).min(a.max(b)) + length((a + k).max(0.0), (b + k).max(0.0));
        let d_frame = a.max(b) + (sm - a.max(b)) * smoothstep(0.0, k * 0.5, -a);
        smin(merged, d_frame, smooth_factor)
    }

    /// Where a horizontal line crosses the path, from left to right.
    fn row(path: &BezPath, y: f64) -> Vec<f64> {
        let mut crossings: Vec<f64> = path
            .segments()
            .filter_map(|segment| {
                let (a, b) = (segment.start(), segment.end());
                ((a.y <= y) != (b.y <= y)).then(|| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x))
            })
            .collect();
        crossings.sort_by(f64::total_cmp);
        crossings
    }

    use kurbo::{ParamCurve, Rect};

    /// Compare the filled outline with the shader at every pixel, and its points with the zero
    /// line. Pixels within a fifth of a pixel of the edge may fall on either side, and slivers
    /// thinner than a cell may be missed. So may a few pixels at the tip of a narrow crevice.
    fn check(name: &str, scene: &Scene) -> BezPath {
        let path = outline(scene, TOLERANCE);
        let distance = |p: Point| {
            let value = shader(scene, p);
            let slope = |x, y| {
                let step = Vec2::new(x, y);
                (shader(scene, p + step) - shader(scene, p - step)) / 0.02
            };
            value / slope(0.01, 0.0).hypot(slope(0.0, 0.01)).max(0.01)
        };
        let sliver = |p: Point| {
            let inside = shader(scene, p) < 0.0;
            // How far the same side goes on from `p`, up to a cell.
            let run = |x: f64, y: f64| {
                let steps = (1..=8).map(|n| f64::from(n) * CELL / 8.0);
                steps
                    .take_while(|&s| (shader(scene, p + Vec2::new(x, y) * s) < 0.0) == inside)
                    .last()
                    .unwrap_or(0.0)
            };
            let across = |x: f64, y: f64| run(x, y) + run(-x, -y) < CELL;
            across(1.0, 0.0) || across(0.0, 1.0) || across(0.7, 0.7) || across(0.7, -0.7)
        };
        let mut wrong = Vec::new();
        for y in 0..scene.size.height as u32 {
            let y = f64::from(y) + 0.5;
            let crossings = row(&path, y);
            for x in 0..scene.size.width as u32 {
                let p = Point::new(f64::from(x) + 0.5, y);
                let filled = crossings.partition_point(|&at| at < p.x) % 2 == 1;
                if filled != (shader(scene, p) < 0.0) && distance(p).abs() > 0.2 && !sliver(p) {
                    wrong.push((p, distance(p)));
                }
            }
        }
        assert!(
            wrong.len() <= 4,
            "{name}: {} pixels differ, first {:?}\n{scene:?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
        path
    }

    #[test]
    fn two_shapes_flow_into_each_other() {
        let shapes = vec![
            shape(100.0, 100.0, 200.0, 80.0, [20.0; 4]),
            shape(180.0, 190.0, 240.0, 120.0, [20.0; 4]),
        ];
        let path = check("joined", &scene(None, shapes.clone()));
        // The 10 pixels between them are bridged.
        assert!(path.winding(Point::new(240.0, 185.0)) != 0);

        let apart = Scene {
            blend: 0.0,
            ..scene(None, shapes)
        };
        let path = outline(&apart, TOLERANCE);
        assert_eq!(path.winding(Point::new(240.0, 185.0)), 0);
    }

    #[test]
    fn shapes_flow_into_the_frame() {
        let panels = |lift: f64| {
            vec![
                shape(200.0, lift - 60.0, 220.0, 120.0, [0.0, 0.0, 28.0, 28.0]),
                shape(560.0 + lift, 120.0, 70.0, 160.0, [28.0, 0.0, 0.0, 28.0]),
                shape(50.0, 330.0, 90.0, 60.0, [4.0, 30.0, 12.0, 0.0]),
            ]
        };
        for lift in [0.0, 13.0, 40.0, 75.0] {
            check("frame", &scene(FRAME, panels(lift)));
        }
        // The frame alone, with its outer corners filled and its hole empty.
        let path = check("empty frame", &scene(FRAME, Vec::new()));
        assert_eq!(path.bounding_box(), Rect::new(0.0, 0.0, 640.0, 400.0));
        assert!(path.winding(Point::new(0.1, 0.1)) != 0);
        assert_eq!(path.winding(Point::new(320.0, 200.0)), 0);
        // Straight stretches are single lines: 4 outside, the rest in the hole's corners.
        assert!(path.elements().len() < 80, "{}", path.elements().len());
    }

    #[test]
    fn a_shape_sliding_into_the_frame_takes_its_edge_along() {
        let thick = Some(Frame {
            sides: [60.0, 50.0, 40.0, 70.0],
            radius: 25.0,
        });
        for depth in [0.0, 12.0, 30.0, 55.0, 90.0] {
            let shapes = vec![
                shape(200.0, 60.0 - 100.0 - depth, 180.0, 100.0, [20.0; 4]),
                shape(70.0 - 80.0 - depth, 150.0, 80.0, 90.0, [20.0; 4]),
                shape(590.0 + depth, 100.0, 80.0, 90.0, [20.0; 4]),
                shape(300.0, 360.0 + depth, 80.0, 90.0, [20.0; 4]),
            ];
            check("sink", &scene(thick, shapes));
        }
    }

    #[test]
    fn excluded_pairs_overlap_without_flowing() {
        let mut shapes = vec![
            shape(100.0, 100.0, 200.0, 80.0, [20.0; 4]),
            shape(180.0, 190.0, 240.0, 120.0, [20.0; 4]),
            shape(310.0, 60.0, 60.0, 120.0, [20.0; 4]),
        ];
        shapes[0].excludes = 1 << 1;
        let path = check("excluded", &scene(None, shapes.clone()));
        let between = Point::new(200.0, 185.0);
        assert_eq!(path.winding(between), 0);
        // The third still joins both.
        assert!(path.winding(Point::new(305.0, 120.0)) != 0);

        // Naming the pair from the other side does the same.
        let mut reversed = shapes.clone();
        (reversed[0].excludes, reversed[1].excludes) = (0, 1 << 0);
        assert_eq!(
            outline(&scene(None, reversed), TOLERANCE),
            outline(&scene(None, shapes), TOLERANCE)
        );
    }

    #[test]
    fn shapes_can_be_squashed_stretched_and_turned() {
        let panel = shape(220.0, 60.0, 200.0, 120.0, [30.0, 10.0, 30.0, 10.0]);
        let other = shape(240.0, 200.0, 120.0, 90.0, [20.0; 4]);
        for by in [
            Affine::scale_non_uniform(1.2, 0.8),
            Affine::scale_non_uniform(0.7, 1.15),
            Affine::rotate(0.4),
            Affine::skew(0.3, 0.0) * Affine::scale(0.9),
            Affine::scale_non_uniform(-1.0, 1.0),
        ] {
            for frame in [None, FRAME] {
                let shapes = vec![deformed(panel.clone(), by), other.clone()];
                check("deformed", &scene(frame, shapes));
            }
        }
        assert!(is_flat(Affine::scale_non_uniform(1.0, 0.0)));
        assert!(is_flat(Affine::scale(f64::NAN)));
        assert!(!is_flat(Affine::rotate(1.0) * Affine::scale(0.5)));
    }

    #[test]
    fn shapes_past_the_edges_are_cut_off() {
        let shapes = vec![
            shape(-50.0, -40.0, 200.0, 120.0, [20.0; 4]),
            shape(500.0, 300.0, 300.0, 90.0, [20.0; 4]),
            shape(700.0, 0.0, 90.0, 90.0, [20.0; 4]),
        ];
        let path = check("cut", &scene(None, shapes));
        let bounds = path.bounding_box();
        assert_eq!((bounds.x0, bounds.y0, bounds.x1), (0.0, 0.0, 640.0));
    }

    #[test]
    fn square_corners_stay_square() {
        let square = shape(101.0, 99.0, 122.0, 75.0, [0.0; 4]);
        let path = check("square", &scene(None, vec![square]));
        assert!((path.area().abs() - 122.0 * 75.0).abs() < 0.5);
    }

    #[test]
    fn scattered_scenes_match_the_shader() {
        // A small generator with a fixed seed.
        let mut state = 7u64;
        let mut random = |from: f64, to: f64| {
            state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
            from + (to - from) * ((state >> 33) as f64 / (1u64 << 31) as f64)
        };
        for n in 0..16 {
            let shapes = (0..2 + n % 5)
                .map(|_| {
                    let (w, h) = (random(30.0, 260.0), random(30.0, 200.0));
                    let radii = [(); 4].map(|()| random(0.0, w.min(h) / 2.0));
                    let mut shape = shape(random(-60.0, 600.0), random(-60.0, 360.0), w, h, radii);
                    if n % 3 == 0 {
                        let by = Affine::scale_non_uniform(random(0.8, 1.2), random(0.8, 1.2));
                        shape = deformed(shape, by);
                    }
                    shape
                })
                .collect();
            let frame = (n % 2 == 0).then(|| Frame {
                sides: [(); 4].map(|()| random(2.0, 60.0)),
                radius: random(0.0, 40.0),
            });
            let scene = Scene {
                blend: random(4.0, 48.0),
                ..scene(frame, shapes)
            };
            check(&format!("scattered {n}"), &scene);
        }
    }

    #[test]
    fn there_is_no_outline_without_shapes_or_size() {
        assert!(outline(&scene(None, Vec::new()), TOLERANCE).is_empty());
        let mut flat = scene(FRAME, vec![shape(0.0, 0.0, 90.0, 90.0, [0.0; 4])]);
        for size in [Size::ZERO, Size::new(100.0, 0.0), Size::new(f64::NAN, 9.0)] {
            flat.size = size;
            assert!(outline(&flat, TOLERANCE).is_empty());
        }
        // Smaller than its frame: solid.
        flat.size = Size::new(30.0, 12.0);
        let path = outline(&flat, TOLERANCE);
        assert_eq!(path.bounding_box(), Rect::new(0.0, 0.0, 30.0, 12.0));
        assert!(
            path.elements()
                .iter()
                .all(|el| !matches!(el, PathEl::CurveTo(..)))
        );
    }
}
