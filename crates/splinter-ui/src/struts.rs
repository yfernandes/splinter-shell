//! `shell.surface.claim_edge`: reserve screen space along an edge without any visible surface.
//!
//! The claims are pure data ([`Claims`], [`plan`]). Each claimed edge of each output gets one
//! strut: a layer surface that is a transparent column or row of one pixel by the claim's
//! thickness. It has no input region, no keyboard focus, no JS context and no document, and
//! it never draws again, so it costs nothing at idle.
//!
//! Decisions the reference leaves open (it ignores `monitor` and has no hotplug):
//!
//! - A claim belongs to the shell, not to the client that sent it. It stays until released
//!   with `0`, like in zig-shell. Struts live on this process's Wayland connection, so they go
//!   with the shell when it exits or dies.
//! - A claim without `monitor` is for every output, now and plugged in later, and replaces
//!   every claim of that edge. A claim with `monitor` overrides that edge on that connector;
//!   `0` removes the override, and the edge's global claim, if any, applies again.
//! - Config reload leaves the claims alone: they are not part of the config.
//! - The reply is `{ "ok": true }` once the claim is recorded, whether or not an output
//!   matches yet. Refused values (more than [`MAX_PIXELS`], an empty `monitor`) fail the
//!   command with `invalid_payload`.
//! - The compositor closing a strut dismisses it until its output goes away or its edge is
//!   claimed again, so a compositor that refuses it doesn't make a loop.
//!
//! Layer-shell rules the geometry follows (`wlr-layer-shell`): an exclusive zone counts for
//! the edge a surface is anchored to only when it is anchored to that edge alone (or with both
//! neighbours); a size of 0 needs both opposite anchors. So a strut is anchored to its edge
//! only, and sized `1 x pixels` (top, bottom) or `pixels x 1` (left, right), which keeps the
//! buffer a few bytes. Sizes and the zone are in logical pixels, so fractional scale doesn't
//! matter: the strut takes no scale objects and the compositor scales its transparent pixels.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::json;
use smithay_client_toolkit::{
    compositor::{CompositorState, Region},
    reexports::client::{
        QueueHandle,
        protocol::{wl_output::WlOutput, wl_shm::Format, wl_surface::WlSurface},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface},
    },
    shm::{Shm, slot::Buffer, slot::SlotPool},
};
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::shell::{ClaimEdgeArgs, Edge};

use crate::app::App;

/// The thickest claim. Past it a typo takes the whole screen.
pub(crate) const MAX_PIXELS: u32 = 16_384;

/// The layer-shell namespace of the struts, for compositor rules.
const NAMESPACE: &str = "splinter-strut";

const EDGES: [Edge; 4] = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];

/// The edge claims in force. At most one per edge and scope (all outputs, or one connector).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Claims {
    entries: Vec<(Edge, Option<String>, u32)>,
}

impl Claims {
    /// Refuse what can't be a claim.
    pub(crate) fn check(args: &ClaimEdgeArgs) -> Result<(), String> {
        if args.pixels > MAX_PIXELS {
            return Err(format!(
                "pixels {} is more than the limit of {MAX_PIXELS}",
                args.pixels
            ));
        }
        if args.monitor.as_deref().is_some_and(str::is_empty) {
            return Err("monitor is empty".into());
        }
        Ok(())
    }

    /// Record a claim, replacing the one it supersedes. `0` releases.
    pub(crate) fn claim(&mut self, args: &ClaimEdgeArgs) -> Result<(), String> {
        Self::check(args)?;
        let edge = args.edge;
        match &args.monitor {
            // For every output: the per-output overrides of this edge go too.
            None => self.entries.retain(|(e, _, _)| *e != edge),
            Some(monitor) => self
                .entries
                .retain(|(e, m, _)| !(*e == edge && m.as_deref() == Some(monitor))),
        }
        if args.pixels > 0 {
            self.entries.push((edge, args.monitor.clone(), args.pixels));
        }
        Ok(())
    }

