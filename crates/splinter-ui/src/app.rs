//! SCTK state and handlers: outputs, seat input, and the surfaces they drive.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};

use blitz_dom::FontContext;
use blitz_traits::events::{KeyState, MouseEventButton, UiEvent, UiEventData};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::LoopHandle,
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface},
        },
        protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            KeyboardInteractivity, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler},
};
use splinter_ipc::broker::{Broker, Outbound};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::shell::MonitorList;

use crate::backend::Renderer;
use crate::fractional::FractionalGlobals;
use crate::ime::Edit;
use crate::input::{self, Clock};
use crate::js::{Bundle, Bus};
use crate::lock::Lock;
use crate::outputs::{OutputRecord, monitor_list, monitors_payload};
use crate::popup::{Popups, Role};
use crate::scale::Scale;
use crate::seat::SeatInput;
use crate::struts::{self, Struts};
use crate::surface::{ShellSurface, SurfaceSpec};
use crate::surface_commands::{self, Change, Queued};
use crate::surfaces::{self, OutputSlot, SurfaceConfig};
use crate::text_input::{TextInput, bind_manager};
use crate::timers::loop_timeout;
use crate::wayland::Wayland;

/// What every surface is made from.
pub struct AppConfig {
    pub bundle: Bundle,
    /// From [`font_context`](crate::font_context). `None` leaves only the system's fonts.
    pub fonts: Option<FontContext>,
    pub renderer: Renderer,
    /// Log how long each animation's frames took.
    pub frame_stats: bool,
}

/// The UI: a Wayland connection and the shell's surfaces. It runs on the caller's event loop,
/// as the loop's data:
///
/// ```no_run
/// # fn run(config: splinter_ui::AppConfig, bar: splinter_ui::SurfaceSpec)
/// # -> Result<(), Box<dyn std::error::Error>> {
/// let mut event_loop = calloop::EventLoop::try_new()?;
/// let mut app = splinter_ui::App::new(event_loop.handle(), config)?;
/// app.add_surface(bar, None)?;
/// while app.has_surfaces() {
///     event_loop.dispatch(app.timeout(), &mut app)?;
///     app.after_dispatch();
/// }
/// # Ok(())
/// # }
/// ```
pub struct App {
    // Fields drop in order: the surfaces and their renderers go before the connection.
    pub(crate) surfaces: Vec<ShellSurface>,
    /// The configured surfaces, in creation order. Instances follow the outputs.
    pub(crate) configs: Vec<SurfaceConfig>,
    /// `(surface name, output)` instances the shell or the compositor closed. They stay closed
    /// until their output goes away.
    dismissed: Vec<(String, wl_output::WlOutput)>,
    /// `shell.surface.*` commands from the broker, applied in [`pump_bus`](Self::pump_bus).
    commands: surface_commands::Queue,
    /// The edge claims and their strut surfaces (`shell.surface.claim_edge`).
    struts: Struts,
    /// The popup on screen and the `shell.popup.*` commands.
    pub(crate) popups: Popups,
    /// The compositor protocols beyond layer-shell, and their `toplevels.*` style channels.
    pub(crate) wayland: Wayland,
    /// The session lock. Its surfaces are in `surfaces`.
    pub(crate) lock: Lock,

    pub(crate) config: AppConfig,
    pub(crate) qh: QueueHandle<App>,
    loop_handle: LoopHandle<'static, App>,
    pub(crate) registry_state: RegistryState,
    pub(crate) output_state: OutputState,
    seat_state: SeatState,
    pub(crate) compositor: CompositorState,
    pub(crate) layer_shell: LayerShell,
    layer_shell_version: u32,
    pub(crate) shm: Shm,
    /// `None` without `wp_fractional_scale_v1` and `wp_viewporter`: integer buffer scale then.
    pub(crate) fractional: Option<FractionalGlobals>,
    /// The latest fractional scale a surface on each output was given, by `wl_output` global
    /// name. Outputs have no fractional scale of their own in the protocol, so this is how
    /// `shell.monitors` learns it.
    output_scales: Vec<(u32, Scale)>,
    pub(crate) clock: Rc<Clock>,
    pub(crate) bus: Rc<Bus>,
    /// The last [`pump_bus`](Self::pump_bus) left something for the next turn.
    pub(crate) bus_behind: bool,
    /// The last `shell.monitors` list handed out by [`App::take_monitors`].
    monitors_sent: Option<MonitorList>,

