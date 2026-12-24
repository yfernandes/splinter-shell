//! PROTOTYPE (W2-01): popups on both candidate protocols, to settle D-10. W2-02 replaces the
//! way in with `shell.popup.*` commands and keeps one protocol.
//!
//! Off unless the process starts with `SPLINTER_POPUP=xdg` (an `xdg_popup` on the parent's layer
//! surface), `SPLINTER_POPUP=layer` (a layer surface of its own) or `SPLINTER_POPUP=xdg-catcher`
//! (an `xdg_popup` with the outside press caught the way `layer` does). Off, nothing here is
//! bound, subscribed or created.
//!
//! There is one popup at a time, and it adds no bus channel: the UI state value `ui.popup` is
//! the request. A shell sets it to a [`Request`] to open or move the popup, and to `null` to
//! close it. The host writes `null` back when the popup went away on its own, so every page sees
//! it the same way. Keys the host doesn't know are left for the shell. The surface named in the
//! request is an ordinary `[surfaces.<name>]` table with `visible = false`; its page is created
//! on open and dropped on close.
//!
//! What the protocols do differently is all in this file:
//!
//! | | `xdg` | `layer` |
//! | --- | --- | --- |
//! | position | the compositor, from an `xdg_positioner` | [`place`], from the parent's config |
//! | `grab` | `xdg_popup.grab` | a transparent [`Catcher`] on every output |
//! | dismissed | `popup_done` | a press on a catcher |
//!
//! `xdg-catcher` takes the first row from `xdg` and the others from `layer`.

use serde::Deserialize;
use serde_json::{Value, json};
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    error::GlobalError,
    globals::ProvidesBoundGlobal,
    reexports::{
        client::{
            Connection, Proxy, QueueHandle,
            globals::GlobalList,
            protocol::{
                wl_output::WlOutput, wl_seat::WlSeat, wl_shm::Format, wl_surface::WlSurface,
            },
        },
        protocols::xdg::shell::client::{
            xdg_positioner::{Anchor as PositionerAnchor, ConstraintAdjustment, Gravity},
            xdg_wm_base::{self, XdgWmBase},
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface},
        xdg::{
            XdgPositioner,
            popup::{Popup, PopupConfigure, PopupHandler},
        },
    },
    shm::slot::{Buffer, SlotPool},
};
use splinter_ipc::Envelope;
use splinter_ipc::broker::{Broker, ClientId};
use splinter_ipc::envelope::MessageType;
use splinter_ipc::schema::shell::{Edge, Rect};

use crate::app::App;
use crate::fractional::SurfaceScale;
use crate::surface::{ShellSurface, SurfaceSpec};

/// The `ui.set` key, and the channel it shows up on.
const KEY: &str = "popup";
const CHANNEL: &str = "ui.popup";

/// The layer-shell namespace of the catchers, for compositor rules.
const NAMESPACE: &str = "splinter-popup-catcher";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Xdg,
    Layer,
    /// An `xdg_popup` that never grabs, over the layer popup's [`Catcher`]s.
    XdgCatcher,
}

/// `xdg_wm_base`. SCTK's `XdgShell` also wants handlers for toplevel windows.
struct WmBase(XdgWmBase);

/// `Popup` asks for version 5 and `XdgPositioner` for 6. Both mean "up to".
impl<const V: u32> ProvidesBoundGlobal<XdgWmBase, V> for WmBase {
    fn bound_global(&self) -> Result<XdgWmBase, GlobalError> {
        Ok(self.0.clone())
    }
}

struct WmBaseData;

impl Dispatch2<XdgWmBase, App> for WmBaseData {
    fn event(
        &self,
        _: &mut App,
        base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

/// The value of `ui.popup`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Request {
    /// The popup's table in `shell.toml`.
    surface: String,
    /// The surface it belongs to, and the output of that instance.
    parent: String,
    #[serde(default)]
    monitor: Option<String>,
    /// What it opens next to, in the parent's coordinates.
    anchor: Rect,
    /// The side of the anchor it opens on.
    #[serde(default = "right")]
    edge: Edge,
    /// Space between the anchor and the popup.
    #[serde(default)]
    gap: i32,
    /// Logical pixels. The table's size when missing.
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    /// Close on a press outside, and take the keyboard where the protocol does that.
    #[serde(default)]
    grab: bool,
}

fn right() -> Edge {
    Edge::Right
}

impl Request {
    /// Whether going from `self` to `other` only moves or resizes the popup.
    fn same_popup(&self, other: &Self) -> bool {
        (&self.surface, &self.parent, &self.monitor, self.grab)
            == (&other.surface, &other.parent, &other.monitor, other.grab)
    }