    /// The thickness claimed on `edge` of the output named `connector` (`None` while it has no
    /// name yet, which only the claims for every output reach). 0 is none.
    pub(crate) fn pixels(&self, edge: Edge, connector: Option<&str>) -> u32 {
        let find = |scope: Option<&str>| {
            self.entries
                .iter()
                .find(|(e, m, _)| *e == edge && m.as_deref() == scope)
                .map(|(_, _, pixels)| *pixels)
        };
        connector
            .and_then(|c| find(Some(c)))
            .or_else(|| find(None))
            .unwrap_or(0)
    }
}

/// What to do to bring the struts in line with the claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step<K> {
    Create { output: K, edge: Edge, pixels: u32 },
    Resize { output: K, edge: Edge, pixels: u32 },
    Remove { output: K, edge: Edge },
}

/// The steps from `existing` (output, edge, thickness) to what `claims` want on `outputs`
/// (output, connector). A strut on an output that isn't listed goes. `blocked` pairs are the
/// ones the compositor closed: they are not created again.
pub(crate) fn plan<K: Clone + PartialEq>(
    claims: &Claims,
    outputs: &[(K, Option<&str>)],
    existing: &[(K, Edge, u32)],
    blocked: &[(K, Edge)],
) -> Vec<Step<K>> {
    let mut steps = Vec::new();
    for (output, edge, _) in existing {
        if !outputs.iter().any(|(o, _)| o == output) {
            steps.push(Step::Remove {
                output: output.clone(),
                edge: *edge,
            });
        }
    }
    for (output, connector) in outputs {
        for edge in EDGES {
            let want = claims.pixels(edge, *connector);
            let have = existing
                .iter()
                .find(|(o, e, _)| o == output && *e == edge)
                .map(|(_, _, pixels)| *pixels);
            let (output, edge) = (output.clone(), edge);
            match (want, have) {
                (0, Some(_)) => steps.push(Step::Remove { output, edge }),
                (0, None) => {}
                (pixels, Some(have)) if pixels != have => {
                    steps.push(Step::Resize {
                        output,
                        edge,
                        pixels,
                    });
                }
                (_, Some(_)) => {}
                (pixels, None) => {
                    if !blocked.iter().any(|(o, e)| *o == output && *e == edge) {
                        steps.push(Step::Create {
                            output,
                            edge,
                            pixels,
                        });
                    }
                }
            }
        }
    }
    steps
}

/// The layer-shell anchor and size (width, height) of a strut. See the module docs.
pub(crate) fn geometry(edge: Edge, pixels: u32) -> (Anchor, u32, u32) {
    match edge {
        Edge::Left => (Anchor::LEFT, pixels, 1),
        Edge::Right => (Anchor::RIGHT, pixels, 1),
        Edge::Top => (Anchor::TOP, 1, pixels),
        Edge::Bottom => (Anchor::BOTTOM, 1, pixels),
    }
}

/// Claims waiting for the [`App`], with the request to answer.
pub(crate) type Queue = Rc<RefCell<VecDeque<(RequestId, ClaimEdgeArgs)>>>;

/// Register `shell.surface.claim_edge`. Valid claims queue onto `queue`.
pub(crate) fn register(broker: &mut Broker, queue: &Queue) -> Result<(), SchemaError> {
    let queue = queue.clone();
    let channel = "shell.surface.claim_edge";
    broker.register_command(
        channel,
        Box::new(move |request, payload| {
            let args = match serde_json::from_value::<ClaimEdgeArgs>(payload.clone()) {
                Ok(args) => args,
                Err(err) => return invalid(channel, err),
            };
            if let Err(err) = Claims::check(&args) {
                return invalid(channel, err);
            }
            queue.borrow_mut().push_back((request, args));
            Outcome::Pending
        }),
    )
}

fn invalid(channel: &str, err: impl std::fmt::Display) -> Outcome {
    Outcome::Fail(ErrorPayload {
        code: ErrorCode::InvalidPayload,
        message: format!("invalid payload for command '{channel}': {err}"),
    })
}