    /// The first seat's devices, each with the seat it belongs to. The text input goes with the
    /// keyboard.
    keyboard: Option<(wl_seat::WlSeat, wl_keyboard::WlKeyboard)>,
    pointer: Option<(wl_seat::WlSeat, ThemedPointer)>,
    input: SeatInput<wl_surface::WlSurface>,
    /// Missing if the compositor doesn't support input methods.
    text_input_manager: Option<ZwpTextInputManagerV3>,
    pub(crate) text_input: Option<TextInput>,

    display_ptr: NonNull<c_void>,
    pub(crate) conn: Connection,
}

impl App {
    /// Connect to the compositor and listen to it on `loop_handle`'s loop. JS and frame times
    /// count from here.
    pub fn new(loop_handle: LoopHandle<'static, App>, config: AppConfig) -> Result<Self, String> {
        let clock = Rc::new(Clock::new(Instant::now()));
        let conn =
            Connection::connect_to_env().map_err(|e| format!("no Wayland compositor: {e}"))?;
        let (globals, event_queue) =
            registry_queue_init(&conn).map_err(|e| format!("reading the Wayland globals: {e}"))?;
        let qh = event_queue.handle();

        let compositor =
            CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
        let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm: {e}"))?;
        let layer_shell =
            LayerShell::bind(&globals, &qh).map_err(|e| format!("zwlr_layer_shell_v1: {e}"))?;
        // `LayerShell` doesn't say which version it bound. It takes up to 4.
        let layer_shell_version = globals.contents().with_list(|list| {
            let name = ZwlrLayerShellV1::interface().name;
            let global = list.iter().find(|global| global.interface == name);
            global.map_or(1, |global| global.version.min(4))
        });
        let text_input_manager = bind_manager(&globals, &qh);
        let fractional = FractionalGlobals::bind(&globals, &qh);
        let wayland = Wayland::bind(&globals, &qh);
        let lock = Lock::bind(&globals, &qh);
        let display_ptr =
            NonNull::new(conn.backend().display_ptr().cast()).expect("null wl_display");

        let mut app = Self {
            surfaces: Vec::new(),
            configs: Vec::new(),
            dismissed: Vec::new(),
            commands: Default::default(),
            struts: Struts::default(),
            popups: Popups::default(),
            wayland,
            lock,
            config,
            registry_state: RegistryState::new(&globals),
            output_state: OutputState::new(&globals, &qh),
            seat_state: SeatState::new(&globals, &qh),
            qh,
            loop_handle: loop_handle.clone(),
            compositor,
            layer_shell,
            layer_shell_version,
            shm,
            fractional,
            output_scales: Vec::new(),
            clock,
            bus: Rc::default(),
            bus_behind: false,
            monitors_sent: None,
            keyboard: None,
            pointer: None,
            input: SeatInput::new(),
            text_input_manager,
            text_input: None,
            display_ptr,
            conn: conn.clone(),
        };
        app.wayland.screencopy.attach(&loop_handle)?;
        // The seats SCTK found at startup never reach `new_seat`.
        for seat in app.seat_state.seats() {
            app.wayland.idle.seat_added(&seat, &app.qh);
        }
        // Two roundtrips: wl_output, then xdg_output, so the outputs have names before the
        // first `set_surfaces`.
        let mut event_queue = event_queue;
        for _ in 0..2 {
            event_queue
                .roundtrip(&mut app)
                .map_err(|e| format!("reading the outputs: {e}"))?;
        }
        WaylandSource::new(conn, event_queue)
            .insert(loop_handle)
            .map_err(|e| format!("adding Wayland to the event loop: {e}"))?;
        Ok(app)
    }

    /// Create a surface on `output`, or on the one the compositor picks. Its page starts once
    /// the compositor has given it a size.
    pub fn add_surface(
        &mut self,
        spec: SurfaceSpec,
        output: Option<wl_output::WlOutput>,
    ) -> Result<(), String> {
        spec.check(self.layer_shell_version)?;
        let output_name = output
            .as_ref()
            .and_then(|output| self.output_state.info(output)?.name);
        let surface = ShellSurface::new(self, spec, output, output_name);
        self.surfaces.push(surface);
        Ok(())
    }

    /// Manage `configs` (see [`surfaces::creation_order`]): create their instances on every
    /// matching output now and follow output hotplug from here on. Fails, creating nothing, if
    /// one of them could never be created.
    pub fn set_surfaces(&mut self, configs: Vec<SurfaceConfig>) -> Result<(), String> {
        let configs = surfaces::creation_order(configs);
        for config in &configs {
            config
                .spec
                .check(self.layer_shell_version)
                .map_err(|e| format!("surfaces.{}: {e}", config.spec.name))?;
        }
        self.configs = configs;
        self.place_surfaces(None);
        Ok(())
    }

