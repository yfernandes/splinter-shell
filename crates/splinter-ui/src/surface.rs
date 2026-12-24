//! One surface with its own document, JS context and renderer.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blitz_dom::BaseDocument;
use blitz_traits::events::UiEvent;
use blitz_traits::shell::{ColorScheme, Viewport};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
    reexports::client::{Proxy, QueueHandle, protocol::wl_output, protocol::wl_surface},
    shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface},
};
use splinter_ipc::Envelope;
use splinter_ipc::broker::ClientId;

use crate::app::{App, AppConfig};
use crate::backend::{Backend, SurfaceHandle};
use crate::crash::{self, Crash, CrashCount, CrashKind, Limits, Verdict, error_page};
use crate::fractional::SurfaceScale;
use crate::frames::{Frame, FrameStats};
use crate::ime::{Edit, Field};
use crate::input::{Clock, CursorIcon, ShellBridge};
use crate::js::{Bus, JsPage, new_document, transformed_rect};
use crate::popup::Role;
use crate::reload::PageSource;
use crate::scale::{Mode, Scale};
use crate::surface_commands::{Change, InputRect, clip_input, clip_rects};
use crate::timers::{Backoff, FrameCallback};

/// What a layer surface is: its place on the output and how it takes input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceSpec {
    /// The name `start` gets, so the shell knows what to mount. Also names it in the logs.
    pub name: String,
    /// The layer-shell namespace, which compositor rules match on.
    pub namespace: String,
    pub layer: Layer,
    pub anchor: Anchor,
    /// Logical pixels. 0 stretches between two opposite anchors.
    pub width: u32,
    /// Logical pixels. 0 stretches between two opposite anchors.
    pub height: u32,
    /// Space to reserve along the anchored edge. 0 reserves none, -1 ignores what others reserve.
    pub exclusive_zone: i32,
    pub keyboard: KeyboardInteractivity,
    pub input: InputRegion,
}

/// Where a surface takes pointer input. Everything else goes to whatever is below it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum InputRegion {
    /// The whole surface.
    #[default]
    Full,
    /// Nowhere.
    None,
    /// The boxes of the elements that match this CSS selector, where CSS transforms put them.
    /// They are measured again for each painted frame, so the region follows animations.
    Elements(String),
    /// Fixed boxes in surface coordinates, clipped to the surface. Set at runtime by
    /// `shell.surface.set_input_region`.
    Rects(Vec<InputRect>),
}

impl SurfaceSpec {
    /// A lock surface. The compositor gives it the size and the keyboard; the layer-shell fields are
    /// never sent.
    pub(crate) fn lock(name: String) -> Self {
        Self {
            name,
            namespace: String::new(),
            layer: Layer::Overlay,
            anchor: Anchor::all(),
            width: 0,
            height: 0,
            exclusive_zone: 0,
            keyboard: KeyboardInteractivity::Exclusive,
            input: InputRegion::Full,
        }
    }

    /// Reject what the compositor would answer with a protocol error, which ends the connection
    /// and every surface on it.
    /// `layer_shell` is the version of `zwlr_layer_shell_v1` in use.
    pub(crate) fn check(&self, layer_shell: u32) -> Result<(), String> {
        if self.keyboard == KeyboardInteractivity::OnDemand && layer_shell < 4 {
            return Err(format!(
                "surface {}: on-demand keyboard focus needs version 4 of zwlr_layer_shell_v1, \
                 the compositor has {layer_shell}",
                self.name
            ));
        }
        for (size, axis, edges) in [
            (self.width, "width", Anchor::LEFT | Anchor::RIGHT),
            (self.height, "height", Anchor::TOP | Anchor::BOTTOM),
        ] {
            if size == 0 && !self.anchor.contains(edges) {
                return Err(format!(
                    "surface {}: {axis} 0 needs anchors on both sides",
                    self.name
                ));
            }
        }
        Ok(())
    }

    /// The size to draw at when the compositor suggests `suggested`. A zero there means the size
    /// is ours to pick. Along a stretched axis we have none to offer, so there is no usable
    /// surface yet.
    fn size(&self, suggested: (u32, u32)) -> Option<(u32, u32)> {
        let pick = |suggested, own| if suggested == 0 { own } else { suggested };
        let (width, height) = (
            pick(suggested.0, self.width),
            pick(suggested.1, self.height),
        );
        (width > 0 && height > 0).then_some((width, height))
    }
}