    fn size(&self, spec: &SurfaceSpec) -> (u32, u32) {
        (
            self.width.unwrap_or(spec.width).max(1),
            self.height.unwrap_or(spec.height).max(1),
        )
    }
}

/// The popup on screen.
struct Open {
    request: Request,
    surface: WlSurface,
    parent: WlSurface,
    /// Destroyed with it.
    catchers: Vec<Catcher>,
}

/// The prototype's state in the [`App`].
pub(crate) struct Popups {
    protocol: Protocol,
    /// Bound for the two `xdg_popup` protocols only.
    xdg: Option<WmBase>,
    client: Option<ClientId>,
    /// The latest `ui.popup` value, not applied yet.
    wanted: Option<Value>,
    open: Option<Open>,
    /// The last button press on one of our surfaces, which a grab has to name.
    press: Option<(WlSeat, u32)>,
    /// The popup went away without the UI asking: `ui.popup` has to become `null`.
    tell: bool,
    reposition_token: u32,
}

impl Popups {
    /// `None` unless `SPLINTER_POPUP` names a protocol the compositor has.
    pub fn from_env(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<Self> {
        let value = std::env::var("SPLINTER_POPUP").ok()?;
        let (protocol, xdg) = match value.as_str() {
            "xdg" | "xdg-catcher" => match globals.bind(qh, 1..=6, WmBaseData) {
                Ok(xdg) if value == "xdg" => (Protocol::Xdg, Some(WmBase(xdg))),
                Ok(xdg) => (Protocol::XdgCatcher, Some(WmBase(xdg))),
                Err(err) => {
                    tracing::error!("popup prototype: no xdg_wm_base: {err}");
                    return None;
                }
            },
            "layer" => (Protocol::Layer, None),
            other => {
                tracing::error!(
                    "SPLINTER_POPUP={other:?}: expected \"xdg\", \"layer\" or \"xdg-catcher\""
                );
                return None;
            }
        };
        tracing::warn!("popup prototype on, with {protocol:?} popups");
        Some(Self {
            protocol,
            xdg,
            client: None,
            wanted: None,
            open: None,
            press: None,
            tell: false,
            reposition_token: 0,
        })
    }

    pub fn subscribe(&mut self, broker: &mut Broker) -> Result<(), String> {
        let client = broker.connect();
        broker.subscribe(client, CHANNEL).map_err(|e| e.message)?;
        self.client = Some(client);
        Ok(())
    }

    /// Take an envelope addressed to the prototype's bus client. Returns whether it was.
    pub fn receive(&mut self, client: ClientId, envelope: &Envelope) -> bool {
        if self.client != Some(client) {
            return false;
        }
        if envelope.kind == MessageType::Event {
            self.wanted = Some(envelope.payload.clone());
        }
        true
    }

    pub fn pressed(&mut self, seat: Option<&WlSeat>, serial: u32) {
        self.press = seat.map(|seat| (seat.clone(), serial));
    }

    fn is_catcher(&self, surface: &WlSurface) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| {
            let mut catchers = open.catchers.iter();
            catchers.any(|c| c.layer.wl_surface() == surface)
        })
    }
}

/// The Wayland role of a [`ShellSurface`]. Layer requests mean nothing to an `xdg_popup`.
pub(crate) enum Role {
    Layer(LayerSurface),
    Popup(Popup),
}

impl Role {
    pub fn wl_surface(&self) -> &WlSurface {
        match self {
            Role::Layer(layer) => layer.wl_surface(),
            Role::Popup(popup) => popup.wl_surface(),
        }
    }

    pub fn commit(&self) {
        self.wl_surface().commit();
    }