/// The reply to a claim that was recorded.
pub(crate) fn reply() -> serde_json::Value {
    json!({ "ok": true })
}

/// What creating a strut needs from the [`App`].
pub(crate) struct Env<'a> {
    pub layer_shell: &'a LayerShell,
    pub compositor: &'a CompositorState,
    pub shm: &'a Shm,
    pub qh: &'a QueueHandle<App>,
}

/// An output as far as struts care: its proxy and its connector, once known.
pub(crate) type OutputInfo = (WlOutput, Option<String>);

/// One strut: a layer surface and the transparent buffer that maps it.
struct Strut {
    output: WlOutput,
    edge: Edge,
    pixels: u32,
    /// Drops first: the role and the surface go before the pool that backs the buffer.
    layer: LayerSurface,
    buffer: Option<Buffer>,
    /// The size the buffer has, to see when the compositor wants another.
    buffer_size: (u32, u32),
    pool: SlotPool,
}

impl Strut {
    fn create(env: &Env, output: &WlOutput, edge: Edge, pixels: u32) -> Option<Self> {
        let pool = match SlotPool::new(4096, env.shm) {
            Ok(pool) => pool,
            Err(err) => {
                tracing::error!("edge claim: no shm pool: {err}");
                return None;
            }
        };
        let layer = env.layer_shell.create_layer_surface(
            env.qh,
            env.compositor.create_surface(env.qh),
            Layer::Top,
            Some(NAMESPACE.to_owned()),
            Some(output),
        );
        let (anchor, width, height) = geometry(edge, pixels);
        layer.set_anchor(anchor);
        layer.set_size(width, height);
        layer.set_exclusive_zone(i32::try_from(pixels).unwrap_or(i32::MAX));
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // An empty region: every pointer event goes to what is below.
        match Region::new(env.compositor) {
            Ok(region) => layer
                .wl_surface()
                .set_input_region(Some(region.wl_region())),
            Err(err) => tracing::warn!("edge claim: no empty input region: {err}"),
        }
        layer.commit();
        Some(Self {
            output: output.clone(),
            edge,
            pixels,
            layer,
            buffer: None,
            buffer_size: (0, 0),
            pool,
        })
    }

    fn resize(&mut self, pixels: u32) {
        let (_, width, height) = geometry(self.edge, pixels);
        self.pixels = pixels;
        self.layer.set_size(width, height);
        self.layer
            .set_exclusive_zone(i32::try_from(pixels).unwrap_or(i32::MAX));
        // The new buffer follows the configure that answers this.
        self.layer.commit();
    }

    /// Map the surface with a transparent buffer of the size the compositor gave, or of the
    /// requested one where it gave none. A layer surface without a buffer reserves nothing.
    fn configure(&mut self, configured: (u32, u32)) {
        let (_, width, height) = geometry(self.edge, self.pixels);
        let size = (
            if configured.0 > 0 {
                configured.0
            } else {
                width
            },
            if configured.1 > 0 {
                configured.1
            } else {
                height
            },
        );
        if self.buffer.is_some() && self.buffer_size == size {
            self.layer.commit();
            return;
        }
        let (Ok(w), Ok(h)) = (i32::try_from(size.0), i32::try_from(size.1)) else {
            return;
        };
        let Some(stride) = w.checked_mul(4) else {
            return;
        };
        match self.pool.create_buffer(w, h, stride, Format::Argb8888) {
            Ok((buffer, canvas)) => {
                canvas.fill(0);
                if let Err(err) = buffer.attach_to(self.layer.wl_surface()) {
                    tracing::warn!("edge claim: attaching the buffer: {err}");
                    return;
                }
                self.layer.wl_surface().damage_buffer(0, 0, w, h);
                self.layer.commit();
                self.buffer = Some(buffer);
                self.buffer_size = size;
            }
            Err(err) => tracing::warn!("edge claim: no buffer: {err}"),
        }
    }
}