/// The mode that asks for the keyboard more.
fn stronger(a: KeyboardInteractivity, b: KeyboardInteractivity) -> KeyboardInteractivity {
    let rank = |mode| match mode {
        KeyboardInteractivity::Exclusive => 2,
        KeyboardInteractivity::OnDemand => 1,
        _ => 0,
    };
    if rank(a) >= rank(b) { a } else { b }
}

fn input_rects(input: &InputRegion, page: &JsPage, width: u32, height: u32) -> Vec<InputRect> {
    match input {
        InputRegion::Full => vec![(0, 0, width as i32, height as i32)],
        InputRegion::None => Vec::new(),
        InputRegion::Elements(selector) => {
            let doc = page.doc.borrow();
            // `start_page` checked that the selector parses.
            let nodes = doc.query_selector_all(selector).unwrap_or_default();
            let rects = nodes
                .into_iter()
                .filter_map(|id| transformed_rect(&doc, id));
            clip_rects(rects, width, height)
        }
        InputRegion::Rects(rects) => clip_input(rects, width, height),
    }
}

pub(crate) struct ShellSurface {
    spec: SurfaceSpec,
    pub output: Option<wl_output::WlOutput>,
    output_name: Option<String>,
    /// Entered around every call into the page, so its errors name the surface.
    span: tracing::Span,
    clock: Rc<Clock>,
    bus: Rc<Bus>,
    pub bridge: Arc<ShellBridge>,
    pub cursor: CursorIcon,
    dirty: bool,
    /// JS got a bus message since the last [`finish_bus`](Self::finish_bus).
    received: bool,
    callback: FrameCallback,
    input_rects: Option<Vec<InputRect>>,
    timer_backoff: Backoff,
    frame_backoff: Backoff,
    /// Frames presented so far.
    pub frames: u64,
    stats: Option<FrameStats>,
    /// When the previous frame callback ran, if it painted.
    last_frame: Option<Duration>,

    // Drop the renderer before destroying its Wayland surface.
    backend: Backend,
    /// Created on the first configure.
    page: Option<JsPage>,
    /// The core's error page, once the script crashed too often. Replaces `page`.
    stopped: Option<Rc<RefCell<BaseDocument>>>,
    /// Recent crashes, for deciding when to stop.
    crashes: CrashCount,
    /// A call ran past a limit; [`recover`](Self::recover) rebuilds the page.
    crash: Option<String>,
    limits: Limits,
    /// The keyboard mode the compositor was told.
    keyboard_sent: KeyboardInteractivity,
    /// What the popup on this surface needs of it (see [`lend_keyboard`](Self::lend_keyboard)).
    keyboard_lent: KeyboardInteractivity,
    /// Unmapped by `shell.surface.set_visible`. The document and JS context stay.
    hidden: bool,
    /// The scale the compositor prefers for this surface.
    scale: Scale,
    mode: Mode,
    /// The output the compositor last said the surface is on.
    entered: Option<wl_output::WlOutput>,
    /// Destroyed before the surface.
    scale_objects: Option<SurfaceScale>,
    /// A layer surface, an `xdg_popup` or a lock surface.
    role: Role,
    /// Logical pixels.
    width: u32,
    height: u32,
}

impl ShellSurface {
    pub fn new(
        app: &App,
        spec: SurfaceSpec,
        output: Option<wl_output::WlOutput>,
        output_name: Option<String>,
    ) -> Self {
        let role = Role::Layer(Self::layer_role(app, &spec, output.as_ref()));
        Self::with_role(app, spec, output, output_name, role)
    }

    /// A layer surface as `spec` says, not committed yet.
    pub fn layer_role(
        app: &App,
        spec: &SurfaceSpec,
        output: Option<&wl_output::WlOutput>,
    ) -> LayerSurface {
        let layer = app.layer_shell.create_layer_surface(
            &app.qh,
            app.compositor.create_surface(&app.qh),
            spec.layer,
            Some(spec.namespace.clone()),
            output,
        );
        layer.set_anchor(spec.anchor);
        layer.set_size(spec.width, spec.height);
        layer.set_exclusive_zone(spec.exclusive_zone);
        layer.set_keyboard_interactivity(spec.keyboard);
        layer
    }