    pub fn set_exclusive_zone(&self, zone: i32) {
        if let Role::Layer(layer) = self {
            layer.set_exclusive_zone(zone);
        }
    }

    pub fn set_keyboard_interactivity(&self, mode: KeyboardInteractivity) {
        if let Role::Layer(layer) = self {
            layer.set_keyboard_interactivity(mode);
        }
    }

    pub fn is_popup(&self) -> bool {
        matches!(self, Role::Popup(_))
    }
}

/// Where the parent sits, as far as a client can work it out: layer-shell never says. Returns
/// its rect and the area's size, in the coordinates of a surface with exclusive zone 0 on the
/// same output.
///
/// Right for a parent whose own zone is the only one on its edge. Zones of other clients are
/// seen only along an axis the parent is stretched on, where its size is the area's, and only if
/// the compositor applied them before the parent's. Applied after, they move the popup but not
/// the parent: another bar that comes back after a scale change puts the popup off by its height.
fn parent_rect(spec: &SurfaceSpec, size: (u32, u32), output: (i32, i32)) -> (Rect, (i32, i32)) {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let zone = spec.exclusive_zone.max(0);
    let has = |edge| spec.anchor.contains(edge);
    let axis = |near: bool, far: bool, own: i32, output: i32, zone: i32| match (near, far) {
        (true, true) => (0, own),
        (true, false) => (-zone, output - zone),
        (false, true) => (output - own, output - zone),
        (false, false) => ((output - own) / 2, output),
    };
    // The zone counts for the one edge the surface sticks to.
    let along_x =
        has(Anchor::LEFT) != has(Anchor::RIGHT) && (has(Anchor::TOP) == has(Anchor::BOTTOM));
    let (zone_x, zone_y) = if along_x { (zone, 0) } else { (0, zone) };
    let (x, area_w) = axis(has(Anchor::LEFT), has(Anchor::RIGHT), w, output.0, zone_x);
    let (y, area_h) = axis(has(Anchor::TOP), has(Anchor::BOTTOM), h, output.1, zone_y);
    (Rect { x, y, w, h }, (area_w, area_h))
}

/// What `xdg_positioner` does, for the layer popup: next to `anchor` on `edge`, centred along
/// it, flipped to the other side if only that fits, and then slid into the area.
fn place(anchor: Rect, edge: Edge, gap: i32, size: (i32, i32), area: (i32, i32)) -> (i32, i32) {
    let before = |start: i32, size: i32| start - gap - size;
    let after = |start: i32, len: i32| start + len + gap;
    let fits = |at: i32, size: i32, area: i32| at >= 0 && at + size <= area;
    let open = |first: i32, second: i32, size: i32, area: i32| {
        if !fits(first, size, area) && fits(second, size, area) {
            second
        } else {
            first
        }
    };
    let (w, h) = size;
    let (left, right) = (before(anchor.x, w), after(anchor.x, anchor.w));
    let (above, below) = (before(anchor.y, h), after(anchor.y, anchor.h));
    let mid_x = anchor.x + (anchor.w - w) / 2;
    let mid_y = anchor.y + (anchor.h - h) / 2;
    let (x, y) = match edge {
        Edge::Left => (open(left, right, w, area.0), mid_y),
        Edge::Right => (open(right, left, w, area.0), mid_y),
        Edge::Top => (mid_x, open(above, below, h, area.1)),
        Edge::Bottom => (mid_x, open(below, above, h, area.1)),
    };
    let slide = |at: i32, size: i32, area: i32| at.min(area - size).max(0);
    (slide(x, w, area.0), slide(y, h, area.1))
}

/// A transparent surface over the free part of an output, below the popup: one pixel, stretched
/// by a viewport. A press on it is a press outside. The press ends here, so the window below
/// doesn't get it. Panels that reserve space stay uncovered and keep theirs. Needs
/// `wp_viewporter`; without it nothing dismisses the popup.
struct Catcher {
    /// Goes before the surface it belongs to.
    scale: SurfaceScale,
    layer: LayerSurface,
    buffer: Buffer,
    /// Backs `buffer`.
    _pool: SlotPool,
}

