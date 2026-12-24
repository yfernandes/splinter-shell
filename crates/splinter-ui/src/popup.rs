//! `shell.popup.*` commands: a named surface next to an anchor on another surface
//! (`docs/architecture.md` → Popups).
//!
//! A popup is an `xdg_popup` on its parent's layer surface, so the compositor places it. It never
//! grabs (D-10). A press outside is caught by a [`Catcher`] on every output instead. `[surfaces.<name>]`
//! gives its size, keyboard mode and input region; its page is made on open and dropped on close.
//! There is one popup at a time, and `shell.popup` always says which.
//!
//! What is pure comes first: filling in the arguments ([`resolve`]), what a command does to the
//! popup that is open ([`step`]) and what the positioner is told ([`placement`]). Until the first
//! popup nothing here is bound or created.
//!
//! **Keyboard.** Compositors only give an `xdg_popup` the keyboard with a grab. While a popup
//! whose `keyboard` isn't `none` is open, its parent's layer surface asks for the keyboard in that
//! mode, and what arrives there goes to the popup's page. Some compositors, Hyprland among them,
//! then focus the popup itself when the pointer is on it, which needs nothing special.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::{Value, json};
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    error::GlobalError,
    globals::ProvidesBoundGlobal,
    reexports::{
        client::{
            Connection, Proxy, QueueHandle,
            protocol::{wl_output::WlOutput, wl_shm::Format, wl_surface::WlSurface},
        },
        protocols::xdg::shell::client::{
            xdg_positioner::{Anchor as PositionerAnchor, ConstraintAdjustment, Gravity},
            xdg_wm_base::{self, XdgWmBase},
        },
    },
    session_lock::SessionLockSurface,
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
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::shell::{
    Edge, OpenPopup, PopupArgs, PopupCloseArgs, PopupResizeArgs, PopupState, PopupToggleReply, Rect,
};

use crate::app::App;
use crate::fractional::SurfaceScale;
use crate::ime::Edit;
use crate::surface::ShellSurface;

const CHANNEL: &str = "shell.popup";

/// The layer-shell namespace of the catchers, for compositor rules.
const CATCHER_NAMESPACE: &str = "splinter-popup-catcher";

/// The largest width, height and gap. Past it a typo asks for gigabytes.
const MAX_PIXELS: u32 = 16_384;

/// A command waiting for the [`App`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Open(PopupArgs),
    Toggle(PopupArgs),
    Close(PopupCloseArgs),
    Resize(PopupResizeArgs),
}

type Queue = Rc<RefCell<VecDeque<(RequestId, Command)>>>;

fn register(broker: &mut Broker, queue: &Queue) -> Result<(), SchemaError> {
    type Parse = fn(Value) -> serde_json::Result<Command>;
    let commands: [(&'static str, Parse); 4] = [
        ("shell.popup.open", |v| {
            serde_json::from_value(v).map(Command::Open)
        }),
        ("shell.popup.toggle", |v| {
            serde_json::from_value(v).map(Command::Toggle)
        }),
        ("shell.popup.close", |v| {
            serde_json::from_value(v).map(Command::Close)
        }),
        ("shell.popup.resize", |v| {
            serde_json::from_value(v).map(Command::Resize)
        }),
    ];
    for (channel, parse) in commands {
        let queue = queue.clone();
        let handler = move |request, payload: &Value| match parse(payload.clone()) {
            Ok(command) => {
                queue.borrow_mut().push_back((request, command));
                Outcome::Pending
            }
            Err(err) => Outcome::Fail(ErrorPayload {
                code: ErrorCode::InvalidPayload,
                message: format!("invalid payload for command '{channel}': {err}"),
            }),
        };
        broker.register_command(channel, Box::new(handler))?;
    }
    Ok(())
}

/// Fill in what `args` leaves out. `table` is the size in `shell.toml`, `monitor` the output of
/// the parent found.
fn resolve(
    args: PopupArgs,
    table: (u32, u32),
    monitor: Option<String>,
) -> Result<OpenPopup, String> {
    let size = |asked: Option<u32>, table: u32, what: &str| match asked.unwrap_or(table) {
        0 if asked.is_none() => Err(format!(
            "surface {:?} has no {what} in shell.toml, so the command has to give one",
            args.name
        )),
        size @ 1..=MAX_PIXELS => Ok(size),
        size => Err(format!("{what} {size} is not from 1 to {MAX_PIXELS}")),
    };
    let max = MAX_PIXELS as i32;
    Ok(OpenPopup {
        width: size(args.width, table.0, "width")?,
        height: size(args.height, table.1, "height")?,
        name: args.name,
        parent: args.parent,
        monitor,
        anchor: args.anchor,
        edge: args.edge.unwrap_or(Edge::Bottom),
        gap: args.gap.unwrap_or(0).clamp(-max, max),
        dismiss: args.dismiss.unwrap_or(true),
        data: args.data.unwrap_or_default(),
    })
}

/// What `resize` asks `open` for: the popup as it is, in another size. Unlike a page sending the
/// state back, it can't bring back content or a popup that went in the meantime.
fn resized(open: &OpenPopup, width: u32, height: u32) -> PopupArgs {
    PopupArgs {
        name: open.name.clone(),
        parent: open.parent.clone(),
        monitor: open.monitor.clone(),
        anchor: open.anchor,
        edge: Some(open.edge),
        gap: Some(open.gap),
        width: Some(width),
        height: Some(height),
        dismiss: Some(open.dismiss),
        data: Some(open.data.clone()),
    }
}

/// What `open` or `toggle` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Nothing but the data differs, if that.
    Keep,
    /// The popup and its page stay and get another place or size.
    Move,
    /// Any popup that is open goes, and a new one comes.
    Open,
    Close,
}