    /// The initial commit of `role`, and everything drawn on it.
    pub fn with_role(
        app: &App,
        spec: SurfaceSpec,
        output: Option<wl_output::WlOutput>,
        output_name: Option<String>,
        role: Role,
    ) -> Self {
        let scale_objects = app
            .fractional
            .as_ref()
            .map(|globals| globals.attach(role.wl_surface(), &app.qh));
        let scale = app.initial_scale(output.as_ref());
        // A lock surface gets its first configure without asking, and a commit before that is a
        // protocol error.
        if !role.is_lock() {
            role.commit();
        }

        // At the error level, so a stricter log filter still names the surface.
        let span = tracing::error_span!(
            "surface",
            name = %spec.name,
            output = output_name.as_deref().map(tracing::field::display),
        );
        Self {
            keyboard_sent: spec.keyboard,
            keyboard_lent: KeyboardInteractivity::None,
            spec,
            output,
            output_name,
            span,
            clock: app.clock.clone(),
            bus: app.bus.clone(),
            bridge: Arc::new(ShellBridge::default()),
            cursor: CursorIcon::Default,
            dirty: false,
            received: false,
            callback: FrameCallback::default(),
            input_rects: None,
            timer_backoff: Backoff::default(),
            frame_backoff: Backoff::default(),
            frames: 0,
            stats: app.config.frame_stats.then(FrameStats::default),
            last_frame: None,
            backend: Backend::new(app.config.renderer, &app.shm, role.wl_surface()),
            page: None,
            stopped: None,
            crashes: CrashCount::default(),
            crash: None,
            limits: Limits::default(),
            hidden: false,
            scale,
            mode: Mode::new(scale_objects.is_some()),
            entered: None,
            scale_objects,
            role,
            width: 0,
            height: 0,
        }
    }

    /// The configured surface name, as `start` gets it.
    pub fn name(&self) -> &str {
        &self.spec.name
    }

    /// The connector of the output it was created for.
    pub fn output_name(&self) -> Option<&str> {
        self.output_name.as_deref()
    }

    pub fn spec(&self) -> &SurfaceSpec {
        &self.spec
    }

    pub fn role(&self) -> &Role {
        &self.role
    }

    /// Logical pixels, 0 until configured.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Whether its script was given up on, with the error page in its place.
    pub fn is_stopped(&self) -> bool {
        self.stopped.is_some()
    }

    /// The keyboard mode of its own page. The error page takes no keys.
    pub fn keyboard(&self) -> KeyboardInteractivity {
        if self.is_stopped() {
            KeyboardInteractivity::None
        } else {
            self.spec.keyboard
        }
    }

    /// Ask for the keyboard at least as much as `mode` does, for the popup on this surface.
    /// `None` goes back to the page's own mode.
    pub fn lend_keyboard(&mut self, mode: KeyboardInteractivity) {
        self.keyboard_lent = mode;
        self.commit_keyboard();
    }

    /// Tell the compositor the keyboard mode, if it changed. Takes effect with the next commit.
    /// Returns whether it did.
    fn update_keyboard(&mut self) -> bool {
        let mode = stronger(self.keyboard(), self.keyboard_lent);
        if mode == self.keyboard_sent {
            return false;
        }
        self.keyboard_sent = mode;
        self.role.set_keyboard_interactivity(mode);
        true
    }

    fn commit_keyboard(&mut self) {
        if self.update_keyboard() && !self.hidden {
            self.role.commit();
        }
    }

    /// Whether it is configured and not hidden.
    pub fn is_shown(&self) -> bool {
        !self.hidden && self.width > 0 && self.height > 0
    }

    /// The size to draw at when the compositor leaves it to us.
    pub fn set_spec_size(&mut self, (width, height): (u32, u32)) {
        (self.spec.width, self.spec.height) = (width, height);
    }

    /// Apply a `shell.surface.*` command. Layer state is double-buffered: while hidden it
    /// waits for the commit that maps the surface again.
    pub fn apply(&mut self, change: &Change, qh: &QueueHandle<App>, compositor: &CompositorState) {
        match change {
            Change::ExclusiveZone(zone) => {
                self.spec.exclusive_zone = *zone;
                self.role.set_exclusive_zone(*zone);
                if !self.hidden {
                    self.role.commit();
                }
            }
            Change::Keyboard(mode) => {
                self.spec.keyboard = *mode;
                self.commit_keyboard();
            }
            Change::InputRegion(rects) => {
                self.spec.input = if rects.is_empty() {
                    InputRegion::None
                } else {
                    InputRegion::Rects(rects.clone())
                };
                // Set with the next present.
                self.input_rects = None;
                self.dirty = true;
                self.schedule(qh, compositor);
            }
            Change::Visible(visible) => self.set_visible(*visible),
        }
    }