    /// Config reload: manage `configs` instead of the current ones. The instances of the
    /// surfaces named in `recreate` (changed or removed) are destroyed and, if still configured,
    /// created again; every other instance keeps its Wayland surface and page. Fails, changing
    /// nothing, if one of `configs` could never be created.
    pub fn update_surfaces(
        &mut self,
        configs: Vec<SurfaceConfig>,
        recreate: &[String],
    ) -> Result<(), String> {
        let configs = surfaces::creation_order(configs);
        for config in &configs {
            config
                .spec
                .check(self.layer_shell_version)
                .map_err(|e| format!("surfaces.{}: {e}", config.spec.name))?;
        }
        let gone = |name: &str| {
            recreate.iter().any(|r| r == name) || !configs.iter().any(|c| c.spec.name == name)
        };
        // The lock's surfaces aren't in `configs` and stay until it unlocks.
        let gone_layer = |s: &ShellSurface| !s.role().is_lock() && gone(s.name());
        while let Some(index) = self.surfaces.iter().position(gone_layer) {
            self.remove_surface(index);
        }
        // A new table gets a new try on the outputs where it was closed.
        self.dismissed.retain(|(name, _)| !gone(name));
        self.configs = configs;
        self.place_surfaces(None);
        self.bus_behind = true;
        Ok(())
    }

    /// Handle the `shell.surface.*` and `shell.popup.*` commands on `broker`. They are applied and answered in
    /// [`pump_bus`](Self::pump_bus).
    pub fn register_commands(&mut self, broker: &mut Broker) -> Result<(), String> {
        surface_commands::register(broker, &self.commands).map_err(|e| e.message)?;
        struts::register(broker, &self.struts.queue).map_err(|e| e.message)?;
        self.wayland.register(broker).map_err(|e| e.message)?;
        self.lock.register(broker).map_err(|e| e.message)?;
        self.popups.register(broker).map_err(|e| e.message)
    }

    /// Make the struts match the claims on the outputs now present, leaving out `gone`, an
    /// output being removed.
    fn sync_struts(&mut self, gone: Option<&wl_output::WlOutput>) {
        let outputs: Vec<_> = self
            .output_state
            .outputs()
            .filter(|output| Some(output) != gone)
            .map(|output| {
                let name = self.output_state.info(&output).and_then(|info| info.name);
                (output, name)
            })
            .collect();
        let env = struts::Env {
            layer_shell: &self.layer_shell,
            compositor: &self.compositor,
            shm: &self.shm,
            qh: &self.qh,
        };
        self.struts.sync(&outputs, &env);
    }

    /// Apply the queued edge claims and answer them.
    fn run_claims(&mut self, broker: &mut Broker) -> bool {
        let mut ran = false;
        loop {
            let next = self.struts.queue.borrow_mut().pop_front();
            let Some((request, args)) = next else {
                return ran;
            };
            ran = true;
            let result = self.struts.claim(&args).map(|()| {
                self.sync_struts(None);
                struts::reply()
            });
            // The handler checked the claim already; this is for the type's sake.
            let result = result.map_err(|message| ErrorPayload {
                code: ErrorCode::InvalidPayload,
                message,
            });
            broker.complete(request, result);
        }
    }

    /// Apply the queued surface commands and answer them. Returns whether there were any.
    fn run_commands(&mut self, broker: &mut Broker) -> bool {
        let mut ran = false;
        loop {
            let next = self.commands.borrow_mut().pop_front();
            let Some(command) = next else { return ran };
            ran = true;
            let ok = self.apply_command(&command);
            if !ok {
                tracing::warn!(
                    "{:?} for surface {:?} (monitor {:?}): no such surface",
                    command.change,
                    command.name,
                    command.monitor
                );
            }
            broker.complete(command.request, Ok(serde_json::json!({ "ok": ok })));
        }
    }

    /// Never a lock surface: hiding one is a protocol error, and the rest means nothing to it.
    fn command_targets(&self, name: &str, monitor: Option<&str>) -> Vec<usize> {
        let instances = self.surfaces.iter().map(|s| (s.name(), s.output_name()));
        let mut targets = surface_commands::targets(instances, name, monitor);
        targets.retain(|&index| !self.surfaces[index].role().is_lock());
        targets
    }