impl Catcher {
    fn new(app: &App, layer: Layer, output: &WlOutput) -> Option<Self> {
        let globals = app.fractional.as_ref()?;
        let mut pool = SlotPool::new(4, &app.shm).ok()?;
        let (buffer, canvas) = pool.create_buffer(1, 1, 4, Format::Argb8888).ok()?;
        canvas.fill(0);
        let layer = app.layer_shell.create_layer_surface(
            &app.qh,
            app.compositor.create_surface(&app.qh),
            layer,
            Some(NAMESPACE),
            Some(output),
        );
        layer.set_anchor(Anchor::all());
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        Some(Self {
            scale: globals.attach(layer.wl_surface(), &app.qh),
            layer,
            buffer,
            _pool: pool,
        })
    }

    fn configure(&self, (width, height): (u32, u32)) {
        if width == 0 || height == 0 {
            return;
        }
        let viewport = &self.scale.viewport;
        viewport.set_destination(width as i32, height as i32);
        let surface = self.layer.wl_surface();
        if self.buffer.attach_to(surface).is_ok() {
            surface.damage_buffer(0, 0, 1, 1);
        }
        surface.commit();
    }
}

/// The positioner for `request`.
fn positioner(xdg: &WmBase, request: &Request, size: (u32, u32)) -> Option<XdgPositioner> {
    let positioner = XdgPositioner::new(xdg).ok()?;
    let (anchor, gravity, offset) = match request.edge {
        Edge::Left => (PositionerAnchor::Left, Gravity::Left, (-request.gap, 0)),
        Edge::Right => (PositionerAnchor::Right, Gravity::Right, (request.gap, 0)),
        Edge::Top => (PositionerAnchor::Top, Gravity::Top, (0, -request.gap)),
        Edge::Bottom => (PositionerAnchor::Bottom, Gravity::Bottom, (0, request.gap)),
    };
    let flip = match request.edge {
        Edge::Left | Edge::Right => ConstraintAdjustment::FlipX,
        Edge::Top | Edge::Bottom => ConstraintAdjustment::FlipY,
    };
    let rect = request.anchor;
    positioner.set_size(size.0 as i32, size.1 as i32);
    // An empty or negative rect is a protocol error.
    positioner.set_anchor_rect(rect.x, rect.y, rect.w.max(1), rect.h.max(1));
    positioner.set_anchor(anchor);
    positioner.set_gravity(gravity);
    positioner.set_offset(offset.0, offset.1);
    positioner.set_constraint_adjustment(
        flip | ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY,
    );
    if positioner.version() >= 3 {
        positioner.set_reactive();
    }
    Some(positioner)
}

impl App {
    /// Apply the latest `ui.popup` and tell the bus about a dismissal. Returns whether the bus
    /// has something new to carry.
    pub(crate) fn run_popups(&mut self, broker: &mut Broker) -> bool {
        let Some(popups) = &mut self.popups else {
            return false;
        };
        if let Some(wanted) = popups.wanted.take() {
            self.want_popup(&wanted);
        }
        let Some(popups) = &mut self.popups else {
            return false;
        };
        let Some(client) = popups.client.filter(|_| std::mem::take(&mut popups.tell)) else {
            return false;
        };
        let mut clear = Envelope::new(MessageType::Command);
        clear.id = Some("popup-dismissed".into());
        clear.channel = Some("ui.set".into());
        clear.payload = json!({ "key": KEY, "value": null });
        if let Err(err) = broker.handle(client, clear) {
            tracing::warn!("popup prototype: clearing {CHANNEL}: {}", err.message);
        }
        true
    }

    fn want_popup(&mut self, wanted: &Value) {
        if wanted.is_null() {
            self.close_popup();
            return;
        }
        let request = match serde_json::from_value::<Request>(wanted.clone()) {
            Ok(request) => request,
            Err(err) => {
                tracing::warn!("popup prototype: bad {CHANNEL}: {err}");
                self.close_popup();
                return;
            }
        };
        let popups = self.popups.as_ref();
        let open = popups.and_then(|popups| popups.open.as_ref());
        let moves = open.is_some_and(|open| open.request.same_popup(&request));
        let done = if moves {
            self.move_popup(request)
        } else {
            self.close_popup();
            self.open_popup(request)
        };
        if let Err(err) = &done {
            tracing::warn!("popup prototype: {err}");
            self.close_popup();
        }
        if let Some(popups) = &mut self.popups {
            // A dismissal just before this request is old news.
            popups.tell = done.is_err();
        }
    }