/// The claims and the struts that carry them out. Owned by the [`App`].
#[derive(Default)]
pub(crate) struct Struts {
    claims: Claims,
    items: Vec<Strut>,
    /// Closed by the compositor; they stay closed until the output goes or the edge is claimed.
    dismissed: Vec<(WlOutput, Edge)>,
    pub(crate) queue: Queue,
}

impl Struts {
    /// Record a claim and forget the dismissals of its edge.
    pub(crate) fn claim(&mut self, args: &ClaimEdgeArgs) -> Result<(), String> {
        self.claims.claim(args)?;
        self.dismissed.retain(|(_, edge)| *edge != args.edge);
        Ok(())
    }

    /// Bring the struts in line with the claims on `outputs`.
    pub(crate) fn sync(&mut self, outputs: &[OutputInfo], env: &Env) {
        let present: Vec<(WlOutput, Option<&str>)> = outputs
            .iter()
            .map(|(output, name)| (output.clone(), name.as_deref()))
            .collect();
        let existing: Vec<_> = self
            .items
            .iter()
            .map(|s| (s.output.clone(), s.edge, s.pixels))
            .collect();
        self.dismissed
            .retain(|(output, _)| present.iter().any(|(o, _)| o == output));
        for step in plan(&self.claims, &present, &existing, &self.dismissed) {
            match step {
                Step::Create {
                    output,
                    edge,
                    pixels,
                } => {
                    if let Some(strut) = Strut::create(env, &output, edge, pixels) {
                        tracing::info!("edge claim: {edge:?} {pixels}px");
                        self.items.push(strut);
                    }
                }
                Step::Resize {
                    output,
                    edge,
                    pixels,
                } => {
                    if let Some(strut) = self.find(&output, edge) {
                        strut.resize(pixels);
                    }
                }
                Step::Remove { output, edge } => {
                    self.items
                        .retain(|s| !(s.output == output && s.edge == edge));
                }
            }
        }
    }

    fn find(&mut self, output: &WlOutput, edge: Edge) -> Option<&mut Strut> {
        self.items
            .iter_mut()
            .find(|s| s.output == *output && s.edge == edge)
    }

    /// The compositor configured a layer surface. Returns whether it was a strut's.
    pub(crate) fn configure(&mut self, surface: &WlSurface, size: (u32, u32)) -> bool {
        match self
            .items
            .iter_mut()
            .find(|s| s.layer.wl_surface() == surface)
        {
            Some(strut) => {
                strut.configure(size);
                true
            }
            None => false,
        }
    }