    fn apply_command(&mut self, command: &Queued) -> bool {
        let (name, monitor) = (command.name.as_str(), command.monitor.as_deref());
        let config = self.configs.iter().position(|c| c.spec.name == name);
        match command.change {
            Change::Keyboard(KeyboardInteractivity::OnDemand) if self.layer_shell_version < 4 => {
                tracing::warn!("on-demand keyboard focus needs version 4 of zwlr_layer_shell_v1");
                return false;
            }
            Change::Visible(visible) => {
                if let Some(index) = config {
                    // Without a monitor it covers outputs plugged in later too.
                    if monitor.is_none() {
                        self.configs[index].visible = visible;
                    }
                    // A surface that started hidden has no instance yet.
                    if visible {
                        let mut shown = self.configs[index].clone();
                        shown.visible = true;
                        self.place(&[shown], None, monitor);
                    }
                }
            }
            _ => {}
        }
        let targets = self.command_targets(name, monitor);
        if command.change == Change::Visible(false) {
            let leaving: Vec<_> = targets
                .iter()
                .map(|&index| self.surfaces[index].wl_surface().clone())
                .collect();
            for surface in &leaving {
                self.popup_leaves(surface);
            }
        }
        // Closing a popup moves the others up.
        let targets = self.command_targets(name, monitor);
        for &index in &targets {
            self.surfaces[index].apply(&command.change, &self.qh, &self.compositor);
        }
        match command.change {
            // Hiding a configured surface that has no instance is already done.
            Change::Visible(false) => !targets.is_empty() || config.is_some(),
            _ => !targets.is_empty(),
        }
    }

    /// Create the configured instances that are missing, leaving out `gone`, an output being
    /// removed.
    fn place_surfaces(&mut self, gone: Option<&wl_output::WlOutput>) {
        let configs = std::mem::take(&mut self.configs);
        self.place(&configs, gone, None);
        self.configs = configs;
    }

    /// Create the missing instances of `configs`, leaving out `gone` and, given `monitor`,
    /// every other output.
    fn place(
        &mut self,
        configs: &[SurfaceConfig],
        gone: Option<&wl_output::WlOutput>,
        monitor: Option<&str>,
    ) {
        let outputs: Vec<OutputSlot<wl_output::WlOutput>> = self
            .output_state
            .outputs()
            .filter(|output| Some(output) != gone)
            .map(|output| OutputSlot {
                connector: self.output_state.info(&output).and_then(|info| info.name),
                key: output,
            })
            .filter(|slot| monitor.is_none() || slot.connector.as_deref() == monitor)
            .collect();
        let placed: Vec<(&str, &wl_output::WlOutput)> = self
            .surfaces
            .iter()
            .filter(|s| !s.role().is_lock())
            .filter_map(|s| Some((s.name(), s.output.as_ref()?)))
            .chain(
                self.dismissed
                    .iter()
                    .map(|(name, output)| (name.as_str(), output)),
            )
            .collect();
        let todo = surfaces::placements(configs, &outputs, &placed);
        for (index, output) in todo {
            let spec = configs[index].spec.clone();
            let name = spec.name.clone();
            if let Err(err) = self.add_surface(spec, Some(output)) {
                tracing::error!("surfaces.{name}: {err}");
            }
        }
    }

    /// The `shell.monitors` payload if the connected outputs differ from the last one returned:
    /// the first call, and after an output was added, changed or removed. Publish it on the
    /// broker as `shell.monitors`.
    pub fn take_monitors(&mut self) -> Option<serde_json::Value> {
        let list = current_monitors(&self.output_state, &self.output_scales);
        if self.monitors_sent.as_ref() == Some(&list) {
            return None;
        }
        let payload = monitors_payload(&list);
        self.monitors_sent = Some(list);
        Some(payload)
    }

    /// Whether the shell is done: it closed every surface it had. Unplugging every output
    /// doesn't count, since plugging one back recreates them. Nor is it done while it holds the
    /// session lock: nobody else could unlock.
    pub fn is_done(&self) -> bool {
        self.surfaces.is_empty() && !self.dismissed.is_empty() && !self.lock.is_engaged()
    }

    /// Whether any surface is left: the shell, the compositor and unplugged outputs remove them.
    pub fn has_surfaces(&self) -> bool {
        !self.surfaces.is_empty()
    }

    /// Frames presented so far by the surfaces that are left.
    pub fn frames(&self) -> u64 {
        self.surfaces.iter().map(|surface| surface.frames).sum()
    }

    /// How long the event loop may sleep before a surface has something due. Pass it to
    /// `EventLoop::dispatch`.
    pub fn timeout(&self) -> Option<Duration> {
        if self.bus_behind {
            return Some(Duration::ZERO);
        }
        let due = self.surfaces.iter().filter_map(ShellSurface::next_due);
        loop_timeout(due, self.clock.elapsed())
    }