    fn popup_spec(&self, request: &Request) -> Result<SurfaceSpec, String> {
        let config = self.configs.iter().find(|c| c.spec.name == request.surface);
        let config = config.ok_or(format!("no surface {:?}", request.surface))?;
        let mut spec = config.spec.clone();
        (spec.width, spec.height) = request.size(&spec);
        Ok(spec)
    }

    /// Margins from the top left corner for a layer popup.
    fn layer_popup_at(
        &self,
        request: &Request,
        parent: &ShellSurface,
        spec: &SurfaceSpec,
    ) -> (i32, i32) {
        let output = parent
            .shown_output()
            .and_then(|output| self.output_size(output))
            .unwrap_or_default();
        let (rect, area) = parent_rect(parent.spec(), parent.size(), output);
        let mut anchor = request.anchor;
        anchor.x += rect.x;
        anchor.y += rect.y;
        let size = (spec.width as i32, spec.height as i32);
        place(anchor, request.edge, request.gap, size, area)
    }

    fn open_popup(&mut self, request: Request) -> Result<(), String> {
        let started = self.clock.elapsed();
        let mut spec = self.popup_spec(&request)?;
        let parent = self
            .surfaces
            .iter()
            .find(|s| {
                s.name() == request.parent
                    && (request.monitor.is_none() || s.output_name() == request.monitor.as_deref())
            })
            .filter(|s| s.is_shown())
            .ok_or(format!("no parent {:?} on screen", request.parent))?;
        let popups = self.popups.as_ref().ok_or("off")?;
        let output = parent.shown_output().cloned();
        let output_name = parent.output_name().map(str::to_owned);
        let mut catchers = Vec::new();
        if request.grab && popups.protocol != Protocol::Xdg {
            let below = parent.spec().layer;
            let outputs = self.outputs();
            catchers.extend(outputs.iter().filter_map(|o| Catcher::new(self, below, o)));
        }
        let role = match (popups.protocol, parent.role()) {
            (Protocol::Xdg | Protocol::XdgCatcher, Role::Layer(layer)) => {
                let xdg = popups.xdg.as_ref().ok_or("no xdg_wm_base")?;
                let at = positioner(xdg, &request, (spec.width, spec.height));
                let at = at.ok_or("no positioner")?;
                let surface = self.compositor.create_surface(&self.qh);
                let popup = Popup::from_surface(None, &at, &self.qh, surface, xdg)
                    .map_err(|e| e.to_string())?;
                layer.get_popup(popup.xdg_popup());
                if request.grab && popups.protocol == Protocol::Xdg {
                    // A strict compositor refuses a grab without a fresh press and answers with
                    // `popup_done`.
                    match &popups.press {
                        Some((seat, serial)) => popup.xdg_popup().grab(seat, *serial),
                        None => {
                            let seat = self.keyboard_seat().ok_or("a grab needs a seat")?;
                            popup.xdg_popup().grab(seat, 0);
                        }
                    }
                }
                Role::Popup(popup)
            }
            (Protocol::Xdg | Protocol::XdgCatcher, Role::Popup(_)) => {
                return Err("nested popups aren't tried".into());
            }
            (Protocol::Layer, _) => {
                spec.anchor = Anchor::TOP | Anchor::LEFT;
                spec.exclusive_zone = 0;
                let (x, y) = self.layer_popup_at(&request, parent, &spec);
                let layer = ShellSurface::layer_role(self, &spec, output.as_ref());
                layer.set_margin(y, 0, 0, x);
                Role::Layer(layer)
            }
        };
        let parent = parent.wl_surface().clone();
        let popup = ShellSurface::with_role(self, spec, output, output_name, role);
        let surface = popup.wl_surface().clone();
        self.surfaces.push(popup);
        tracing::debug!(
            "popup: asked for at {:.1} ms",
            started.as_secs_f64() * 1000.0
        );
        if let Some(popups) = &mut self.popups {
            popups.open = Some(Open {
                request,
                surface,
                parent,
                catchers,
            });
        }
        Ok(())
    }

