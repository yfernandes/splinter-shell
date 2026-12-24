//! `splinter-shell [SHELL]`: load the config, then run the broker, the services thread and the
//! UI on one calloop loop until the last surface is gone or a signal arrives.
//!
//! Startup order: everything that can fail on the user's files (shell resolution, config, the
//! bundle and its fonts) runs before the Wayland connection. Shutdown order: services stop,
//! then the surfaces go with the `App`, then the connection.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use calloop::EventLoop;
use calloop::channel::Event;
use calloop::signals::{Signal, Signals};
use serde_json::Value;
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::shell::ReloadReply;
use splinter_ipc::ui_state::UiState;
use splinter_services::ctx::ServiceMessage;
use splinter_services::runtime::{Service, Services};
use splinter_services::socket::{self, Clients, SocketEvent};
use splinter_ui::{
    App, AppConfig, Bundle, DevReload, InputRegion, KeyboardInteractivity, SurfaceConfig,
    SurfaceSpec,
};

use crate::config::{self, Config, paths::Env};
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
    config: Config,
    app: AppConfig,
    /// Warnings found while loading, logged once the subscriber exists.
    warnings: Vec<String>,
}

/// Resolves `shell`, loads and merges its config layers and reads its bundle.
fn prepare(env: &Env, shell: &OsStr) -> Result<Prepared, RunError> {
    let (config, warnings) = load_config(env, shell)?;
    let app = AppConfig {
        bundle: read_bundle(&config)?,
        fonts: read_fonts(&config)?,
        renderer: match config.renderer {
            config::Renderer::Cpu => splinter_ui::Renderer::Cpu,
            config::Renderer::Gpu => splinter_ui::Renderer::Gpu,
        },
        // `SPLINTER_FRAME_STATS=1` logs a per-surface frame summary when each animation ends.
        frame_stats: std::env::var_os("SPLINTER_FRAME_STATS").as_deref()
            == Some(std::ffi::OsStr::new("1")),
    };
    Ok(Prepared {
        config,
        app,
        warnings,
    })
}

/// Resolves `shell` and loads, merges and validates its config layers, with the warnings found.
/// Startup and reload both read the config this way.
fn load_config(env: &Env, shell: &OsStr) -> Result<(Config, Vec<String>), RunError> {
    let manifest_path =
        config::paths::resolve_shell(env, shell).map_err(|e| RunError(e.to_string()))?;
    let manifest =
        config::load::load_manifest(&manifest_path).map_err(|e| RunError(e.to_string()))?;

    let mut warnings = Vec::new();
    let mut merged = manifest.clone();
    if let Some(app_id) = manifest
        .app_id
        .as_deref()
        .filter(|id| config::is_valid_app_id(id))
        && let Some(user_path) = config::paths::user_config_path(env, app_id)
    {
        let user =
            config::load::load_user_config(&user_path).map_err(|e| RunError(e.to_string()))?;
        let result = config::merge::merge_user(manifest, user);
        for name in &result.unknown_surfaces {
            warnings.push(format!(
                "{}: ignoring unknown surface `{name}`",
                user_path.display()
            ));
        }
        for name in &result.unknown_plugins {
            warnings.push(format!(
                "{}: ignoring unknown plugin `{name}`",
                user_path.display()
            ));
        }
        merged = result.config;
    }
    // The Lua layer (docs/config.md → Layering, step 4) arrives with W2-06.
    let config = merged
        .resolve()
        .map_err(|e| RunError(format!("{}: {e}", manifest_path.display())))?;
    Ok((config, warnings))
}

/// `shell.reload` and SIGHUP (`docs/config.md` → Reload): read every layer again and apply
/// what changed. A config that doesn't load keeps the running one.
struct ConfigReload {
    env: Env,
    shell: OsString,
    /// The running config.
    config: Config,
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
    fn run(&mut self, app: &mut App, broker: &mut Broker) {
        self.signalled.set(false);
        let result = self.apply(app, broker);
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
        let (new, warnings) = load_config(&self.env, &self.shell).map_err(|e| e.0)?;
        for warning in &warnings {
            tracing::warn!("{warning}");
        }
        let diff = reload::diff(&self.config, &new);
        if !diff.surfaces.is_empty() {
            let configs = surface_configs(&new);
            if !configs.iter().any(|surface| surface.enabled) {
                return Err("the shell enables no surfaces".into());
            }
            let mut recreate = diff.surfaces.changed.clone();
            recreate.extend(diff.surfaces.removed.iter().cloned());
            app.update_surfaces(configs, &recreate)?;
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
            // The supervisor that applies this is Wave 2 (docs/plugins.md → Lifecycle).
            tracing::info!(
                "config reload: plugins added {:?}, removed {:?}, changed {:?}; \
                 not applied until the plugin supervisor exists",
                diff.plugins.added,
                diff.plugins.removed,
                diff.plugins.changed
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
        self.config = new;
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

/// The configured surfaces. `splinter_ui` drops the disabled ones, orders the rest and places
/// them on the outputs.
fn surface_configs(config: &Config) -> Vec<SurfaceConfig> {
    config
        .surfaces
        .iter()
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

/// Services the shell gets. More join as their modules expose a constructor.
fn declared_services(env: &Env, config: &Config) -> Vec<Service> {
    let mut services = vec![
        splinter_services::sysstat::service(),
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
        config,
        app: app_config,
        warnings,
    } = prepare(&env, shell)?;
    crate::log::init(config.log_level, &config.app_id);
    tracing::info!("starting");
    for warning in &warnings {
        tracing::warn!("{warning}");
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
        config: config.clone(),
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
    for service in declared_services(&env, &config) {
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
    );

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
) -> Result<(), RunError> {
    let mut app = App::new(event_loop.handle(), app_config).map_err(RunError)?;
    app.register_commands(broker).map_err(RunError)?;
    let surfaces = surface_configs(config);
    if !surfaces.iter().any(|surface| surface.enabled) {
        return Err(RunError("the shell enables no surfaces".into()));
    }
    app.set_surfaces(surfaces).map_err(RunError)?;
    // Dev mode registered the `dev` service; without it the subscription fails.
    let dev_reload = splinter_services::dev::enabled(std::env::var_os("SPLINTER_DEV").as_deref())
        .then(|| DevReload::subscribe(broker))
        .transpose()
        .map_err(RunError)?;
    let mut changed = false;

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
        // Before the pump, so the replies go out in this turn.
        if config_reload.pending() {
            config_reload.run(&mut app, broker);
        }
        app.pump_bus(
            broker,
            |broker| {
                ui_state.run(broker);
                while let Some(transition) = broker.drain_transition() {
                    services.forward(&transition);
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