    /// Unmap or map again, keeping the page. Unmapping (a null buffer) returns the layer
    /// surface to its state before the first commit; a commit without a buffer brings a new
    /// configure, which presents.
    fn set_visible(&mut self, visible: bool) {
        // A popup is closed instead of hidden. A lock surface without a buffer is a protocol error.
        if visible != self.hidden || !matches!(self.role, Role::Layer(_)) {
            return;
        }
        self.hidden = !visible;
        // A callback still outstanding stays so: the compositor fires it once the surface is
        // mapped again, and asking for another would start a second frame loop.
        let surface = self.role.wl_surface();
        if !visible {
            surface.attach(None, 0, 0);
        }
        self.role.commit();
        tracing::debug!(parent: &self.span, "{}", if visible { "shown" } else { "hidden" });
    }

    pub fn wl_surface(&self) -> &wl_surface::WlSurface {
        self.role.wl_surface()
    }

    pub fn on_configure(
        &mut self,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
        display: NonNull<c_void>,
        config: &AppConfig,
        suggested: (u32, u32),
    ) {
        let Some((width, height)) = self.spec.size(suggested) else {
            return;
        };
        if self.hidden {
            return;
        }
        let (buffer_width, buffer_height) = self.buffer_size((width, height));
        if !config.renderer.supports(buffer_width, buffer_height) {
            tracing::error!(
                parent: &self.span,
                "ignoring a configure for {width}x{height} ({buffer_width}x{buffer_height} \
                 buffer): too large to draw"
            );
            return;
        }

        if !self.backend.is_active() {
            let surface =
                NonNull::new(self.role.wl_surface().id().as_ptr().cast()).expect("null wl_surface");
            let handle = SurfaceHandle { display, surface };
            self.backend.resume(handle, buffer_width, buffer_height);
        }
        self.width = width;
        self.height = height;
        self.apply_scale();

        if self.page.is_none() && self.stopped.is_none() {
            self.start_page(config, qh, compositor);
        }
        self.set_doc_viewport();

        // A configure always presents, even with a frame callback outstanding. That one still
        // arrives, or takes effect with this commit if its own never happened.
        let first = self.frames == 0;
        self.redraw(qh, compositor);

        if first {
            tracing::info!(
                parent: &self.span,
                "first frame after {:.1} ms, {width}x{height} at scale {} ({buffer_width}x{buffer_height}), {}",
                self.clock.elapsed().as_secs_f64() * 1000.0,
                self.effective_scale().factor(),
                self.backend.name(),
            );
        }
    }

    /// The scale drawn at: the preferred one, rounded up to a whole number without a viewport.
    fn effective_scale(&self) -> Scale {
        self.mode.effective(self.scale)
    }

    /// The buffer size, in physical pixels, for a logical size.
    fn buffer_size(&self, logical: (u32, u32)) -> (u32, u32) {
        self.effective_scale().buffer_size(logical)
    }

    /// Size the renderer's buffer for the current logical size and scale, and tell the compositor
    /// how it maps onto the surface. Takes effect with the next commit, the present.
    fn apply_scale(&mut self) {
        let (width, height) = self.buffer_size((self.width, self.height));
        self.backend.set_size(width, height);
        let surface = self.role.wl_surface();
        match &self.scale_objects {
            Some(objects) => objects
                .viewport
                .set_destination(self.width as i32, self.height as i32),
            None => surface.set_buffer_scale(self.mode.buffer_scale(self.scale)),
        }
    }

    /// Give the shown document the buffer size and scale, so it lays out at the logical size.
    fn set_doc_viewport(&self) {
        let Some(doc) = self.shown_doc() else { return };
        let (width, height) = self.buffer_size((self.width, self.height));
        let scale = self.effective_scale().factor() as f32;
        let viewport = Viewport::new(width, height, scale, ColorScheme::Dark);
        doc.borrow_mut().set_viewport(viewport);
    }

    /// Whether the compositor sends this surface a fractional scale. If so, the integer one it
    /// also sends is ignored.
    pub fn has_fractional_scale(&self) -> bool {
        self.scale_objects.is_some()
    }

    /// The output the surface was made for, or the one the compositor put it on.
    pub fn shown_output(&self) -> Option<&wl_output::WlOutput> {
        self.output.as_ref().or(self.entered.as_ref())
    }