fn step(open: Option<&OpenPopup>, wanted: &OpenPopup, toggle: bool) -> Step {
    let Some(open) = open else { return Step::Open };
    let same_parent = (&open.name, &open.parent, &open.monitor)
        == (&wanted.name, &wanted.parent, &wanted.monitor);
    // The page may have changed the size since, so that doesn't count.
    if toggle && same_parent && (open.anchor, &open.data) == (wanted.anchor, &wanted.data) {
        return Step::Close;
    }
    // A catcher has to be older than the popup to be below it.
    if !same_parent || open.dismiss != wanted.dismiss {
        return Step::Open;
    }
    let place = |p: &OpenPopup| (p.anchor, p.edge, p.gap, p.width, p.height);
    if place(open) == place(wanted) {
        Step::Keep
    } else {
        Step::Move
    }
}

/// What the positioner is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placement {
    anchor: Rect,
    edge: Edge,
    offset: (i32, i32),
    size: (i32, i32),
}

/// An empty size, an empty anchor or one that leaves the parent is a protocol error, which would
/// end every surface of the shell. [`resolve`] checked the size.
fn placement(popup: &OpenPopup, parent: (u32, u32)) -> Placement {
    let cut = |start: i32, len: i32, limit: u32| {
        let limit = limit.clamp(1, i32::MAX as u32) as i32;
        let end = start.saturating_add(len.max(1));
        let start = start.clamp(0, limit - 1);
        (start, end.clamp(start + 1, limit) - start)
    };
    let (x, w) = cut(popup.anchor.x, popup.anchor.w, parent.0);
    let (y, h) = cut(popup.anchor.y, popup.anchor.h, parent.1);
    Placement {
        anchor: Rect { x, y, w, h },
        edge: popup.edge,
        offset: match popup.edge {
            Edge::Left => (-popup.gap, 0),
            Edge::Right => (popup.gap, 0),
            Edge::Top => (0, -popup.gap),
            Edge::Bottom => (0, popup.gap),
        },
        size: (popup.width as i32, popup.height as i32),
    }
}

/// `xdg_wm_base`. SCTK's `XdgShell` also wants handlers for toplevel windows.
#[derive(Clone)]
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

impl Placement {
    fn positioner(&self, base: &WmBase) -> Result<XdgPositioner, String> {
        let positioner = XdgPositioner::new(base).map_err(|e| e.to_string())?;
        let (anchor, gravity, flip) = match self.edge {
            Edge::Left => (
                PositionerAnchor::Left,
                Gravity::Left,
                ConstraintAdjustment::FlipX,
            ),
            Edge::Right => (
                PositionerAnchor::Right,
                Gravity::Right,
                ConstraintAdjustment::FlipX,
            ),
            Edge::Top => (
                PositionerAnchor::Top,
                Gravity::Top,
                ConstraintAdjustment::FlipY,
            ),
            Edge::Bottom => (
                PositionerAnchor::Bottom,
                Gravity::Bottom,
                ConstraintAdjustment::FlipY,
            ),
        };
        let rect = self.anchor;
        positioner.set_size(self.size.0, self.size.1);
        positioner.set_anchor_rect(rect.x, rect.y, rect.w, rect.h);
        positioner.set_anchor(anchor);
        positioner.set_gravity(gravity);
        positioner.set_offset(self.offset.0, self.offset.1);
        positioner.set_constraint_adjustment(
            flip | ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY,
        );
        if positioner.version() >= 3 {
            positioner.set_reactive();
        }
        Ok(positioner)
    }
}