    fn move_popup(&mut self, request: Request) -> Result<(), String> {
        let spec = self.popup_spec(&request)?;
        let size = (spec.width, spec.height);
        let popups = self.popups.as_mut().ok_or("off")?;
        popups.reposition_token += 1;
        let token = popups.reposition_token;
        let open = popups.open.as_mut().ok_or("not open")?;
        open.request = request.clone();
        let (surface, parent) = (open.surface.clone(), open.parent.clone());
        let index = self.surface_index(&surface).ok_or("no popup")?;
        let xdg = self.popups.as_ref().and_then(|popups| popups.xdg.as_ref());
        match (self.surfaces[index].role(), xdg) {
            (Role::Popup(popup), Some(xdg)) if popup.xdg_popup().version() >= 3 => {
                let at = positioner(xdg, &request, size).ok_or("no positioner")?;
                popup.reposition(&at, token);
            }
            (Role::Popup(_), _) => {
                self.close_popup();
                return self.open_popup(request);
            }
            (Role::Layer(layer), _) => {
                let parent = self.surface_index(&parent).ok_or("no parent")?;
                let (x, y) = self.layer_popup_at(&request, &self.surfaces[parent], &spec);
                layer.set_size(size.0, size.1);
                layer.set_margin(y, 0, 0, x);
                layer.commit();
            }
        }
        self.surfaces[index].set_spec_size(size);
        tracing::debug!(
            "popup: asked to move at {:.1} ms",
            self.clock.elapsed().as_secs_f64() * 1000.0
        );
        Ok(())
    }

    /// Close the popup because the UI asked.
    fn close_popup(&mut self) {
        let Some(open) = self.popups.as_mut().and_then(|popups| popups.open.take()) else {
            return;
        };
        if let Some(index) = self.surface_index(&open.surface) {
            self.remove_surface(index);
        }
    }

    /// The user or the compositor closed the popup.
    fn dismiss_popup(&mut self, why: &str) {
        if let Some(popups) = self.popups.as_mut().filter(|popups| popups.open.is_some()) {
            tracing::info!("popup dismissed: {why}");
            popups.tell = true;
            self.close_popup();
        }
    }

    /// `surface` is about to be destroyed or unmapped. A popup goes before its parent: the
    /// protocol asks for that order, and a layer popup would stay behind.
    pub(crate) fn popup_parent_leaves(&mut self, surface: &WlSurface) {
        let Some(open) = self.popups.as_ref().and_then(|popups| popups.open.as_ref()) else {
            return;
        };
        if open.parent == *surface {
            self.dismiss_popup("its parent left");
        } else if open.surface == *surface {
            // Closed by its page, a reload or an unplugged output. The caller removes it.
            tracing::info!("popup dismissed: its surface was removed");
            if let Some(popups) = &mut self.popups {
                popups.open = None;
                popups.tell = true;
            }
        }
    }

    /// Whether `surface` is a catcher. A press on it dismisses the popup.
    pub(crate) fn catcher_input(&mut self, surface: &WlSurface, pressed: bool) -> bool {
        let popups = self.popups.as_ref();
        if !popups.is_some_and(|popups| popups.is_catcher(surface)) {
            return false;
        }
        if pressed {
            self.dismiss_popup("a press outside");
        }
        true
    }

    pub(crate) fn configure_catcher(&self, surface: &WlSurface, size: (u32, u32)) -> bool {
        let open = self.popups.as_ref().and_then(|popups| popups.open.as_ref());
        let catcher = open.and_then(|open| {
            let mut catchers = open.catchers.iter();
            catchers.find(|c| c.layer.wl_surface() == surface)
        });
        catcher.map(|catcher| catcher.configure(size)).is_some()
    }
}