    pub fn entered(&mut self, output: &wl_output::WlOutput) {
        self.entered = Some(output.clone());
    }

    /// The compositor prefers a new scale: redraw at it, without waiting for a configure.
    pub fn set_scale(
        &mut self,
        scale: Scale,
        renderer: crate::backend::Renderer,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) {
        if scale == self.scale {
            return;
        }
        let old = self.scale;
        self.scale = scale;
        // Not configured yet, or hidden: the next configure uses it.
        if self.width == 0 || self.height == 0 || !self.backend.is_active() || self.hidden {
            return;
        }
        let (width, height) = self.buffer_size((self.width, self.height));
        if !renderer.supports(width, height) {
            tracing::error!(
                parent: &self.span,
                "ignoring scale {}: a {width}x{height} buffer is too large to draw",
                scale.factor()
            );
            self.scale = old;
            return;
        }
        tracing::info!(
            parent: &self.span,
            "scale {} -> {}, {width}x{height} buffer",
            old.factor(),
            scale.factor()
        );
        self.apply_scale();
        self.set_doc_viewport();
        self.dirty = true;
        // Present now, like a configure: an outstanding callback would otherwise hold it back.
        self.redraw(qh, compositor);
    }

    /// What this surface's page is made from, given the app's bundle and fonts.
    fn page_source<'a>(&'a self, config: &'a AppConfig, scale: f32) -> PageSource<'a> {
        PageSource {
            bus: &self.bus,
            bundle: &config.bundle,
            fonts: config.fonts.as_ref(),
            provider: Some(self.bridge.clone()),
            // The document's viewport is in buffer pixels.
            width: self.buffer_size((self.width, self.height)).0,
            height: self.buffer_size((self.width, self.height)).1,
            scale,
            surface: &self.spec.name,
            output: self.output_name.as_deref(),
            clock: &self.clock,
            limits: self.limits,
            may_close: !self.role.is_lock(),
        }
    }

    /// The document on screen: the page's, or the error page once stopped.
    fn shown_doc(&self) -> Option<Rc<RefCell<BaseDocument>>> {
        match &self.page {
            Some(page) => Some(page.doc.clone()),
            None => self.stopped.clone(),
        }
    }

    /// Mount the shell's UI. If it doesn't start, that is a crash.
    fn start_page(
        &mut self,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) {
        let scale = self.effective_scale().factor() as f32;
        let built = self
            .span
            .in_scope(|| self.page_source(config, scale).build());
        match built {
            Ok(page) => self.fresh_page(page),
            Err(err) => self.crashed(err, true, config, qh, compositor),
        }
    }

    /// Show a page that just started, from a clean slate. The caller presents.
    fn fresh_page(&mut self, page: JsPage) {
        // An old page drops here, after the new one subscribed.
        self.page = Some(page);
        self.stopped = None;
        self.check_input_selector();
        self.update_keyboard();
        self.input_rects = None;
        self.timer_backoff = Backoff::default();
        self.frame_backoff = Backoff::default();
        self.last_frame = None;
        self.dirty = true;
    }

    /// Keep the crash a call into the page reported, for [`recover`](Self::recover).
    fn note_crash(&mut self) {
        if let Some(err) = self.page.as_ref().and_then(JsPage::take_crash) {
            self.crash.get_or_insert(err);
        }
    }

    /// Whether a call into the page crashed since the last [`recover`](Self::recover).
    pub fn has_crashed(&self) -> bool {
        self.crash.is_some()
    }

    /// A page can't close its lock surface: the output would be blank, with nothing to unlock with.
    /// Closing counts as a crash, so the page is rebuilt, or stopped if it keeps doing that.
    pub fn refuse_close(&mut self) {
        if self.role.is_lock()
            && let Err(err) = crash::refuse_closed(self.is_closed())
        {
            self.crash.get_or_insert(err);
        }
    }

    /// Rebuild the page after a crash a call into it reported, or stop.
    pub fn recover(
        &mut self,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) {
        if let Some(err) = self.crash.take() {
            self.crashed(err, false, config, qh, compositor);
        }
    }