/// The popup on screen.
struct Open {
    popup: OpenPopup,
    surface: WlSurface,
    parent: WlSurface,
    /// From the parent's top left corner to the popup's.
    offset: (i32, i32),
    /// What the parent does for the popup. Not `None`: the parent's keyboard input is the popup's.
    keyboard: KeyboardInteractivity,
    /// Destroyed with it.
    catchers: Vec<Catcher>,
}

/// The popups' state in the [`App`].
#[derive(Default)]
pub(crate) struct Popups {
    queue: Queue,
    /// Bound for the first popup.
    base: Option<WmBase>,
    open: Option<Open>,
    /// What `shell.popup` last said.
    published: Option<PopupState>,
    reposition_token: u32,
}

impl Popups {
    pub fn register(&mut self, broker: &mut Broker) -> Result<(), SchemaError> {
        register(broker, &self.queue)?;
        self.publish(broker);
        Ok(())
    }

    /// Say on `shell.popup` what is open, if that changed. Returns whether it did.
    pub fn publish(&mut self, broker: &mut Broker) -> bool {
        let open = self.open.as_ref().map(|open| &open.popup);
        let published = self.published.as_ref();
        if published.is_some_and(|published| published.open.as_ref() == open) {
            return false;
        }
        let state = PopupState {
            open: open.cloned(),
        };
        if let Err(err) = broker.publish(CHANNEL, json!(state)) {
            tracing::warn!("publishing {CHANNEL}: {err}");
        }
        self.published = Some(state);
        true
    }

    /// Where keyboard input for `surface` goes: to the popup, if `surface` holds the keyboard
    /// for it.
    pub fn keyboard_target<'a>(&'a self, surface: &'a WlSurface) -> &'a WlSurface {
        match &self.open {
            Some(open) if open.parent == *surface && takes_keys(open.keyboard) => &open.surface,
            _ => surface,
        }
    }

    /// Where `target` is on `surface`, given that it gets that surface's keyboard input.
    pub fn keyboard_offset(&self, surface: &WlSurface) -> (i32, i32) {
        let open = self.open.as_ref();
        open.filter(|_| self.keyboard_target(surface) != surface)
            .map_or((0, 0), |open| open.offset)
    }

    fn catcher(&self, surface: &WlSurface) -> Option<usize> {
        let mut catchers = self.open.as_ref()?.catchers.iter();
        catchers.position(|c| c.layer.wl_surface() == surface)
    }
}

fn takes_keys(mode: KeyboardInteractivity) -> bool {
    mode != KeyboardInteractivity::None
}

/// The Wayland role of a [`ShellSurface`]. Layer requests mean nothing to the other two.
pub(crate) enum Role {
    Layer(LayerSurface),
    Popup(Popup),
    /// See [`crate::lock`].
    Lock(SessionLockSurface),
}