    /// Finish a turn of the event loop: run due timers, update the input method and drop
    /// surfaces that JS closed. Call it after each `EventLoop::dispatch`.
    pub fn after_dispatch(&mut self) {
        for surface in &mut self.surfaces {
            surface.run_due(&self.qh, &self.compositor);
        }
        self.finish_turn();
    }

    fn finish_turn(&mut self) {
        // Rebuilt pages send their subscriptions on the next pump.
        for surface in &mut self.surfaces {
            surface.refuse_close();
            if surface.has_crashed() {
                surface.recover(&self.config, &self.qh, &self.compositor);
                self.bus_behind = true;
            }
        }
        // Never a lock surface: its output would be left without one, for the rest of the lock.
        let closed = |s: &ShellSurface| s.is_closed() && !s.role().is_lock();
        while let Some(index) = self.surfaces.iter().position(closed) {
            self.dismiss_surface(index);
        }
        self.sync_popup();
        self.sync_text_input();
    }

    /// Forget every surface's crashes and start the stopped ones again with the current
    /// bundle. For `splinter-shell ctl reload` (W0-26); a new bundle through
    /// [`reload`](Self::reload) does the same.
    pub fn retry_stopped(&mut self) {
        for surface in &mut self.surfaces {
            if surface.retry(&self.config, &self.qh, &self.compositor) {
                self.bus_behind = true;
            }
        }
    }

    /// Connect the surfaces' JS with the broker: apply what JS sent, give it what the broker has
    /// for it, and disconnect the surfaces that are gone. Nothing crosses in between, so call it
    /// in every turn of the loop, after [`after_dispatch`](Self::after_dispatch), and also when
    /// only a service published something.
    ///
    /// Each surface is a bus client of its own. The caller owns the broker and keeps two jobs:
    ///
    /// - `settle` runs at the start and after each thing a surface asked for. Do there what may
    ///   follow from a changed broker: drain `Broker::drain_transition` and forward each
    ///   transition to its service, which is how services learn that someone subscribed or left,
    ///   and run main-thread services that queue their commands, such as `UiState::run`. What
    ///   they publish or answer is delivered in the same call.
    /// - `others` gets the envelopes for clients that aren't surfaces. This call drains
    ///   `Broker::drain_one`, so don't drain it elsewhere.
    ///
    /// ```no_run
    /// # use splinter_ipc::{broker::Broker, ui_state::UiState};
    /// # fn turn(app: &mut splinter_ui::App, broker: &mut Broker, ui: &mut UiState) {
    /// app.after_dispatch();
    /// app.pump_bus(
    ///     broker,
    ///     |broker| {
    ///         ui.run(broker);
    ///         while let Some(transition) = broker.drain_transition() {
    ///             // services.forward(&transition)
    ///         }
    ///     },
    ///     |outbound| { /* the socket server's clients */ },
    /// );
    /// # }
    /// ```
    ///
    /// It delivers a limited number of envelopes per call. If more may be waiting,
    /// [`timeout`](Self::timeout) is zero and the next turn goes on.
    pub fn pump_bus(
        &mut self,
        broker: &mut Broker,
        mut settle: impl FnMut(&mut Broker),
        mut others: impl FnMut(Outbound),
    ) {
        loop {
            let surfaces = &mut self.surfaces;
            self.bus_behind = self.bus.pump(broker, &mut settle, |outbound| {
                let client = Some(outbound.client);
                match surfaces.iter_mut().find(|s| s.bus_client() == client) {
                    Some(surface) => surface.receive(&outbound.envelope),
                    None => others(outbound),
                }
            });
            for surface in &mut self.surfaces {
                surface.finish_bus(&self.qh, &self.compositor);
            }
            // Their replies go out on the next round.
            let answered = self.run_commands(broker)
                | self.run_claims(broker)
                | self.run_popups(broker)
                | self.run_lock(broker);
            // A message can close its surface, which then has to leave the bus.
            self.finish_turn();
            // A popup can also close on its own, before this call or just now.
            let seat = || {
                let keyboard = self.keyboard.as_ref().map(|(seat, _)| seat.clone());
                keyboard.or_else(|| self.seat_state.seats().next())
            };
            let mapped: Vec<_> = (self.surfaces.iter())
                .filter(|s| s.is_shown() && matches!(s.role(), Role::Layer(_)))
                .map(|s| s.wl_surface().clone())
                .collect();
            let monitors = || current_monitors(&self.output_state, &self.output_scales);
            let popup =
                self.popups.publish(broker) | self.wayland.pump(broker, seat, &mapped, monitors);
            if self.bus_behind || !(answered || popup || self.bus.has_requests()) {
                return;
            }
        }
    }