    /// Record a crash, then rebuild the page the way dev reload does (so it picks its state up
    /// from the bus), until it starts or there have been too many.
    fn crashed(
        &mut self,
        mut message: String,
        starting: bool,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) {
        let span = self.span.clone();
        let _in_span = span.enter();
        let mut kind = CrashKind::of(&message, starting).unwrap_or(CrashKind::Start);
        loop {
            let crash = Crash::new(self.clock.elapsed(), &self.spec.name, kind, &message);
            let verdict = self.crashes.record(crash.at);
            crash.log(self.crashes.len());
            if verdict == Verdict::Stop {
                self.stop(&crash, config, qh, compositor);
                return;
            }
            let scale = self.effective_scale().factor() as f32;
            match self.page_source(config, scale).build() {
                Ok(page) => {
                    tracing::info!("restarted after the crash");
                    self.fresh_page(page);
                    self.schedule(qh, compositor);
                    return;
                }
                Err(err) => {
                    kind = CrashKind::of(&err, true).unwrap_or(CrashKind::Start);
                    message = err;
                }
            }
        }
    }

    /// Give up on the script: drop the page and draw the error in its place, at the same size,
    /// taking no pointer or keyboard input.
    fn stop(
        &mut self,
        crash: &Crash,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) {
        tracing::error!(
            "stopped after {} crashes in {} s; save a fixed bundle in dev mode to try again",
            crate::crash::MAX_CRASHES,
            crate::crash::WINDOW.as_secs()
        );
        // Leaves the bus.
        self.page = None;
        self.crash = None;
        let (width, height) = self.buffer_size((self.width.max(1), self.height.max(1)));
        let mut doc = new_document(
            width,
            height,
            self.effective_scale().factor() as f32,
            None,
            config.fonts.clone(),
        );
        error_page(&mut doc, crash);
        self.stopped = Some(Rc::new(RefCell::new(doc)));
        self.update_keyboard();
        self.input_rects = None;
        self.dirty = true;
        if self.width > 0 && self.height > 0 {
            self.schedule(qh, compositor);
        }
    }

    /// Forget the crashes and, if the surface stopped, start its script again: the hook for
    /// `splinter-shell ctl reload`. Returns whether it had stopped.
    pub fn retry(
        &mut self,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) -> bool {
        self.crashes.reset();
        if self.stopped.is_none() {
            return false;
        }
        self.span
            .in_scope(|| tracing::info!("trying the stopped script again"));
        self.start_page(config, qh, compositor);
        self.schedule(qh, compositor);
        true
    }

    fn check_input_selector(&mut self) {
        let Some(page) = &self.page else { return };
        if let InputRegion::Elements(selector) = &self.spec.input
            && page.doc.borrow().query_selector_all(selector).is_err()
        {
            tracing::error!("invalid input region selector {selector:?}, using the whole surface");
            self.spec.input = InputRegion::Full;
        }
    }

    /// Dev reload: replace the page with one made from `config`, keeping the Wayland surface.
    /// A new bundle clears the crash count, so a stopped surface tries again. Returns `false`
    /// if the new page didn't start, in which case a running old one stays.
    pub fn reload(
        &mut self,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) -> bool {
        self.crashes.reset();
        self.crash = None;
        // Not configured yet: the first configure starts the new bundle.
        if self.width == 0 || self.height == 0 {
            return true;
        }
        if self.page.is_none() {
            // Stopped: a configured surface gets no new configure, so start here.
            self.start_page(config, qh, compositor);
            self.schedule(qh, compositor);
            return self.stopped.is_none();
        }
        let scale = self.effective_scale().factor() as f32;
        let built = self
            .span
            .in_scope(|| self.page_source(config, scale).build());
        match built {
            Ok(page) => self.fresh_page(page),
            Err(err) => {
                tracing::error!(
                    parent: &self.span,
                    "dev reload failed, keeping the old page: {err}"
                );
                return false;
            }
        }
        self.schedule(qh, compositor);
        true
    }

    /// Match the surface's input region to the page. Applied by the next commit, which is
    /// the present in `redraw`.
    fn update_input_region(&mut self, compositor: &CompositorState) {
        // Stopped: clicks go through to whatever is below.
        let rects = match &self.page {
            Some(page) => input_rects(&self.spec.input, page, self.width, self.height),
            None if self.stopped.is_some() => Vec::new(),
            None => return,
        };
        if self.input_rects.as_ref() == Some(&rects) {
            return;
        }
        let region = Region::new(compositor).expect("wl_compositor missing");
        for &(x, y, width, height) in &rects {
            region.add(x, y, width, height);
        }
        self.role
            .wl_surface()
            .set_input_region(Some(region.wl_region()));
        tracing::debug!(parent: &self.span, "input region {rects:?}");
        self.input_rects = Some(rects);
    }