impl PopupHandler for App {
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        popup: &Popup,
        config: PopupConfigure,
    ) {
        tracing::debug!(
            "popup: {:?} configure, {:?} {}x{} from the parent, at {:.1} ms",
            config.kind,
            config.position,
            config.width,
            config.height,
            self.clock.elapsed().as_secs_f64() * 1000.0
        );
        let size = (config.width.max(0) as u32, config.height.max(0) as u32);
        self.configure_surface(popup.wl_surface(), size);
    }

    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        let open = self.popups.as_ref().and_then(|popups| popups.open.as_ref());
        if open.is_some_and(|open| open.surface == *popup.wl_surface()) {
            self.dismiss_popup("popup_done");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::InputRegion;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    fn spec(anchor: Anchor, width: u32, height: u32, exclusive_zone: i32) -> SurfaceSpec {
        SurfaceSpec {
            name: "bar".into(),
            namespace: "test".into(),
            layer: Layer::Top,
            anchor,
            width,
            height,
            exclusive_zone,
            keyboard: KeyboardInteractivity::None,
            input: InputRegion::Full,
        }
    }

    #[test]
    fn a_popup_opens_next_to_its_anchor() {
        let area = (1872, 1080);
        // From a bar left of the area.
        let icon = rect(-38, 500, 28, 28);
        assert_eq!(place(icon, Edge::Right, 14, (280, 130), area), (4, 449));
        let icon = rect(500, 500, 100, 20);
        assert_eq!(place(icon, Edge::Bottom, 5, (200, 50), area), (450, 525));
        assert_eq!(place(icon, Edge::Top, 5, (200, 50), area), (450, 445));
        assert_eq!(place(icon, Edge::Left, 5, (200, 50), area), (295, 485));
    }

    #[test]
    fn a_popup_flips_then_slides_into_the_area() {
        let area = (1000, 800);
        // No room on the right, room on the left.
        let icon = rect(900, 780, 20, 20);
        assert_eq!(place(icon, Edge::Right, 0, (200, 100), area), (700, 700));
        // No room on either side: it stays on its side and slides.
        let icon = rect(100, 0, 800, 20);
        assert_eq!(place(icon, Edge::Right, 0, (300, 100), area), (700, 0));
        // Larger than the area: the top left corner stays visible.
        let icon = rect(0, 0, 10, 10);
        assert_eq!(place(icon, Edge::Right, 0, (2000, 900), area), (0, 0));
    }

    #[test]
    fn a_reserving_parent_sits_outside_the_area() {
        let output = (1920, 1080);
        let rail = Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM;
        // The rail is 35 px shorter than the output: someone else reserves the top.
        let got = parent_rect(&spec(rail, 48, 0, 48), (48, 1045), output);
        assert_eq!(got, (rect(-48, 0, 48, 1045), (1872, 1045)));
        let bottom = Anchor::LEFT | Anchor::RIGHT | Anchor::BOTTOM;
        let got = parent_rect(&spec(bottom, 0, 30, 30), (1920, 30), output);
        assert_eq!(got, (rect(0, 1050, 1920, 30), (1920, 1050)));
        // Reserves nothing: inside the area.
        let got = parent_rect(&spec(Anchor::RIGHT, 68, 404, 0), (68, 404), output);
        assert_eq!(got, (rect(1852, 338, 68, 404), (1920, 1080)));
    }

    #[test]
    fn requests_ignore_what_belongs_to_the_shell() {
        let value = json!({
            "surface": "popout", "parent": "bar", "monitor": "DP-1", "content": "battery",
            "anchor": { "x": 10, "y": 20, "w": 28, "h": 28 },
        });
        let request: Request = serde_json::from_value(value).unwrap();
        assert_eq!(request.edge, Edge::Right);
        assert!(!request.grab);
        let bar = spec(Anchor::LEFT, 48, 300, 0);
        assert_eq!(request.size(&bar), (48, 300));
        let moved = Request {
            anchor: rect(0, 0, 1, 1),
            height: Some(90),
            ..request.clone()
        };
        assert!(request.same_popup(&moved));
        assert_eq!(moved.size(&bar), (48, 90));
        let elsewhere = Request {
            monitor: None,
            ..request.clone()
        };
        assert!(!request.same_popup(&elsewhere));
    }
}