    fn output_scale(&self, id: u32) -> Option<Scale> {
        let found = self.output_scales.iter().find(|(output, _)| *output == id);
        found.map(|(_, scale)| *scale)
    }

    /// The scale a new surface on `output` starts at, until the compositor says: the
    /// fractional one another surface there got, or else the output's integer scale.
    pub(crate) fn initial_scale(&self, output: Option<&wl_output::WlOutput>) -> Scale {
        let Some(info) = output.and_then(|output| self.output_state.info(output)) else {
            return Scale::ONE;
        };
        self.output_scale(info.id)
            .unwrap_or_else(|| Scale::from_integer(info.scale_factor))
    }

    /// The compositor prefers `scale` for `surface`. `fractional` says it came from
    /// `wp_fractional_scale_v1`; the integer one is ignored for surfaces that get that.
    pub(crate) fn preferred_scale(
        &mut self,
        surface: &wl_surface::WlSurface,
        scale: Scale,
        fractional: bool,
    ) {
        let Some(index) = self.surface_index(surface) else {
            return;
        };
        let shown = &mut self.surfaces[index];
        if !fractional && shown.has_fractional_scale() {
            return;
        }
        shown.set_scale(scale, self.config.renderer, &self.qh, &self.compositor);
        if fractional
            && let Some(id) = shown
                .shown_output()
                .and_then(|output| self.output_state.info(output))
                .map(|info| info.id)
        {
            self.output_scales.retain(|(output, _)| *output != id);
            self.output_scales.push((id, scale));
        }
    }

    pub(crate) fn surface_index(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.surfaces
            .iter()
            .position(|shown| shown.wl_surface() == surface)
    }

    /// The surface whose page gets the keyboard input of `surface`: its own, or that of the popup
    /// `surface` holds the keyboard for.
    fn keyboard_page(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.surface_index(self.popups.keyboard_target(surface))
    }

    fn dispatch_key(&mut self, data: UiEventData) {
        if let Some(index) = self.input.keyboard_on().and_then(|s| self.keyboard_page(s)) {
            self.user_input();
            let event = UiEvent::new(data, self.clock.now());
            self.surfaces[index].dispatch(event, &self.qh, &self.compositor);
        }
    }

    fn user_input(&mut self) {
        if let Some(text_input) = &mut self.text_input {
            text_input.session.user_input();
        }
    }

    /// Tell the input method about the focused field, if anything changed. Focus, text and
    /// layout change in events, timers and frames, so this runs after each turn of the loop.
    fn sync_text_input(&mut self) {
        let Some(text_input) = &mut self.text_input else {
            return;
        };
        let Some(surface) = &text_input.surface else {
            return;
        };
        let target = self.popups.keyboard_target(surface);
        let mut field = self
            .surfaces
            .iter_mut()
            .find(|shown| shown.wl_surface() == target)
            .and_then(ShellSurface::text_field);
        if let Some(field) = &mut field {
            let (x, y) = self.popups.keyboard_offset(surface);
            field.area.0 += x;
            field.area.1 += y;
        }
        for request in text_input.session.sync(field.as_ref()) {
            text_input.send(request);
        }
    }

    pub(crate) fn apply_ime(&mut self, edit: &Edit) {
        let surface = self.text_input.as_ref().and_then(|t| t.surface.as_ref());
        if let Some(index) = surface.and_then(|surface| self.keyboard_page(surface)) {
            self.surfaces[index].apply_ime(edit, &self.qh, &self.compositor);
        }
    }

    fn repeat(&mut self, event: KeyEvent) {
        let event = input::repeated(event, self.input.last_press());
        let mut key = input::key_event(&event, KeyState::Pressed, self.input.mods());
        key.is_auto_repeating = true;
        self.dispatch_key(UiEventData::KeyDown(key));
    }

    /// Remove a surface that was closed on purpose, so it isn't recreated on its output.
    fn dismiss_surface(&mut self, index: usize) {
        // A popup only exists because a command opened it.
        if let Some(output) = &self.surfaces[index].output
            && !self.surfaces[index].role().is_popup()
        {
            let name = self.surfaces[index].name().to_owned();
            self.dismissed.push((name, output.clone()));
        }
        self.remove_surface(index);
    }

    pub(crate) fn remove_surface(&mut self, index: usize) {
        let surface = self.surfaces[index].wl_surface().clone();
        self.popup_leaves(&surface);
        // Closing a popup moves the others up.
        let Some(index) = self.surface_index(&surface) else {
            return;
        };
        // The inhibitor goes before the surface it sits on.
        self.wayland.idle_inhibitor.surface_gone(&surface);
        let removed = self.surfaces.remove(index);
        self.input.surface_removed(removed.wl_surface());
        if let Some(text_input) = &mut self.text_input
            && text_input.surface.as_ref() == Some(removed.wl_surface())
        {
            text_input.leave();
        }
    }