    /// Ask for a frame callback, unless one is outstanding. The caller commits.
    fn request_frame(&mut self, qh: &QueueHandle<App>) {
        if !self.hidden && self.callback.request() {
            let surface = self.role.wl_surface();
            surface.frame(qh, FrameCallbackData(surface.clone()));
        }
    }

    /// Resolve and present, and ask for a frame callback so the next redraw waits
    /// for the compositor instead of piling presents onto the queue. Returns the time spent
    /// resolving and painting.
    fn redraw(
        &mut self,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) -> (Duration, Duration) {
        let Some(doc) = self.shown_doc().filter(|_| !self.hidden) else {
            return Default::default();
        };
        let started = Instant::now();
        match &self.page {
            Some(page) => self.span.in_scope(|| page.resolve(self.clock.now())),
            None => doc.borrow_mut().resolve_frame(self.clock.now()),
        }
        let resolve = started.elapsed();
        self.update_input_region(compositor);
        self.request_frame(qh);
        self.dirty = false;
        self.frames += 1;

        let started = Instant::now();
        let mut doc = doc.borrow_mut();
        let (width, height) = self.buffer_size((self.width, self.height));
        let scale = self.effective_scale().factor();
        self.backend.render(&mut doc, scale, width, height);
        (resolve, started.elapsed())
    }

    /// The compositor is ready for another frame: run `requestAnimationFrame` callbacks,
    /// then repaint if they, earlier events or a running CSS animation changed anything.
    pub fn on_frame(&mut self, qh: &QueueHandle<App>, compositor: &CompositorState) {
        self.callback.arrived();
        if self.hidden {
            return;
        }
        let Some(page) = self.page.as_mut() else {
            // The error page waits for this callback to show.
            if self.stopped.is_some() && self.dirty {
                self.redraw(qh, compositor);
            }
            return;
        };
        let now = self.clock.now();
        let started = Instant::now();
        if self.frame_backoff.allows(now.since_origin()) {
            let run = self.span.in_scope(|| page.run_frame(now));
            self.dirty |= run.dirty;
            self.frame_backoff.ran(self.clock.elapsed(), run.failed);
        }
        self.note_crash();
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let js = started.elapsed();
        self.dirty |= self.bridge.take_redraw();
        let animating = page.doc.borrow().is_animating();

        // Only count gaps between two painted frames: before an animation's first frame there
        // is nothing on screen to stutter.
        let previous = self.last_frame.take();
        if self.dirty || animating {
            self.last_frame = Some(now.since_origin());
            let (resolve, paint) = self.redraw(qh, compositor);
            if let (Some(stats), Some(previous)) = (&mut self.stats, previous) {
                stats.push(Frame {
                    interval: now.since_origin() - previous,
                    js,
                    resolve,
                    paint,
                });
            }
            return;
        }
        if let Some(summary) = self.stats.as_mut().and_then(FrameStats::finish) {
            tracing::info!(parent: &self.span, "{summary}");
        }
        self.schedule(qh, compositor);
    }

    /// After anything outside a frame touched the page: repaint if it changed, or ask for
    /// a frame callback if only `requestAnimationFrame` is waiting.
    fn schedule(&mut self, qh: &QueueHandle<App>, compositor: &CompositorState) {
        // Hidden: the next configure presents what changed.
        if self.hidden || self.callback.is_pending() {
            return;
        }
        if self.dirty {
            self.redraw(qh, compositor);
        } else if self.page.as_ref().is_some_and(JsPage::wants_frame)
            && self.frame_backoff.allows(self.clock.elapsed())
        {
            self.request_frame(qh);
            self.role.commit();
        }
    }

    pub fn dispatch(
        &mut self,
        event: UiEvent,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) {
        if self.hidden {
            return;
        }
        if let Some(page) = self.page.as_mut() {
            self.dirty |= self.span.in_scope(|| page.handle(event));
            self.note_crash();
        }
        self.dirty |= self.bridge.take_redraw();
        self.schedule(qh, compositor);
    }

    pub fn apply_ime(&mut self, edit: &Edit, qh: &QueueHandle<App>, compositor: &CompositorState) {
        if self.hidden {
            return;
        }
        let now = self.clock.now();
        if let Some(page) = self.page.as_mut() {
            self.dirty |= self.span.in_scope(|| page.apply_ime(edit, now));
            self.note_crash();
        }
        self.dirty |= self.bridge.take_redraw();
        self.schedule(qh, compositor);
    }

