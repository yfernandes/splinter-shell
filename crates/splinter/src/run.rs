//! `splinter-shell [SHELL]`: load the config, then run the broker, the services thread and the
//! UI on one calloop loop until the last surface is gone or a signal arrives.
//!
//! Startup order: everything that can fail on the user's files (shell resolution, config, the
//! bundle and its fonts) runs before the Wayland connection. Shutdown order: the
//! surfaces go with the `App` and its connection, then the plugins stop, then the services.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use calloop::EventLoop;
use calloop::channel::{Event, Sender};
use calloop::signals::{Signal, Signals};
use serde_json::Value;
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::shell::ReloadReply;
use splinter_ipc::ui_state::UiState;
use splinter_services::auth::Authenticated;
use splinter_services::ctx::ServiceMessage;
use splinter_services::runtime::{Service, Services};
use splinter_services::socket::{self, Clients, SocketEvent};
use splinter_ui::{
    App, AppConfig, Bundle, DevReload, InputRegion, KeyboardInteractivity, SurfaceConfig,
    SurfaceSpec,
};

use crate::config::load::{Loaded, load_shell, load_shell_at_startup};
use crate::config::{self, Config, paths::Env};
use crate::plugins::Plugins;
use crate::reload;

/// How long services get to return once asked to stop.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

/// A failure that ends the run, with the message for the user.
#[derive(Debug)]
pub struct RunError(String);

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunError {}

fn fail(context: &str) -> impl FnOnce(String) -> RunError + '_ {
    move |err| RunError(format!("{context}: {err}"))
}

/// Everything read from disk before connecting to Wayland.
struct Prepared {
    loaded: Loaded,
    app: AppConfig,
}

/// Resolves `shell`, loads and merges its config layers and reads its bundle.
fn prepare(env: &Env, shell: &OsStr) -> Result<Prepared, RunError> {
    let loaded = load_shell_at_startup(env, shell).map_err(RunError)?;
    let config = &loaded.config;
    let app = AppConfig {
        bundle: read_bundle(config)?,
        fonts: read_fonts(config)?,
        renderer: match config.renderer {
            config::Renderer::Cpu => splinter_ui::Renderer::Cpu,
            config::Renderer::Gpu => splinter_ui::Renderer::Gpu,
        },
        // `SPLINTER_FRAME_STATS=1` logs a per-surface frame summary when each animation ends.
        frame_stats: std::env::var_os("SPLINTER_FRAME_STATS").as_deref()
            == Some(std::ffi::OsStr::new("1")),
    };
    Ok(Prepared { loaded, app })
}

/// `shell.reload` and SIGHUP (`docs/config.md` → Reload): read every layer again and apply
/// what changed. A config that doesn't load keeps the running one.
struct ConfigReload {
    env: Env,
    shell: OsString,
    /// The running config.
    running: Loaded,
    /// `shell.reload` requests waiting for an answer.
    requests: Rc<RefCell<VecDeque<RequestId>>>,
    /// SIGHUP arrived.
    signalled: Rc<Cell<bool>>,
}

impl ConfigReload {
    fn register(&self, broker: &mut Broker) -> Result<(), RunError> {
        let requests = self.requests.clone();
        broker
            .register_command(
                "shell.reload",
                Box::new(move |request, _| {
                    requests.borrow_mut().push_back(request);
                    Outcome::Pending
                }),
            )
            .map_err(|e| RunError(format!("registering shell.reload: {}", e.message)))
    }

    fn pending(&self) -> bool {
        self.signalled.get() || !self.requests.borrow().is_empty()
    }