impl Role {
    pub fn wl_surface(&self) -> &WlSurface {
        match self {
            Role::Layer(layer) => layer.wl_surface(),
            Role::Popup(popup) => popup.wl_surface(),
            Role::Lock(lock) => lock.wl_surface(),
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

    pub fn is_lock(&self) -> bool {
        matches!(self, Role::Lock(_))
    }
}

/// A transparent surface over the free part of an output, below the popup: one pixel, stretched
/// by a viewport. A press on it is a press outside. The press ends here, so the window below
/// doesn't get it. Panels that reserve space stay uncovered and keep theirs. Needs
/// `wp_viewporter`; without it nothing dismisses the popup.
struct Catcher {
    output: WlOutput,
    /// Goes before the surface it belongs to.
    scale: SurfaceScale,
    layer: LayerSurface,
    buffer: Buffer,
    /// Backs `buffer`.
    _pool: SlotPool,
}

impl Catcher {
    fn new(app: &App, layer: Layer, output: WlOutput) -> Option<Self> {
        let globals = app.fractional.as_ref()?;
        let mut pool = SlotPool::new(4, &app.shm).ok()?;
        let (buffer, canvas) = pool.create_buffer(1, 1, 4, Format::Argb8888).ok()?;
        canvas.fill(0);
        let layer = app.layer_shell.create_layer_surface(
            &app.qh,
            app.compositor.create_surface(&app.qh),
            layer,
            Some(CATCHER_NAMESPACE),
            Some(&output),
        );
        layer.set_anchor(Anchor::all());
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        Some(Self {
            output,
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

impl App {
    /// Apply the queued popup commands and answer them. Returns whether there were any.
    pub(crate) fn run_popups(&mut self, broker: &mut Broker) -> bool {
        let mut ran = false;
        loop {
            let next = self.popups.queue.borrow_mut().pop_front();
            let Some((request, command)) = next else {
                return ran;
            };
            ran = true;
            let result = match command {
                Command::Open(args) => self.want_popup(args, false).map(|_| json!({ "ok": true })),
                Command::Toggle(args) => self
                    .want_popup(args, true)
                    .map(|open| json!(PopupToggleReply { open })),
                Command::Resize(PopupResizeArgs {
                    name,
                    width,
                    height,
                }) => {
                    let open = self.popups.open.as_ref().map(|open| &open.popup);
                    let args = open
                        .filter(|open| open.name == name)
                        .map(|open| resized(open, width, height));
                    match args {
                        Some(args) => self.want_popup(args, false).map(|_| json!({ "ok": true })),
                        None => Ok(json!({ "ok": false })),
                    }
                }
                Command::Close(PopupCloseArgs { name }) => {
                    let open = self.popups.open.as_ref();
                    let ours = open.is_some_and(|open| {
                        name.as_ref().is_none_or(|name| *name == open.popup.name)
                    });
                    if ours {
                        self.close_popup("asked to");
                    }
                    Ok(json!({ "ok": ours }))
                }
            };
            // Whoever asked knows the new state before the answer.
            self.popups.publish(broker);
            broker.complete(request, result);
        }
    }

    /// Open, move or, if `toggle`, close. Returns whether the popup is open now. After an error
    /// about the arguments a popup that was open still is.
    fn want_popup(&mut self, args: PopupArgs, toggle: bool) -> Result<bool, ErrorPayload> {
        let invalid = |message| ErrorPayload {
            code: ErrorCode::InvalidPayload,
            message,
        };
        let internal = |message| ErrorPayload {
            code: ErrorCode::Internal,
            message,
        };
        let (parent, wanted) = self.resolve_popup(args).map_err(invalid)?;
        let open = self.popups.open.as_ref().map(|open| &open.popup);
        match step(open, &wanted, toggle) {
            Step::Close => {
                self.close_popup("toggled");
                return Ok(false);
            }
            Step::Keep => {
                if let Some(open) = &mut self.popups.open {
                    open.popup = wanted;
                }
            }
            Step::Move => self.move_popup(&parent, wanted).map_err(internal)?,
            Step::Open => self.open_popup(&parent, wanted).map_err(internal)?,
        }
        Ok(true)
    }

    /// Find the surfaces `args` names. Returns the parent's.
    fn resolve_popup(&self, mut args: PopupArgs) -> Result<(WlSurface, OpenPopup), String> {
        let config = self.configs.iter().find(|c| c.spec.name == args.name);
        let config = config.ok_or_else(|| format!("no surface {:?} in shell.toml", args.name))?;
        let table = (config.spec.width, config.spec.height);
        let mut others = self.surfaces.iter().filter(|s| !s.role().is_popup());
        if others.any(|s| s.name() == args.name && !s.is_hidden()) {
            return Err(format!(
                "surface {:?} is on screen on its own: a popup's table needs visible = false",
                args.name
            ));
        }
        let named = |s: &&ShellSurface| s.name() == args.parent;
        if self
            .surfaces
            .iter()
            .filter(named)
            .any(|s| s.role().is_popup())
        {
            return Err(format!(
                "{:?} is a popup itself, and popups can't be nested",
                args.parent
            ));
        }
        if args.monitor.is_none()
            && let Some(open) = &self.popups.open
            && (&open.popup.name, &open.popup.parent) == (&args.name, &args.parent)
        {
            args.monitor.clone_from(&open.popup.monitor);
        }
        let monitor = args.monitor.as_deref();
        let parent = self
            .surfaces
            .iter()
            .filter(named)
            .find(|s| s.is_shown() && (monitor.is_none() || s.output_name() == monitor))
            .ok_or_else(|| {
                let on = monitor.map_or(String::new(), |monitor| format!(" on {monitor:?}"));
                format!("no surface {:?} on screen{on} to open from", args.parent)
            })?;
        let monitor = parent.output_name().map(str::to_owned);
        let surface = parent.wl_surface().clone();
        Ok((surface, resolve(args, table, monitor)?))
    }

    /// `xdg_wm_base`, bound the first time.
    fn wm_base(&mut self) -> Result<WmBase, String> {
        if let Some(base) = &self.popups.base {
            return Ok(base.clone());
        }
        let base = self
            .registry_state
            .bind_one(&self.qh, 1..=6, WmBaseData)
            .map_err(|e| format!("popups need xdg_wm_base: {e}"))?;
        Ok(self.popups.base.insert(WmBase(base)).clone())
    }

    fn open_popup(&mut self, parent: &WlSurface, popup: OpenPopup) -> Result<(), String> {
        let base = self.wm_base()?;
        self.close_popup("another one opens");
        let index = self.surface_index(parent).ok_or("the parent is gone")?;
        let shown = &self.surfaces[index];
        let Role::Layer(layer) = shown.role() else {
            return Err("the parent is not a layer surface".into());
        };
        let config = self.configs.iter().find(|c| c.spec.name == popup.name);
        let mut spec = config.ok_or("the popup's table is gone")?.spec.clone();
        (spec.width, spec.height) = (popup.width, popup.height);

        let mut catchers = Vec::new();
        if popup.dismiss {
            let below = shown.spec().layer;
            let outputs = self.output_state.outputs();
            catchers.extend(outputs.filter_map(|output| Catcher::new(self, below, output)));
            if catchers.is_empty() {
                tracing::warn!(
                    "popup {:?}: a press outside can't close it here",
                    popup.name
                );
            }
        }
        let positioner = placement(&popup, shown.size()).positioner(&base)?;
        let surface = self.compositor.create_surface(&self.qh);
        let xdg = Popup::from_surface(None, &positioner, &self.qh, surface, &base)
            .map_err(|e| e.to_string())?;
        layer.get_popup(xdg.xdg_popup());
        let output = shown.shown_output().cloned();
        let output_name = shown.output_name().map(str::to_owned);
        let role = Role::Popup(xdg);
        let shown = ShellSurface::with_role(self, spec, output, output_name, role);
        let surface = shown.wl_surface().clone();
        self.surfaces.push(shown);
        tracing::debug!("popup {:?} opens on {:?}", popup.name, popup.parent);
        self.popups.open = Some(Open {
            popup,
            surface,
            parent: parent.clone(),
            offset: (0, 0),
            keyboard: KeyboardInteractivity::None,
            catchers,
        });
        self.sync_popup();
        Ok(())
    }

    fn move_popup(&mut self, parent: &WlSurface, wanted: OpenPopup) -> Result<(), String> {
        let base = self.wm_base()?;
        let size = self
            .surface_index(parent)
            .map(|index| self.surfaces[index].size())
            .ok_or("the parent is gone")?;
        let open = self.popups.open.as_mut().ok_or("no popup is open")?;
        let mut surfaces = self.surfaces.iter_mut();
        let shown = surfaces
            .find(|s| *s.wl_surface() == open.surface)
            .ok_or("the popup is gone")?;
        let Role::Popup(xdg) = shown.role() else {
            return Err("the popup is not an xdg_popup".into());
        };
        if xdg.xdg_popup().version() < 3 {
            return self.open_popup(parent, wanted);
        }
        let positioner = placement(&wanted, size).positioner(&base)?;
        self.popups.reposition_token = self.popups.reposition_token.wrapping_add(1);
        xdg.reposition(&positioner, self.popups.reposition_token);
        shown.set_spec_size((wanted.width, wanted.height));
        open.popup = wanted;
        Ok(())
    }

    /// Close the popup, if one is open. The next [`Popups::publish`] says so.
    pub(crate) fn close_popup(&mut self, why: &str) {
        // While the popup is there, so the compositor sees who had the keyboard.
        self.set_popup_keyboard(KeyboardInteractivity::None);
        let Some(open) = self.popups.open.take() else {
            return;
        };
        tracing::debug!("popup {:?} closes: {why}", open.popup.name);
        if let Some(index) = self.surface_index(&open.surface) {
            self.remove_surface(index);
        }
    }

    /// `surface` is about to be destroyed or unmapped. If it is the popup's parent, the popup
    /// goes first: the protocol asks for that order.
    pub(crate) fn popup_leaves(&mut self, surface: &WlSurface) {
        let open = self.popups.open.as_ref();
        if open.is_some_and(|open| open.parent == *surface) {
            self.close_popup("its parent left");
        } else if open.is_some_and(|open| open.surface == *surface) {
            self.close_popup("its surface was removed");
        }
    }

    /// Follow what happened to the popup's surfaces: a parent that stopped after too many
    /// crashes takes the popup with it, and the popup's keyboard mode can change.
    pub(crate) fn sync_popup(&mut self) {
        let Some(open) = &self.popups.open else {
            return;
        };
        let find = |surface| self.surface_index(surface).map(|i| &self.surfaces[i]);
        if find(&open.parent).is_none_or(ShellSurface::is_stopped) {
            self.close_popup("its parent stopped");
            return;
        }
        let mode = find(&open.surface).map_or(KeyboardInteractivity::None, ShellSurface::keyboard);
        self.set_popup_keyboard(mode);
    }

    /// Have the parent ask for the keyboard as `mode` says, for the popup.
    fn set_popup_keyboard(&mut self, mode: KeyboardInteractivity) {
        let Some(open) = &self.popups.open else {
            return;
        };
        if open.keyboard == mode {
            return;
        }
        let parent = open.parent.clone();
        if takes_keys(open.keyboard) != takes_keys(mode) {
            // The input method moves to another page's field. Nothing it was composing goes along.
            let text_input = self.text_input.as_ref();
            if text_input.is_some_and(|text| text.surface.as_ref() == Some(&parent)) {
                self.apply_ime(&Edit::default());
                if let Some(text_input) = &mut self.text_input {
                    text_input.session.enter();
                }
            }
        }
        if let Some(open) = &mut self.popups.open {
            open.keyboard = mode;
        }
        if let Some(index) = self.surface_index(&parent) {
            self.surfaces[index].lend_keyboard(mode);
        }
    }

    /// Whether `surface` is a catcher. A press on it closes the popup.
    pub(crate) fn catcher_input(&mut self, surface: &WlSurface, pressed: bool) -> bool {
        let caught = self.popups.catcher(surface).is_some();
        if caught && pressed {
            self.close_popup("a press outside");
        }
        caught
    }

    pub(crate) fn configure_catcher(&self, surface: &WlSurface, size: (u32, u32)) -> bool {
        let index = self.popups.catcher(surface);
        if let (Some(index), Some(open)) = (index, &self.popups.open) {
            open.catchers[index].configure(size);
        }
        index.is_some()
    }

    /// The compositor closed a layer surface. Returns whether it was a catcher.
    pub(crate) fn catcher_closed(&mut self, surface: &WlSurface) -> bool {
        let index = self.popups.catcher(surface);
        if let (Some(index), Some(open)) = (index, &mut self.popups.open) {
            open.catchers.remove(index);
        }
        index.is_some()
    }

    /// An open popup that a press outside closes has a catcher on every output, except `gone`,
    /// the one being removed.
    pub(crate) fn sync_catchers(&mut self, gone: Option<&WlOutput>) {
        let Some(open) = self.popups.open.as_ref().filter(|open| open.popup.dismiss) else {
            return;
        };
        let Some(parent) = self.surface_index(&open.parent) else {
            return;
        };
        let below = self.surfaces[parent].spec().layer;
        let covered = |output: &WlOutput| open.catchers.iter().any(|c| c.output == *output);
        let new: Vec<_> = self
            .output_state
            .outputs()
            .filter(|output| Some(output) != gone && !covered(output))
            .filter_map(|output| Catcher::new(self, below, output))
            .collect();
        if let Some(open) = &mut self.popups.open {
            open.catchers.retain(|c| Some(&c.output) != gone);
            open.catchers.extend(new);
        }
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
        if let Some(open) = &mut self.popups.open
            && open.surface == *popup.wl_surface()
        {
            open.offset = config.position;
        }
        tracing::debug!(
            "popup {:?} configure: {}x{} at {:?} from the parent",
            config.kind,
            config.width,
            config.height,
            config.position
        );
        let size = (config.width.max(0) as u32, config.height.max(0) as u32);
        self.configure_surface(popup.wl_surface(), size);
    }

    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        let open = self.popups.open.as_ref();
        if open.is_some_and(|open| open.surface == *popup.wl_surface()) {
            self.close_popup("the compositor dismissed it");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use splinter_ipc::Envelope;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    fn args() -> PopupArgs {
        serde_json::from_value(json!({
            "name": "menu", "parent": "bar", "anchor": { "x": 10, "y": 20, "w": 28, "h": 28 },
        }))
        .unwrap()
    }

    fn popup() -> OpenPopup {
        resolve(args(), (200, 90), Some("DP-1".into())).unwrap()
    }

    #[test]
    fn missing_arguments_are_filled_in() {
        let popup = popup();
        assert_eq!((popup.width, popup.height), (200, 90));
        assert_eq!(popup.monitor.as_deref(), Some("DP-1"));
        assert_eq!((popup.edge, popup.gap), (Edge::Bottom, 0));
        assert!(popup.dismiss);
        assert_eq!(popup.data, Value::Null);
    }

    #[test]
    fn the_state_sent_back_changes_nothing() {
        let open = popup();
        let again: PopupArgs = serde_json::from_value(json!(open)).unwrap();
        let again = resolve(again, (1, 1), open.monitor.clone()).unwrap();
        assert_eq!(again, open);
        assert_eq!(step(Some(&open), &again, false), Step::Keep);
    }

    #[test]
    fn a_resize_keeps_everything_but_the_size() {
        let open = OpenPopup {
            edge: Edge::Right,
            gap: 8,
            dismiss: false,
            data: json!({ "show": "audio" }),
            ..popup()
        };
        let args = resized(&open, 300, 120);
        let wanted = resolve(args, (1, 1), open.monitor.clone()).unwrap();
        assert_eq!((wanted.width, wanted.height), (300, 120));
        assert_eq!(step(Some(&open), &wanted, false), Step::Move);
        let back = OpenPopup {
            width: 300,
            height: 120,
            ..open.clone()
        };
        assert_eq!(wanted, back);
        assert_eq!(step(Some(&back), &wanted, false), Step::Keep);
        assert!(resolve(resized(&open, 0, 5), (1, 1), None).is_err());
    }

    #[test]
    fn sizes_the_protocol_refuses_are_errors() {
        let sized = |width, table| {
            let args = PopupArgs { width, ..args() };
            resolve(args, table, None).map(|popup| popup.width)
        };
        assert_eq!(sized(Some(5), (0, 9)), Ok(5));
        assert!(sized(None, (0, 9)).unwrap_err().contains("shell.toml"));
        assert!(sized(Some(0), (9, 9)).is_err());
        assert!(sized(Some(MAX_PIXELS + 1), (9, 9)).is_err());
        assert!(sized(Some(u32::MAX), (9, 9)).is_err());
    }

    #[test]
    fn opening_an_open_popup_moves_it() {
        let open = popup();
        assert_eq!(step(None, &open, false), Step::Open);
        let elsewhere = OpenPopup {
            anchor: rect(10, 60, 28, 28),
            data: json!("battery"),
            ..open.clone()
        };
        let larger = OpenPopup {
            height: 300,
            ..open.clone()
        };
        for wanted in [&elsewhere, &larger] {
            assert_eq!(step(Some(&open), wanted, false), Step::Move);
        }
        let relabelled = OpenPopup {
            data: json!("battery"),
            ..open.clone()
        };
        assert_eq!(step(Some(&open), &relabelled, false), Step::Keep);
    }

    #[test]
    fn another_parent_or_popup_opens_anew() {
        let open = popup();
        let monitor = OpenPopup {
            monitor: Some("DP-2".into()),
            ..open.clone()
        };
        let parent = OpenPopup {
            parent: "dock".into(),
            ..open.clone()
        };
        let name = OpenPopup {
            name: "tray".into(),
            ..open.clone()
        };
        let dismiss = OpenPopup {
            dismiss: false,
            ..open.clone()
        };
        for wanted in [&monitor, &parent, &name, &dismiss] {
            assert_eq!(step(Some(&open), wanted, false), Step::Open);
        }
        assert_eq!(step(Some(&open), &monitor, true), Step::Open);
    }

    #[test]
    fn toggle_closes_only_what_it_would_open() {
        let open = popup();
        assert_eq!(step(None, &open, true), Step::Open);
        // The page made itself larger since.
        let grown = OpenPopup {
            height: 300,
            ..open.clone()
        };
        assert_eq!(step(Some(&grown), &open, true), Step::Close);
        let other_icon = OpenPopup {
            anchor: rect(10, 60, 28, 28),
            ..open.clone()
        };
        assert_eq!(step(Some(&grown), &other_icon, true), Step::Move);
        let other_content = OpenPopup {
            data: json!("battery"),
            ..open.clone()
        };
        assert_eq!(step(Some(&open), &other_content, true), Step::Keep);
    }

    #[test]
    fn the_anchor_stays_on_the_parent() {
        let parent = (48, 1000);
        let at = |anchor| {
            let popup = OpenPopup { anchor, ..popup() };
            placement(&popup, parent).anchor
        };
        assert_eq!(at(rect(10, 20, 28, 28)), rect(10, 20, 28, 28));
        // Empty and negative sizes become a point.
        assert_eq!(at(rect(10, 20, 0, 0)), rect(10, 20, 1, 1));
        assert_eq!(at(rect(10, 20, -5, -5)), rect(10, 20, 1, 1));
        // Partly and fully outside.
        assert_eq!(at(rect(-10, 990, 100, 100)), rect(0, 990, 48, 10));
        assert_eq!(at(rect(500, -500, 10, 10)), rect(47, 0, 1, 1));
        let (min, max) = (i32::MIN, i32::MAX);
        assert_eq!(at(rect(min, min, min, min)), rect(0, 0, 1, 1));
        assert_eq!(at(rect(max, max, max, max)), rect(47, 999, 1, 1));
        assert_eq!(at(rect(0, 0, max, max)), rect(0, 0, 48, 1000));
        let unsized_parent = placement(&popup(), (0, 0));
        assert_eq!(unsized_parent.anchor, rect(0, 0, 1, 1));
    }

    #[test]
    fn the_gap_goes_away_from_the_anchor() {
        let offset = |edge, gap| {
            let args = PopupArgs {
                edge: Some(edge),
                gap: Some(gap),
                ..args()
            };
            placement(&resolve(args, (9, 9), None).unwrap(), (48, 48)).offset
        };
        assert_eq!(offset(Edge::Right, 8), (8, 0));
        assert_eq!(offset(Edge::Left, 8), (-8, 0));
        assert_eq!(offset(Edge::Top, 8), (0, -8));
        assert_eq!(offset(Edge::Bottom, 8), (0, 8));
        let max = MAX_PIXELS as i32;
        assert_eq!(offset(Edge::Left, i32::MIN), (max, 0));
    }

    #[test]
    fn commands_queue_in_order_and_bad_ones_fail() {
        let mut broker = Broker::new();
        let mut popups = Popups::default();
        popups.register(&mut broker).unwrap();
        assert_eq!(broker.last_value(CHANNEL), Some(&json!({ "open": null })));
        assert!(!popups.publish(&mut broker), "nothing changed");

        let client = broker.connect();
        let mut send = |channel: &str, payload: Value| {
            let command = json!({
                "v": 1, "type": "command", "id": channel, "channel": channel, "payload": payload,
            });
            let envelope: Envelope = serde_json::from_value(command).unwrap();
            broker.handle(client, envelope).unwrap();
        };
        send("shell.popup.toggle", json!(args()));
        send("shell.popup.open", json!({ "name": "menu" }));
        send(
            "shell.popup.resize",
            json!({ "name": "menu", "width": 9, "height": 8 }),
        );
        send("shell.popup.close", json!({}));
        let queue = popups.queue.borrow();
        let commands: Vec<_> = queue.iter().map(|(_, command)| command.clone()).collect();
        let close = Command::Close(PopupCloseArgs { name: None });
        let resize = Command::Resize(PopupResizeArgs {
            name: "menu".into(),
            width: 9,
            height: 8,
        });
        assert_eq!(commands, [Command::Toggle(args()), resize, close]);
        let refused = broker.drain_one().unwrap().envelope;
        assert_eq!(refused.payload["code"], "invalid_payload");
    }
}