    /// The surface's identity on the bus, once its page has used it.
    pub fn bus_client(&self) -> Option<ClientId> {
        self.page.as_ref()?.bus_client()
    }

    /// Hand the page an envelope from the broker. Several can arrive in a turn of the loop, so
    /// call [`finish_bus`](Self::finish_bus) after the last.
    pub fn receive(&mut self, envelope: &Envelope) {
        if let Some(page) = self.page.as_mut() {
            self.dirty |= self.span.in_scope(|| page.receive(envelope));
            self.received = true;
            self.note_crash();
        }
    }

    /// Show what the received envelopes changed, if anything.
    pub fn finish_bus(&mut self, qh: &QueueHandle<App>, compositor: &CompositorState) {
        if std::mem::take(&mut self.received) {
            self.schedule(qh, compositor);
        }
    }

    /// The focused text field, for the input method.
    pub fn text_field(&mut self) -> Option<Field> {
        let page = self.page.as_mut()?;
        self.span.in_scope(|| page.text_field())
    }

    /// Whether JS asked for this surface to be closed.
    pub fn is_closed(&self) -> bool {
        self.page.as_ref().is_some_and(JsPage::is_closed)
    }

    /// When [`run_due`](Self::run_due) has something to do, on the host clock.
    pub fn next_due(&self) -> Option<Duration> {
        let page = self.page.as_ref()?;
        let timer = page.next_timer().map(|wake| self.timer_backoff.due(wake));
        // Otherwise the next frame callback brings the retry.
        let frame = (!self.hidden && page.wants_frame() && !self.callback.is_pending())
            .then(|| self.frame_backoff.retry_at())
            .flatten();
        timer.into_iter().chain(frame).min()
    }

    /// Run the JS timers that are due, and ask for the frame a failed frame hook waits for.
    pub fn run_due(&mut self, qh: &QueueHandle<App>, compositor: &CompositorState) {
        let now = self.clock.elapsed();
        if self.next_due().is_none_or(|due| due > now) {
            return;
        }
        if let Some(page) = self.page.as_mut()
            && let Some(wake) = page.next_timer()
            && self.timer_backoff.due(wake) <= now
        {
            let run = self.span.in_scope(|| page.run_timers());
            self.dirty |= run.dirty;
            self.timer_backoff.ran(self.clock.elapsed(), run.failed);
            self.note_crash();
        }
        self.schedule(qh, compositor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> SurfaceSpec {
        SurfaceSpec {
            name: "bar".into(),
            namespace: "test".into(),
            layer: Layer::Top,
            anchor: Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
            width: 48,
            height: 0,
            exclusive_zone: 48,
            keyboard: KeyboardInteractivity::None,
            input: InputRegion::Full,
        }
    }

    #[test]
    fn a_stretched_axis_needs_both_anchors() {
        assert_eq!(bar().check(4), Ok(()));
        let loose = SurfaceSpec {
            anchor: Anchor::LEFT | Anchor::TOP,
            ..bar()
        };
        assert!(loose.check(4).unwrap_err().contains("height"));
        let loose = SurfaceSpec { width: 0, ..bar() };
        assert!(loose.check(4).unwrap_err().contains("width"));
    }

    #[test]
    fn on_demand_keyboard_focus_needs_layer_shell_4() {
        let field = SurfaceSpec {
            keyboard: KeyboardInteractivity::OnDemand,
            ..bar()
        };
        assert_eq!(field.check(4), Ok(()));
        assert!(field.check(3).unwrap_err().contains("version 4"));
        assert_eq!(bar().check(1), Ok(()));
    }

    #[test]
    fn a_popup_never_weakens_its_parents_keyboard() {
        use KeyboardInteractivity::{Exclusive, None, OnDemand};
        assert_eq!(stronger(None, OnDemand), OnDemand);
        assert_eq!(stronger(OnDemand, Exclusive), Exclusive);
        assert_eq!(stronger(Exclusive, OnDemand), Exclusive);
        assert_eq!(stronger(OnDemand, None), OnDemand);
    }

    #[test]
    fn the_compositor_picks_the_size_unless_it_leaves_it_to_us() {
        assert_eq!(bar().size((48, 1200)), Some((48, 1200)));
        assert_eq!(bar().size((40, 1200)), Some((40, 1200)));
        assert_eq!(bar().size((0, 1200)), Some((48, 1200)));
        // Nothing to offer along the stretched axis.
        assert_eq!(bar().size((48, 0)), None);
    }
}