    pub(crate) fn configure_surface(&mut self, surface: &wl_surface::WlSurface, size: (u32, u32)) {
        if let Some(index) = self.surface_index(surface) {
            self.surfaces[index].on_configure(
                &self.qh,
                &self.compositor,
                self.display_ptr,
                &self.config,
                size,
            );
        }
    }

    /// Let go of the keyboard and its text input, if they belong to `seat`.
    fn drop_keyboard(&mut self, seat: &wl_seat::WlSeat) {
        let Some((_, keyboard)) = self.keyboard.take_if(|(owner, _)| owner == seat) else {
            return;
        };
        self.input.keyboard_leave();
        if keyboard.version() >= 3 {
            keyboard.release();
        }
        self.apply_ime(&Edit::default());
        if let Some(text_input) = self.text_input.take() {
            text_input.destroy();
        }
    }

    /// Let go of the pointer, if it belongs to `seat`.
    fn drop_pointer(&mut self, seat: &wl_seat::WlSeat) {
        // ThemedPointer releases the wl_pointer on drop.
        if self.pointer.take_if(|(owner, _)| owner == seat).is_some() {
            self.input.pointer_leave();
        }
    }
}

/// The connected outputs as `shell.monitors` shows them. `scales` are the fractional scales
/// the compositor gave surfaces, by output id.
fn current_monitors(output_state: &OutputState, scales: &[(u32, Scale)]) -> MonitorList {
    let records: Vec<OutputRecord> = output_state
        .outputs()
        .filter_map(|output| output_state.info(&output))
        .map(|info| {
            let mut record = OutputRecord::from(&info);
            record.fractional_scale = scales
                .iter()
                .find(|(id, _)| *id == info.id)
                .map(|(_, scale)| scale.factor());
            record
        })
        .collect();
    monitor_list(&records)
}