    /// Reload once for everything that asked since the last turn and answer each request.
    fn run(
        &mut self,
        app: &mut App,
        broker: &mut Broker,
        services: &mut Services,
        plugins: &mut Plugins,
    ) {
        self.signalled.set(false);
        let result = self.apply(app, broker);
        if result.is_ok() {
            plugins.apply(&self.running, services, broker);
        }
        if let Err(message) = &result {
            tracing::error!("config reload: {message}; keeping the running config");
            let error = serde_json::json!({ "message": message });
            if let Err(err) = broker.publish("config.error", error) {
                tracing::warn!("publishing config.error: {err}");
            }
        }
        // Crash-stopped surfaces get another try either way (W0-36).
        app.retry_stopped();
        let requests: Vec<RequestId> = self.requests.borrow_mut().drain(..).collect();
        for request in requests {
            let reply = match &result {
                Ok(reply) => serde_json::to_value(reply).map_err(|e| ErrorPayload {
                    code: ErrorCode::Internal,
                    message: e.to_string(),
                }),
                Err(message) => Err(ErrorPayload {
                    code: ErrorCode::Internal,
                    message: format!("config reload failed, keeping the running config: {message}"),
                }),
            };
            broker.complete(request, reply);
        }
    }

    fn apply(&mut self, app: &mut App, broker: &mut Broker) -> Result<ReloadReply, String> {
        let new = load_shell(&self.env, &self.shell)?;
        for warning in &new.warnings {
            tracing::warn!("{warning}");
        }
        let diff = reload::diff(&self.running, &new);
        if !diff.surfaces.is_empty() {
            let configs = surface_configs(&new.config);
            let lock = lock_surface(&new.config);
            if lock.is_none() && !configs.iter().any(|surface| surface.enabled) {
                return Err("the shell enables no surfaces".into());
            }
            let mut recreate = diff.surfaces.changed.clone();
            recreate.extend(diff.surfaces.removed.iter().cloned());
            app.update_surfaces(configs, &recreate)?;
            app.set_lock_surface(lock);
            tracing::info!(
                "config reload: surfaces added {:?}, removed {:?}, recreated {:?}",
                diff.surfaces.added,
                diff.surfaces.removed,
                diff.surfaces.changed
            );
        }
        if let Some(settings) = &diff.settings {
            broker
                .publish("config.settings", Value::Object(settings.clone()))
                .map_err(|e| format!("publishing config.settings: {e}"))?;
            tracing::info!("config reload: [settings] changed");
        }
        if !diff.plugins.is_empty() {
            tracing::info!(
                "config reload: plugins added {:?}, removed {:?}, replaced {:?}, \
                 with new settings {:?}",
                diff.plugins.added,
                diff.plugins.removed,
                diff.plugins.replaced,
                diff.plugins.settings
            );
        }
        if !diff.restart.is_empty() {
            tracing::warn!(
                "config reload: {} changed and only take effect after a restart",
                diff.restart.join(", ")
            );
        }
        if diff.is_empty() {
            tracing::info!("config reload: nothing changed");
        }
        let reply = diff.reply();
        self.running = new;
        Ok(reply)
    }
}

fn read_text(kind: &str, path: &str) -> Result<String, RunError> {
    std::fs::read_to_string(path)
        .map_err(|e| RunError(format!("reading the shell's {kind} `{path}`: {e}")))
}

fn read_bundle(config: &Config) -> Result<Bundle, RunError> {
    let js = read_text("ui bundle", &config.ui)?;
    let mut css = String::new();
    for path in &config.css {
        css.push_str(&read_text("stylesheet", path)?);
        css.push('\n');
    }
    Ok(Bundle { js, css })
}

