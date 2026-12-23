//! One layer surface with its own document, JS context and renderer.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blitz_traits::events::UiEvent;
use blitz_traits::shell::{ColorScheme, Viewport};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
    reexports::client::{Proxy, QueueHandle, protocol::wl_output, protocol::wl_surface},
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface},
    },
};
use splinter_ipc::Envelope;
use splinter_ipc::broker::ClientId;

use crate::app::{App, AppConfig};
use crate::backend::{Backend, SurfaceHandle};
use crate::frames::{Frame, FrameStats};
use crate::ime::{Edit, Field};
use crate::input::{Clock, CursorIcon, ShellBridge};
use crate::js::{Bus, JsPage, transformed_rect};
use crate::reload::PageSource;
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
    /// The script didn't start. The surface stays unmapped.
    failed: bool,
    /// Unmapped by `shell.surface.set_visible`. The document and JS context stay.
    hidden: bool,
    layer: LayerSurface,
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
        let layer = app.layer_shell.create_layer_surface(
            &app.qh,
            app.compositor.create_surface(&app.qh),
            spec.layer,
            Some(spec.namespace.clone()),
            output.as_ref(),
        );
        layer.set_anchor(spec.anchor);
        layer.set_size(spec.width, spec.height);
        layer.set_exclusive_zone(spec.exclusive_zone);
        layer.set_keyboard_interactivity(spec.keyboard);
        layer.commit();

        // At the error level, so a stricter log filter still names the surface.
        let span = tracing::error_span!(
            "surface",
            name = %spec.name,
            output = output_name.as_deref().map(tracing::field::display),
        );
        Self {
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
            backend: Backend::new(app.config.renderer, &app.shm, layer.wl_surface()),
            page: None,
            failed: false,
            hidden: false,
            layer,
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

    /// Apply a `shell.surface.*` command. Layer state is double-buffered: while hidden it
    /// waits for the commit that maps the surface again.
    pub fn apply(&mut self, change: &Change, qh: &QueueHandle<App>, compositor: &CompositorState) {
        match change {
            Change::ExclusiveZone(zone) => {
                self.spec.exclusive_zone = *zone;
                self.layer.set_exclusive_zone(*zone);
                if !self.hidden {
                    self.layer.commit();
                }
            }
            Change::Keyboard(mode) => {
                self.spec.keyboard = *mode;
                self.layer.set_keyboard_interactivity(*mode);
                if !self.hidden {
                    self.layer.commit();
                }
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
        if visible != self.hidden {
            return;
        }
        self.hidden = !visible;
        // A callback still outstanding stays so: the compositor fires it once the surface is
        // mapped again, and asking for another would start a second frame loop.
        let surface = self.layer.wl_surface();
        if !visible {
            surface.attach(None, 0, 0);
        }
        self.layer.commit();
        tracing::debug!(parent: &self.span, "{}", if visible { "shown" } else { "hidden" });
    }

    pub fn wl_surface(&self) -> &wl_surface::WlSurface {
        self.layer.wl_surface()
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
        if self.failed || self.hidden {
            return;
        }
        if !config.renderer.supports(width, height) {
            tracing::error!(
                parent: &self.span,
                "ignoring a configure for {width}x{height}: too large to draw"
            );
            return;
        }
        // Scale is fixed at 1 until surfaces follow their output's scale.
        let scale = 1.0;

        if !self.backend.is_active() {
            let surface = NonNull::new(self.layer.wl_surface().id().as_ptr().cast())
                .expect("null wl_surface");
            let handle = SurfaceHandle { display, surface };
            self.backend.resume(handle, width, height);
        } else if (width, height) != (self.width, self.height) {
            self.backend.set_size(width, height);
        }
        self.width = width;
        self.height = height;

        if self.page.is_none() {
            self.start_page(config, scale);
        }
        let Some(page) = &self.page else { return };
        let viewport = Viewport::new(width, height, scale, ColorScheme::Dark);
        page.doc.borrow_mut().set_viewport(viewport);

        // A configure always presents, even with a frame callback outstanding. That one still
        // arrives, or takes effect with this commit if its own never happened.
        let first = self.frames == 0;
        self.redraw(qh, compositor);

        if first {
            tracing::info!(
                parent: &self.span,
                "first frame after {:.1} ms, {width}x{height}, {}",
                self.clock.elapsed().as_secs_f64() * 1000.0,
                self.backend.name(),
            );
        }
    }

    /// What this surface's page is made from, given the app's bundle and fonts.
    fn page_source<'a>(&'a self, config: &'a AppConfig, scale: f32) -> PageSource<'a> {
        PageSource {
            bus: &self.bus,
            bundle: &config.bundle,
            fonts: config.fonts.as_ref(),
            provider: Some(self.bridge.clone()),
            width: self.width,
            height: self.height,
            scale,
            surface: &self.spec.name,
            output: self.output_name.as_deref(),
            clock: &self.clock,
        }
    }

    /// Mount the shell's UI, or log why it can't start.
    fn start_page(&mut self, config: &AppConfig, scale: f32) {
        let span = self.span.clone();
        let _in_span = span.enter();
        let page = match self.page_source(config, scale).build() {
            Ok(page) => page,
            Err(err) => {
                tracing::error!("the shell's script could not start: {err}");
                self.failed = true;
                return;
            }
        };
        self.page = Some(page);
        self.check_input_selector();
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
    /// Returns `false` if the new page didn't start, in which case the old one stays.
    pub fn reload(
        &mut self,
        config: &AppConfig,
        qh: &QueueHandle<App>,
        compositor: &CompositorState,
    ) -> bool {
        let scale = 1.0;
        match &mut self.page {
            // Not configured yet: the first configure starts the new bundle.
            None if !self.failed => return true,
            None => {
                // The old script never started; a configured surface gets no new configure.
                self.failed = false;
                if self.width == 0 || self.height == 0 {
                    return true;
                }
                self.start_page(config, scale);
                if self.page.is_none() {
                    return false;
                }
            }
            Some(_) => {
                let source = self.page_source(config, scale);
                let built = self.span.in_scope(|| source.build());
                match built {
                    // The old page drops here, after the new one subscribed.
                    Ok(page) => self.page = Some(page),
                    Err(err) => {
                        tracing::error!(
                            parent: &self.span,
                            "dev reload failed, keeping the old page: {err}"
                        );
                        return false;
                    }
                }
                self.check_input_selector();
            }
        }
        self.input_rects = None;
        self.timer_backoff = Backoff::default();
        self.frame_backoff = Backoff::default();
        self.last_frame = None;
        self.dirty = true;
        self.schedule(qh, compositor);
        true
    }

    /// Match the surface's input region to the page. Applied by the next commit, which is
    /// the present in `redraw`.
    fn update_input_region(&mut self, compositor: &CompositorState) {
        let Some(page) = &self.page else { return };
        let rects = input_rects(&self.spec.input, page, self.width, self.height);
        if self.input_rects.as_ref() == Some(&rects) {
            return;
        }
        let region = Region::new(compositor).expect("wl_compositor missing");
        for &(x, y, width, height) in &rects {
            region.add(x, y, width, height);
        }
        self.layer
            .wl_surface()
            .set_input_region(Some(region.wl_region()));
        tracing::debug!(parent: &self.span, "input region {rects:?}");
        self.input_rects = Some(rects);
    }

    /// Ask for a frame callback, unless one is outstanding. The caller commits.
    fn request_frame(&mut self, qh: &QueueHandle<App>) {
        if !self.hidden && self.callback.request() {
            let surface = self.layer.wl_surface();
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
        let Some(page) = self.page.as_ref().filter(|_| !self.hidden) else {
            return Default::default();
        };
        let started = Instant::now();
        self.span.in_scope(|| page.resolve(self.clock.now()));
        let resolve = started.elapsed();
        self.update_input_region(compositor);
        self.request_frame(qh);
        self.dirty = false;
        self.frames += 1;

        let started = Instant::now();
        let page = self.page.as_ref().expect("checked above");
        let mut doc = page.doc.borrow_mut();
        self.backend.render(&mut doc, 1.0, self.width, self.height);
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
            return;
        };
        let now = self.clock.now();
        let started = Instant::now();
        if self.frame_backoff.allows(now.since_origin()) {
            let run = self.span.in_scope(|| page.run_frame(now));
            self.dirty |= run.dirty;
            self.frame_backoff.ran(self.clock.elapsed(), run.failed);
        }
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
            self.layer.commit();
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
    fn the_compositor_picks_the_size_unless_it_leaves_it_to_us() {
        assert_eq!(bar().size((48, 1200)), Some((48, 1200)));
        assert_eq!(bar().size((40, 1200)), Some((40, 1200)));
        assert_eq!(bar().size((0, 1200)), Some((48, 1200)));
        // Nothing to offer along the stretched axis.
        assert_eq!(bar().size((48, 0)), None);
    }
}