/// A popup is destroyed before its parent, and the surfaces drop in creation order. Nothing here
/// ends a session lock (see [`crate::lock`]).
impl Drop for App {
    fn drop(&mut self) {
        self.close_popup("the shell stops");
        self.wayland.idle_inhibitor.release();
        if self.lock.is_engaged() {
            tracing::warn!(
                "stopping without unlocking: the session stays locked, see docs/services.md → \
                 Session lock for the way back in"
            );
        } else if self.lock.wants_sync()
            && !std::thread::panicking()
            && let Err(err) = self.conn.roundtrip()
        {
            tracing::warn!("waiting for the compositor to read the unlock: {err}");
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.struts.closed(layer.wl_surface()) || self.catcher_closed(layer.wl_surface()) {
            return;
        }
        if let Some(index) = self.surface_index(layer.wl_surface()) {
            self.dismiss_surface(index);
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if self
            .struts
            .configure(layer.wl_surface(), configure.new_size)
        {
            return;
        }
        if self.configure_catcher(layer.wl_surface(), configure.new_size) {
            return;
        }
        self.configure_surface(layer.wl_surface(), configure.new_size);
    }
}

impl CompositorHandler for App {
    /// The integer scale, used when there is no fractional one.
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        self.preferred_scale(surface, Scale::from_integer(factor), false);
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if let Some(index) = self.surface_index(surface) {
            self.surfaces[index].on_frame(qh, &self.compositor);
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        if let Some(index) = self.surface_index(surface) {
            self.surfaces[index].entered(output);
        }
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    /// A new output gets the configured surfaces that match it, and a lock surface while locked.
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.place_surfaces(None);
        self.sync_struts(None);
        self.sync_catchers(None);
        self.sync_lock(None);
    }
    /// A late connector name can make an output match.
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.place_surfaces(None);
        self.sync_struts(None);
        self.sync_catchers(None);
        self.sync_lock(None);
    }
    /// Its surfaces go, with their JS contexts. A singleton moves to another matching output.
    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        while let Some(index) = self
            .surfaces
            .iter()
            .position(|shown| shown.output.as_ref() == Some(&output))
        {
            self.remove_surface(index);
        }
        self.dismissed.retain(|(_, shown)| *shown != output);
        if let Some(info) = self.output_state.info(&output) {
            self.output_scales.retain(|(id, _)| *id != info.id);
        }
        self.place_surfaces(Some(&output));
        self.sync_struts(Some(&output));
        self.sync_catchers(Some(&output));
        self.sync_lock(Some(&output));
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.wayland.idle.seat_added(&seat, qh);
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            // Before wl_seat 10 the client repeats held keys itself, with a timer on the loop.
            let repeat = Box::new(|app: &mut App, _: &_, event| app.repeat(event));
            let handle = self.loop_handle.clone();
            match self
                .seat_state
                .get_keyboard_with_repeat(qh, &seat, None, handle, repeat)
            {
                Ok(keyboard) => {
                    self.text_input = self
                        .text_input_manager
                        .as_ref()
                        .map(|manager| TextInput::new(manager, &seat, qh));
                    self.keyboard = Some((seat.clone(), keyboard));
                }
                Err(err) => tracing::warn!("no keyboard: {err}"),
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            // A themed pointer uses wp_cursor_shape_v1 when the compositor has it,
            // and falls back to the XCURSOR theme on its own surface.
            let cursor_surface = self.compositor.create_surface(qh);
            match self.seat_state.get_pointer_with_theme::<_, ()>(
                qh,
                &seat,
                self.shm.wl_shm(),
                cursor_surface,
                ThemeSpec::default(),
            ) {
                Ok(pointer) => self.pointer = Some((seat, pointer)),
                Err(err) => tracing::warn!("no pointer: {err}"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard => self.drop_keyboard(&seat),
            Capability::Pointer => self.drop_pointer(&seat),
            _ => {}
        }
    }

    /// SCTK doesn't report a removed seat's capabilities as removed.
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.drop_keyboard(&seat);
        self.drop_pointer(&seat);
        self.wayland.idle.seat_removed(&seat);
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let pressed = matches!(event.kind, PointerEventKind::Press { .. });
            if self.catcher_input(&event.surface, pressed) {
                continue;
            }
            let Some(index) = self.surface_index(&event.surface) else {
                continue;
            };
            match event.kind {
                PointerEventKind::Enter { .. } => self.input.pointer_enter(event.surface.clone()),
                PointerEventKind::Press { button, .. } => {
                    if let Some(button) = input::mouse_button(button) {
                        self.input.button_down(button);
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if let Some(button) = input::mouse_button(button) {
                        self.input.button_up(button);
                    }
                }
                _ => {}
            }
            let (buttons, mods) = (self.input.buttons(), self.input.mods());
            let pointer = |button| input::pointer_event(event.position, button, buttons, mods);
            let main = MouseEventButton::Main;
            let data = match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    UiEventData::PointerMove(pointer(main))
                }
                PointerEventKind::Leave { .. } => UiEventData::PointerLeave(pointer(main)),
                PointerEventKind::Press { button, .. } => {
                    let Some(button) = input::mouse_button(button) else {
                        continue;
                    };
                    UiEventData::PointerDown(pointer(button))
                }
                PointerEventKind::Release { button, .. } => {
                    let Some(button) = input::mouse_button(button) else {
                        continue;
                    };
                    UiEventData::PointerUp(pointer(button))
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    ..
                } => {
                    let Some(wheel) =
                        input::wheel_event(event.position, horizontal, vertical, buttons, mods)
                    else {
                        continue;
                    };
                    UiEventData::Wheel(wheel)
                }
            };
            if matches!(event.kind, PointerEventKind::Press { .. }) {
                self.user_input();
            }
            let target = &mut self.surfaces[index];
            let ui_event = UiEvent::new(data, self.clock.now());
            target.dispatch(ui_event, qh, &self.compositor);
            let cursor = target.bridge.take_cursor();
            if let Some(icon) = cursor {
                target.cursor = icon.unwrap_or_default();
            }
            if !matches!(event.kind, PointerEventKind::Leave { .. })
                && (cursor.is_some() || matches!(event.kind, PointerEventKind::Enter { .. }))
                && let Some((_, pointer)) = &self.pointer
                && let Err(err) = pointer.set_cursor(&self.conn, target.cursor)
            {
                tracing::warn!("setting the cursor to {:?} failed: {err}", target.cursor);
            }
            if matches!(event.kind, PointerEventKind::Leave { .. }) {
                self.input.pointer_leave();
            }
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        let ours = self.surface_index(surface).map(|_| surface.clone());
        self.input.keyboard_enter(ours);
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        self.input.keyboard_leave();
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let key = input::key_event(&event, KeyState::Pressed, self.input.mods());
        self.input.key_down(event);
        self.dispatch_key(UiEventData::KeyDown(key));
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.repeat(event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let key = input::key_event(&event, KeyState::Released, self.input.mods());
        self.dispatch_key(UiEventData::KeyUp(key));
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.input.set_mods(input::modifiers(&modifiers));
    }
}

delegate_registry!(App);
delegate_dispatch2!(App);