fn read_fonts(config: &Config) -> Result<Option<splinter_ui::FontContext>, RunError> {
    if config.fonts.is_empty() {
        return Ok(None);
    }
    let files = config
        .fonts
        .iter()
        .map(|path| {
            std::fs::read(path).map_err(|e| RunError(format!("reading font `{path}`: {e}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    splinter_ui::font_context(files)
        .map(Some)
        .map_err(fail("loading the shell's fonts"))
}

/// The configured layer surfaces. `splinter_ui` drops the disabled ones, orders the rest and places
/// them on the outputs.
fn surface_configs(config: &Config) -> Vec<SurfaceConfig> {
    config
        .surfaces
        .iter()
        .filter(|(_, surface)| surface.kind == config::SurfaceKind::Layer)
        .map(|(name, surface)| SurfaceConfig {
            spec: surface_spec(&config.app_id, name, surface),
            enabled: surface.enabled,
            order: surface.order,
            monitors: surface.monitors.clone(),
            singleton: surface.singleton,
            visible: surface.visible,
        })
        .collect()
}

/// The name of the enabled surface with `kind = "lock"`. The config allows one.
fn lock_surface(config: &Config) -> Option<String> {
    let mut surfaces = config.surfaces.iter();
    surfaces
        .find(|(_, surface)| surface.enabled && surface.kind == config::SurfaceKind::Lock)
        .map(|(name, _)| name.clone())
}

fn surface_spec(app_id: &str, name: &str, surface: &config::Surface) -> SurfaceSpec {
    use splinter_ui::{Anchor, Layer};
    let anchor = surface.anchor.iter().fold(Anchor::empty(), |all, edge| {
        all | match edge {
            config::Anchor::Left => Anchor::LEFT,
            config::Anchor::Right => Anchor::RIGHT,
            config::Anchor::Top => Anchor::TOP,
            config::Anchor::Bottom => Anchor::BOTTOM,
        }
    });
    SurfaceSpec {
        name: name.to_owned(),
        namespace: app_id.to_owned(),
        layer: match surface.layer {
            config::Layer::Background => Layer::Background,
            config::Layer::Bottom => Layer::Bottom,
            config::Layer::Top => Layer::Top,
            config::Layer::Overlay => Layer::Overlay,
        },
        anchor,
        width: surface.width,
        height: surface.height,
        exclusive_zone: surface.exclusive_zone,
        keyboard: match surface.keyboard {
            config::KeyboardMode::None => KeyboardInteractivity::None,
            config::KeyboardMode::Exclusive => KeyboardInteractivity::Exclusive,
            config::KeyboardMode::OnDemand => KeyboardInteractivity::OnDemand,
        },
        input: match surface.input {
            config::InputMode::Full => InputRegion::Full,
            config::InputMode::None => InputRegion::None,
        },
    }
}

/// Dev mode: read the bundle and its fonts again and rebuild the surfaces from them. A file
/// that can't be read leaves everything as it was.
fn reload(app: &mut App, config: &Config) {
    let read = read_bundle(config).and_then(|bundle| Ok((bundle, read_fonts(config)?)));
    match read {
        Ok((bundle, fonts)) => app.reload(bundle, fonts),
        Err(err) => tracing::error!("dev reload: {err}, keeping the old bundle"),
    }
}

/// Services the shell gets. More join as their modules expose a constructor. `lock` gets the proof
/// that unlocks the session.
fn declared_services(env: &Env, config: &Config, lock: Sender<Authenticated>) -> Vec<Service> {
    let mut services = vec![
        splinter_services::sysstat::service(),
        splinter_services::sysstat::gpu::service(),
        splinter_services::sysstat::temps::service(),
        splinter_services::sysstat::net::service(),
        splinter_services::hyprland::service(),
        splinter_services::audio::service(),
        splinter_services::power::service(),
        splinter_services::brightness::service(),
        splinter_services::mpris::service(),
        splinter_services::tray::service(config::paths::cache_dir(env, &config.app_id)),
        splinter_services::bluetooth::service(),
        splinter_services::network::service(),
        splinter_services::notifications::service(config::paths::cache_dir(env, &config.app_id)),
        splinter_services::session::service(),
        splinter_services::auth::service_reporting(lock),
        splinter_services::polkit::service(),
        splinter_services::image::service(config::paths::cache_dir(env, &config.app_id)),
        splinter_services::apps::service(splinter_services::apps::Options::from_env(
            config::paths::state_dir(env, &config.app_id),
        )),
        splinter_services::fs::service(),
        splinter_services::greetd::service(),
    ];
    if splinter_services::dev::enabled(std::env::var_os("SPLINTER_DEV").as_deref()) {
        let files = std::iter::once(&config.ui)
            .chain(&config.css)
            .chain(&config.fonts)
            .map(PathBuf::from)
            .collect();
        services.push(splinter_services::dev::service(files));
    }
    services
}

/// Runs `shell` until its last surface closes or SIGINT/SIGTERM arrives.
pub fn run(shell: &OsStr) -> Result<(), RunError> {
    let env = Env::from_process().map_err(|e| RunError(format!("reading the environment: {e}")))?;
    let Prepared {
        loaded,
        app: app_config,
    } = prepare(&env, shell)?;
    let config = loaded.config.clone();
    crate::log::init(config.log_level, &config.app_id);
    tracing::info!("starting");
    for warning in &loaded.warnings {
        tracing::warn!("{warning}");
    }
    for error in &loaded.skipped {
        tracing::error!("{error}; starting without this plugin");
    }

    let mut event_loop: EventLoop<'static, App> =
        EventLoop::try_new().map_err(|e| RunError(format!("creating the event loop: {e}")))?;
    let handle = event_loop.handle();

    // Signals first: the mask they set is inherited by every thread spawned after, so the
    // services thread can't take SIGINT or SIGTERM away from the loop.
    let stop = Rc::new(Cell::new(false));
    let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP])
        .map_err(|e| RunError(format!("listening for signals: {e}")))?;
    let stop_flag = stop.clone();
    let signalled = Rc::new(Cell::new(false));
    let hup = signalled.clone();
    handle
        .insert_source(signals, move |event, _, _| {
            if event.signal() == Signal::SIGHUP {
                tracing::info!("received SIGHUP, reloading the config");
                hup.set(true);
                return;
            }
            tracing::info!("received {:?}, shutting down", event.signal());
            stop_flag.set(true);
        })
        .map_err(|e| RunError(format!("listening for signals: {e}")))?;

    let mut broker = Broker::new();
    let mut ui_state = UiState::register(&mut broker).map_err(|e| RunError(e.to_string()))?;
    let mut config_reload = ConfigReload {
        env: env.clone(),
        shell: shell.to_owned(),
        running: loaded,
        requests: Rc::default(),
        signalled,
    };
    config_reload.register(&mut broker)?;
    let settings = Value::Object(config.settings.clone());
    broker
        .publish("config.settings", settings)
        .map_err(|e| RunError(format!("publishing config.settings: {e}")))?;

    let (mut services, messages) =
        Services::spawn().map_err(|e| RunError(format!("starting the services thread: {e}")))?;
    // The only way to unlock (`splinter_ui::App::authenticated`). It is private to these two, and each
    // proof is used up here, the moment it arrives.
    let (lock, proofs) = calloop::channel::channel::<Authenticated>();
    handle
        .insert_source(proofs, |event, _, app| {
            if let Event::Msg(proof) = event {
                app.authenticated(proof.began());
            }
        })
        .map_err(|e| RunError(format!("connecting the session lock: {e}")))?;
    for service in declared_services(&env, &config, lock) {
        services
            .register(&mut broker, service)
            .map_err(|e| RunError(format!("registering a service: {e}")))?;
    }
    // The loop's data is the `App`, so service messages wait here for the end of the turn.
    let inbox: Rc<RefCell<VecDeque<ServiceMessage>>> = Rc::default();
    let queued = inbox.clone();
    handle
        .insert_source(messages, move |event, _, _| {
            if let Event::Msg(message) = event {
                queued.borrow_mut().push_back(message);
            }
        })
        .map_err(|e| RunError(format!("connecting the services thread: {e}")))?;

    // Before the loop runs, so a second instance fails here rather than serving nothing.
    let socket_path = config::paths::socket_path(&env, &config.app_id);
    let (socket_service, mut clients, socket_events) = socket::serve(&socket_path)
        .map_err(|e| RunError(format!("opening {}: {e}", socket_path.display())))?;
    services
        .register(&mut broker, socket_service)
        .map_err(|e| RunError(format!("registering the socket server: {e}")))?;
    let socket_inbox: Rc<RefCell<VecDeque<SocketEvent>>> = Rc::default();
    let queued = socket_inbox.clone();
    handle
        .insert_source(socket_events, move |event, _, _| {
            if let Event::Msg(event) = event {
                queued.borrow_mut().push_back(event);
            }
        })
        .map_err(|e| RunError(format!("connecting the socket server: {e}")))?;
    tracing::info!("serving the bus on {}", socket_path.display());

    let (mut plugins, wakeups) =
        Plugins::new().map_err(|e| RunError(format!("setting up plugins: {e}")))?;
    handle
        .insert_source(wakeups, |(), (), _| {})
        .map_err(|e| RunError(format!("connecting the plugins: {e}")))?;

    let result = run_loop(
        &mut event_loop,
        app_config,
        &config,
        &stop,
        &mut broker,
        &mut services,
        &mut ui_state,
        &inbox,
        &socket_inbox,
        &mut clients,
        &mut config_reload,
        &mut plugins,
    );

    // First, while the services thread that supervises them is still there.
    plugins.shutdown(&mut broker);
    if !services.shutdown(&mut broker, SHUTDOWN_GRACE) {
        tracing::warn!("some services did not stop within {SHUTDOWN_GRACE:?}");
    }
    tracing::info!("stopped");
    result
}

#[allow(clippy::too_many_arguments)]
fn run_loop(
    event_loop: &mut EventLoop<'static, App>,
    app_config: AppConfig,
    config: &Config,
    stop: &Cell<bool>,
    broker: &mut Broker,
    services: &mut Services,
    ui_state: &mut UiState,
    inbox: &RefCell<VecDeque<ServiceMessage>>,
    socket_inbox: &RefCell<VecDeque<SocketEvent>>,
    clients: &mut Clients,
    config_reload: &mut ConfigReload,
    plugins: &mut Plugins,
) -> Result<(), RunError> {
    let mut app = App::new(event_loop.handle(), app_config).map_err(RunError)?;
    app.register_commands(broker).map_err(RunError)?;
    let surfaces = surface_configs(config);
    let lock = lock_surface(config);
    if lock.is_none() && !surfaces.iter().any(|surface| surface.enabled) {
        return Err(RunError("the shell enables no surfaces".into()));
    }
    app.set_lock_surface(lock);
    app.set_surfaces(surfaces).map_err(RunError)?;
    // Dev mode registered the `dev` service; without it the subscription fails.
    let dev_reload = splinter_services::dev::enabled(std::env::var_os("SPLINTER_DEV").as_deref())
        .then(|| DevReload::subscribe(broker))
        .transpose()
        .map_err(RunError)?;
    let mut changed = false;
    // Last, so a shell that can't start doesn't start them.
    plugins.apply(&config_reload.running, services, broker);

    while !app.is_done() && !stop.get() {
        event_loop
            .dispatch(app.timeout(), &mut app)
            .map_err(|e| RunError(format!("event loop: {e}")))?;
        app.after_dispatch();
        // Every add, change and removal of an output; the first turn publishes the start state.
        if let Some(monitors) = app.take_monitors()
            && let Err(err) = broker.publish("shell.monitors", monitors)
        {
            tracing::warn!("publishing shell.monitors: {err}");
        }
        while let Some(message) = inbox.borrow_mut().pop_front() {
            services.apply(broker, message);
        }
        while let Some(event) = socket_inbox.borrow_mut().pop_front() {
            clients.apply(broker, event);
        }
        plugins.receive();
        // Before the pump, so the replies go out in this turn.
        if config_reload.pending() {
            config_reload.run(&mut app, broker, services, plugins);
        }
        app.pump_bus(
            broker,
            |broker| {
                ui_state.run(broker);
                plugins.sync(broker);
                while let Some(transition) = broker.drain_transition() {
                    services.forward(&transition);
                    plugins.forward(&transition);
                }
            },
            // The clients that aren't surfaces are the socket's and the dev reload's.
            |outbound| {
                if dev_reload
                    .as_ref()
                    .is_some_and(|dev| dev.is_change(&outbound))
                {
                    changed = true;
                } else {
                    clients.deliver(&outbound);
                }
            },
        );
        if std::mem::take(&mut changed) {
            reload(&mut app, config);
        }
    }
    if !stop.get() {
        tracing::info!("the last surface closed");
    }
    // Dropping the app removes the surfaces, then closes the connection.
    drop(app);
    Ok(())
}