    /// The compositor closed a layer surface. Returns whether it was a strut's.
    pub(crate) fn closed(&mut self, surface: &WlSurface) -> bool {
        let Some(index) = self
            .items
            .iter()
            .position(|s| s.layer.wl_surface() == surface)
        else {
            return false;
        };
        let strut = self.items.remove(index);
        // Also what an unplugged output looks like, so not a warning.
        tracing::info!(
            "edge claim: the compositor closed the {:?} strut",
            strut.edge
        );
        self.dismissed.push((strut.output.clone(), strut.edge));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(edge: Edge, pixels: u32, monitor: Option<&str>) -> ClaimEdgeArgs {
        ClaimEdgeArgs {
            edge,
            pixels,
            monitor: monitor.map(str::to_owned),
        }
    }

    fn claims(list: &[ClaimEdgeArgs]) -> Claims {
        let mut claims = Claims::default();
        for a in list {
            claims.claim(a).unwrap();
        }
        claims
    }

    #[test]
    fn a_claim_replaces_the_previous_one_for_its_edge() {
        let c = claims(&[args(Edge::Top, 30, None), args(Edge::Top, 48, None)]);
        assert_eq!(c.pixels(Edge::Top, Some("DP-1")), 48);
        assert_eq!(c.entries.len(), 1);
    }

    #[test]
    fn edges_are_independent() {
        let c = claims(&[args(Edge::Top, 30, None), args(Edge::Left, 8, None)]);
        assert_eq!(c.pixels(Edge::Top, None), 30);
        assert_eq!(c.pixels(Edge::Left, None), 8);
        assert_eq!(c.pixels(Edge::Bottom, None), 0);
    }

    #[test]
    fn zero_releases_the_edge() {
        let c = claims(&[args(Edge::Top, 30, None), args(Edge::Top, 0, None)]);
        assert_eq!(c.pixels(Edge::Top, Some("DP-1")), 0);
        assert!(c.entries.is_empty());
        // Releasing what was never claimed is fine.
        assert!(Claims::default().claim(&args(Edge::Left, 0, None)).is_ok());
    }

    #[test]
    fn a_global_claim_replaces_the_overrides_of_its_edge() {
        let c = claims(&[
            args(Edge::Top, 30, Some("DP-1")),
            args(Edge::Bottom, 5, Some("DP-1")),
            args(Edge::Top, 40, None),
        ]);
        assert_eq!(c.pixels(Edge::Top, Some("DP-1")), 40);
        assert_eq!(c.pixels(Edge::Bottom, Some("DP-1")), 5);
    }

    #[test]
    fn a_claim_for_one_monitor_overrides_the_global_one_there() {
        let mut c = claims(&[args(Edge::Top, 30, None), args(Edge::Top, 50, Some("DP-1"))]);
        assert_eq!(c.pixels(Edge::Top, Some("DP-1")), 50);
        assert_eq!(c.pixels(Edge::Top, Some("HDMI-A-1")), 30);
        assert_eq!(c.pixels(Edge::Top, None), 30);
        // Releasing the override brings the global claim back.
        c.claim(&args(Edge::Top, 0, Some("DP-1"))).unwrap();
        assert_eq!(c.pixels(Edge::Top, Some("DP-1")), 30);
    }

    #[test]
    fn a_claim_for_one_monitor_alone_leaves_the_others_free() {
        let c = claims(&[args(Edge::Left, 12, Some("DP-1"))]);
        assert_eq!(c.pixels(Edge::Left, Some("DP-1")), 12);
        assert_eq!(c.pixels(Edge::Left, Some("DP-2")), 0);
        assert_eq!(c.pixels(Edge::Left, None), 0);
    }

    #[test]
    fn bad_values_are_refused_and_change_nothing() {
        let mut c = claims(&[args(Edge::Top, 30, None)]);
        assert!(c.claim(&args(Edge::Top, MAX_PIXELS + 1, None)).is_err());
        assert!(c.claim(&args(Edge::Top, u32::MAX, None)).is_err());
        assert!(c.claim(&args(Edge::Top, 10, Some(""))).is_err());
        assert_eq!(c.pixels(Edge::Top, None), 30);
        assert!(c.claim(&args(Edge::Top, MAX_PIXELS, None)).is_ok());
    }

    fn outs<'a>(list: &[(u32, Option<&'a str>)]) -> Vec<(u32, Option<&'a str>)> {
        list.to_vec()
    }

    fn create(output: u32, edge: Edge, pixels: u32) -> Step<u32> {
        Step::Create {
            output,
            edge,
            pixels,
        }
    }

    #[test]
    fn a_claim_makes_a_strut_on_every_output() {
        let c = claims(&[args(Edge::Top, 30, None)]);
        let steps = plan(&c, &outs(&[(1, Some("A")), (2, Some("B"))]), &[], &[]);
        assert_eq!(steps, [create(1, Edge::Top, 30), create(2, Edge::Top, 30)]);
    }

    #[test]
    fn outputs_plugged_in_later_get_the_claims() {
        let c = claims(&[args(Edge::Top, 30, None), args(Edge::Left, 4, None)]);
        let existing = [(1, Edge::Top, 30), (1, Edge::Left, 4)];
        let steps = plan(&c, &outs(&[(1, Some("A")), (2, None)]), &existing, &[]);
        // Without a name yet, it still gets the claims for every output.
        assert_eq!(steps, [create(2, Edge::Left, 4), create(2, Edge::Top, 30)]);
    }

    #[test]
    fn a_named_claim_waits_for_the_connector_name() {
        let c = claims(&[args(Edge::Top, 30, Some("B"))]);
        assert!(plan(&c, &outs(&[(2, None)]), &[], &[]).is_empty());
        assert_eq!(
            plan(&c, &outs(&[(2, Some("B"))]), &[], &[]),
            [create(2, Edge::Top, 30)]
        );
    }

    #[test]
    fn a_replaced_claim_resizes_and_a_release_removes() {
        let existing = [(1, Edge::Top, 30)];
        let o = outs(&[(1, Some("A"))]);
        let c = claims(&[args(Edge::Top, 48, None)]);
        assert_eq!(
            plan(&c, &o, &existing, &[]),
            [Step::Resize {
                output: 1,
                edge: Edge::Top,
                pixels: 48
            }]
        );
        assert!(plan(&c, &o, &[(1, Edge::Top, 48)], &[]).is_empty());
        assert_eq!(
            plan(&Claims::default(), &o, &existing, &[]),
            [Step::Remove {
                output: 1,
                edge: Edge::Top
            }]
        );
    }

    #[test]
    fn struts_of_an_unplugged_output_go() {
        let c = claims(&[args(Edge::Top, 30, None)]);
        let existing = [(1, Edge::Top, 30), (2, Edge::Top, 30)];
        assert_eq!(
            plan(&c, &outs(&[(1, Some("A"))]), &existing, &[]),
            [Step::Remove {
                output: 2,
                edge: Edge::Top
            }]
        );
    }

    #[test]
    fn a_strut_the_compositor_closed_is_not_made_again() {
        let c = claims(&[args(Edge::Top, 30, None)]);
        let o = outs(&[(1, Some("A")), (2, Some("B"))]);
        assert_eq!(
            plan(&c, &o, &[], &[(1, Edge::Top)]),
            [create(2, Edge::Top, 30)]
        );
    }

    #[test]
    fn a_stable_state_has_nothing_to_do() {
        let c = claims(&[args(Edge::Right, 10, None)]);
        let steps = plan(&c, &outs(&[(1, Some("A"))]), &[(1, Edge::Right, 10)], &[]);
        assert!(steps.is_empty());
    }

    #[test]
    fn geometry_is_anchored_to_the_edge_alone_with_a_one_pixel_other_side() {
        assert_eq!(geometry(Edge::Top, 30), (Anchor::TOP, 1, 30));
        assert_eq!(geometry(Edge::Bottom, 30), (Anchor::BOTTOM, 1, 30));
        assert_eq!(geometry(Edge::Left, 12), (Anchor::LEFT, 12, 1));
        assert_eq!(geometry(Edge::Right, 12), (Anchor::RIGHT, 12, 1));
    }

    #[test]
    fn the_handler_queues_valid_claims_and_refuses_bad_ones() {
        use splinter_ipc::Envelope;
        let mut broker = Broker::new();
        let queue = Queue::default();
        register(&mut broker, &queue).unwrap();
        let client = broker.connect();
        let mut n = 0;
        let mut send = |payload: serde_json::Value| {
            n += 1;
            let text = json!({"v": 1, "type": "command", "id": format!("c{n}"), "channel": "shell.surface.claim_edge", "payload": payload});
            let envelope: Envelope = serde_json::from_value(text).unwrap();
            broker.handle(client, envelope).unwrap();
        };
        send(json!({"edge": "top", "pixels": 30}));
        send(json!({"edge": "left", "pixels": 5, "monitor": "DP-1"}));
        send(json!({"edge": "top", "pixels": MAX_PIXELS + 1}));
        send(json!({"edge": "top", "pixels": -3}));
        send(json!({"edge": "middle", "pixels": 3}));
        send(json!({"edge": "top", "pixels": 3, "monitor": ""}));
        let queued: Vec<_> = queue.borrow().iter().map(|(_, a)| a.clone()).collect();
        assert_eq!(
            queued,
            [args(Edge::Top, 30, None), args(Edge::Left, 5, Some("DP-1"))]
        );
    }
}
