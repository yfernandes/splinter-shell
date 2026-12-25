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
use std::time::{Duration, Instant};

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

use crate::config::load::{Layers, Loaded, load_layers};
use crate::config::{self, Config, paths::Env};
use crate::lua::{LayerResult, LuaHost, RELOAD_PATIENCE};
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
    /// The Lua thread, with its VMs, if the shell has Lua files.
    lua: LuaHost,
    /// What went wrong in the Lua layers. For the log, which doesn't exist yet.
    lua_errors: Vec<String>,
}

/// Resolves `shell`, loads and merges its config layers and reads its bundle.
fn prepare(env: &Env, shell: &OsStr) -> Result<Prepared, RunError> {
    let layers = load_layers(env, shell).map_err(RunError)?;
    let mut lua = LuaHost::new();
    let mut lua_errors = Vec::new();
    let loaded = load_at_startup(env, &layers, &mut lua, &mut lua_errors).map_err(RunError)?;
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
    Ok(Prepared {
        loaded,
        app,
        lua,
        lua_errors,
    })
}

/// The config at startup: the TOML layers, then the Lua files on top. Nothing is running yet, so
/// this waits for the scripts (at most `CONFIG_BUDGET` plus `GRACE`), and a Lua file that
/// fails is left out instead of stopping the shell: its error goes to `errors`.
fn load_at_startup(
    env: &Env,
    layers: &Layers,
    lua: &mut LuaHost,
    errors: &mut Vec<String>,
) -> Result<Loaded, String> {
    if layers.lua.is_empty() {
        return layers.finish(env, &[]);
    }
    let results = match lua.configure_and_wait(layers.lua.clone()) {
        Ok(results) => results,
        Err(err) => {
            errors.push(format!("{err}; starting without the Lua files"));
            return layers.finish(env, &[]);
        }
    };
    let mut given = Vec::new();
    for LayerResult { layer, outcome } in results {
        match outcome {
            Ok(partial) => given.push((layer, partial)),
            Err(err) => errors.push(format!("{err}; starting without this file")),
        }
    }
    match layers.finish(env, &given) {
        Ok(loaded) => {
            lua.adopt();
            Ok(loaded)
        }
        // Each file was fine alone and they don't fit the rest: the plain TOML config is what
        // the shell's author and the user wrote down, so start with that.
        Err(err) if !given.is_empty() => {
            errors.push(format!("{err}; starting without the Lua files"));
            lua.discard();
            layers.finish(env, &[])
        }
        Err(err) => Err(err),
    }
}

/// The Lua thread's answer to a reload: the reload's id and what each file gave.
type Answer = (u64, Vec<LayerResult>);

/// A reload that waits for the Lua thread.
struct Waiting {
    id: u64,
    layers: Layers,
    /// The `shell.reload` requests this reload answers.
    requests: Vec<RequestId>,
    /// After this the thread is given up on.
    give_up: Instant,
}

/// `shell.reload` and SIGHUP (`docs/config.md` → Reload): read every layer again and apply
/// what changed. A config that doesn't load keeps the running one.
///
/// The Lua files run on the Lua thread, so the loop goes on while they do: the reload starts, the
/// thread answers through a channel, and the reload finishes in a later turn. The main thread
/// never waits for a script. Only a thread stuck in a native function can't answer, and after
/// [`RELOAD_PATIENCE`] the reload fails and the thread is let go.
struct ConfigReload {
    env: Env,
    shell: OsString,
    /// The running config.
    running: Loaded,
    /// `shell.reload` requests waiting for an answer.
    requests: Rc<RefCell<VecDeque<RequestId>>>,
    /// SIGHUP arrived.
    signalled: Rc<Cell<bool>>,
    lua: LuaHost,
    /// Answers from the Lua thread, with the id of the reload they belong to.
    answers: Rc<RefCell<VecDeque<Answer>>>,
    to_main: Sender<Answer>,
    /// The reload that is waiting for Lua, if any. Others queue behind it.
    waiting: Option<Waiting>,
    reloads: u64,
}

impl ConfigReload {
    /// `handle` is where the Lua thread's answers wake the loop.
    fn new<D>(
        env: Env,
        shell: OsString,
        running: Loaded,
        mut lua: LuaHost,
        signalled: Rc<Cell<bool>>,
        handle: &calloop::LoopHandle<'_, D>,
    ) -> Result<Self, RunError> {
        let (to_main, answers_in) = calloop::channel::channel::<Answer>();
        let answers: Rc<RefCell<VecDeque<Answer>>> = Rc::default();
        let queued = answers.clone();
        handle
            .insert_source(answers_in, move |event, _, _| {
                if let Event::Msg(answer) = event {
                    queued.borrow_mut().push_back(answer);
                }
            })
            .map_err(|e| RunError(format!("connecting the Lua thread: {e}")))?;
        lua.connect(handle)
            .map_err(|e| RunError(format!("connecting the Lua thread: {e}")))?;
        Ok(Self {
            env,
            shell,
            running,
            requests: Rc::default(),
            signalled,
            lua,
            answers,
            to_main,
            waiting: None,
            reloads: 0,
        })
    }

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

    /// There is something to do this turn: start a reload, or finish the one that was waiting.
    fn pending(&self) -> bool {
        match &self.waiting {
            Some(waiting) => !self.answers.borrow().is_empty() || Instant::now() >= waiting.give_up,
            None => self.signalled.get() || !self.requests.borrow().is_empty(),
        }
    }

    /// How long the loop may sleep before the waiting reload gives up on the Lua thread.
    fn timeout(&self) -> Option<Duration> {
        let waiting = self.waiting.as_ref()?;
        Some(waiting.give_up.saturating_duration_since(Instant::now()))
    }

    /// Starts a reload for everything that asked since the last turn, or finishes the waiting one.
    fn run(
        &mut self,
        app: &mut App,
        broker: &mut Broker,
        services: &mut Services,
        plugins: &mut Plugins,
    ) {
        let (requests, loaded, vms) = match self.waiting.take() {
            Some(waiting) => match self.answer(&waiting) {
                Some(result) => (waiting.requests, result, Vms::New),
                None => {
                    self.waiting = Some(waiting);
                    return;
                }
            },
            None => match self.begin() {
                Begun::Done(requests, result, vms) => (requests, result, vms),
                Begun::Waiting(waiting) => {
                    self.waiting = Some(waiting);
                    return;
                }
            },
        };
        let result = loaded.and_then(|new| self.apply(app, broker, new));
        if result.is_ok() {
            self.keep(vms);
            plugins.apply(&self.running, services, broker);
        } else {
            self.lua.discard();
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

    /// The reload was applied: its VMs are the running ones and the old ones end.
    fn keep(&mut self, vms: Vms) {
        match vms {
            Vms::New => self.lua.adopt(),
            // The thread ends by itself and drops the VMs of the files that are gone.
            Vms::Gone => self.lua.abandon(),
        }
    }

    /// Reads the TOML layers, which is quick, and sends the Lua files on their way.
    fn begin(&mut self) -> Begun {
        self.signalled.set(false);
        let requests: Vec<RequestId> = self.requests.borrow_mut().drain(..).collect();
        let layers = match load_layers(&self.env, &self.shell) {
            Ok(layers) => layers,
            Err(err) => return Begun::Done(requests, Err(err), Vms::New),
        };
        if layers.lua.is_empty() {
            return Begun::Done(requests, strict(&layers, &self.env, &[]), Vms::Gone);
        }
        self.reloads += 1;
        let id = self.reloads;
        let to_main = self.to_main.clone();
        let sent = self.lua.configure(layers.lua.clone(), move |results| {
            let _ = to_main.send((id, results));
        });
        match sent {
            Ok(()) => Begun::Waiting(Waiting {
                id,
                layers,
                requests,
                give_up: Instant::now() + RELOAD_PATIENCE,
            }),
            Err(err) => Begun::Done(requests, Err(err), Vms::New),
        }
    }

    /// The reload's config, once the Lua thread has answered. `None` while it hasn't.
    fn answer(&mut self, waiting: &Waiting) -> Option<Result<Loaded, String>> {
        let results = {
            let mut answers = self.answers.borrow_mut();
            // An answer to a reload that was given up on arrives late; it isn't this one's.
            answers.retain(|(id, _)| *id >= waiting.id);
            let at = answers.iter().position(|(id, _)| *id == waiting.id);
            at.and_then(|at| answers.remove(at))
                .map(|(_, results)| results)
        };
        let Some(results) = results else {
            if Instant::now() < waiting.give_up {
                return None;
            }
            self.lua.abandon();
            return Some(Err(format!(
                "the Lua files didn't finish within {RELOAD_PATIENCE:?}"
            )));
        };
        let mut given = Vec::new();
        for LayerResult { layer, outcome } in results {
            match outcome {
                Ok(partial) => given.push((layer, partial)),
                // Unlike at startup there is a config to keep, so one bad file is a bad reload.
                Err(err) => return Some(Err(err)),
            }
        }
        Some(strict(&waiting.layers, &self.env, &given))
    }

    fn apply(
        &mut self,
        app: &mut App,
        broker: &mut Broker,
        new: Loaded,
    ) -> Result<ReloadReply, String> {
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

/// Which VMs belong to the config a reload loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Vms {
    /// The ones its scripts just ran in.
    New,
    /// None: the shell has no Lua files any more.
    Gone,
}

/// How a reload began.
enum Begun {
    /// It is over already, with this result for these requests.
    Done(Vec<RequestId>, Result<Loaded, String>, Vms),
    /// It waits for the Lua thread.
    Waiting(Waiting),
}

/// For a reload: one plugin that can't run fails it, so that the running config stays.
fn strict(
    layers: &Layers,
    env: &Env,
    lua: &[(config::paths::LuaLayer, config::PartialConfig)],
) -> Result<Loaded, String> {
    let mut loaded = layers.finish(env, lua)?;
    if loaded.skipped.is_empty() {
        Ok(loaded)
    } else {
        Err(loaded.skipped.swap_remove(0))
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
        lua,
        lua_errors,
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
    for error in &lua_errors {
        tracing::error!("lua: {error}");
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
    let mut config_reload = ConfigReload::new(
        env.clone(),
        shell.to_owned(),
        loaded,
        lua,
        signalled,
        &handle,
    )?;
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

    // Its VMs are dropped on its own thread, so give it a moment; a thread stuck in a native
    // function is left to the process exit.
    config_reload.lua.shutdown(Duration::from_millis(200));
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
        // A reload that waits for Lua also wakes the loop when it is due to give up.
        let timeout = match (app.timeout(), config_reload.timeout()) {
            (Some(frame), Some(lua)) => Some(frame.min(lua)),
            (frame, lua) => frame.or(lua),
        };
        event_loop
            .dispatch(timeout, &mut app)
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
        // Both closures need it, never at the same time.
        let lua = RefCell::new(&mut config_reload.lua);
        app.pump_bus(
            broker,
            |broker| {
                // First, so that what a script sends goes on to the others in this turn.
                lua.borrow_mut().settle(broker);
                ui_state.run(broker);
                plugins.sync(broker);
                lua.borrow_mut().retry(broker);
                while let Some(transition) = broker.drain_transition() {
                    services.forward(&transition);
                    plugins.forward(&transition);
                }
            },
            // The clients that aren't surfaces are the socket's, the scripts' and the dev reload's.
            |outbound| {
                if dev_reload
                    .as_ref()
                    .is_some_and(|dev| dev.is_change(&outbound))
                {
                    changed = true;
                } else if let Some(outbound) = lua.borrow_mut().deliver(outbound) {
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::lua::{CONFIG_BUDGET, GRACE};

    /// A shell directory, a config home and `Env`, removed on drop.
    struct Shell {
        root: PathBuf,
        /// Most of these start the Lua thread, and other tests count those.
        _threads: std::sync::MutexGuard<'static, ()>,
    }

    impl Shell {
        fn new(manifest_extra: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "splinter-run-lua-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&root);
            let shell = Self {
                root,
                _threads: crate::lua::tests::THREADS
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
            };
            shell.write(
                "shell/shell.toml",
                &format!(
                    "app_id = \"luatest\"\nui = \"ui.js\"\n{manifest_extra}\n\
                     [surfaces.bar]\nanchor = [\"top\", \"left\", \"right\"]\nheight = 30\n\
                     [settings]\nfrom_manifest = true\nwho = \"manifest\"\n"
                ),
            );
            shell
        }

        fn write(&self, rel: &str, contents: &str) {
            let full = self.root.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, contents).unwrap();
        }

        fn env(&self) -> Env {
            Env {
                xdg_config_home: Some(self.root.join("config").into_os_string()),
                cwd: self.root.clone(),
                ..Default::default()
            }
        }

        fn layers(&self) -> Layers {
            load_layers(&self.env(), self.root.join("shell").as_os_str()).unwrap()
        }

        /// Startup load with the Lua files; the log lines it would have written.
        fn startup(&self) -> (Result<Loaded, String>, Vec<String>, LuaHost) {
            let mut lua = LuaHost::new();
            let mut errors = Vec::new();
            let loaded = load_at_startup(&self.env(), &self.layers(), &mut lua, &mut errors);
            (loaded, errors, lua)
        }
    }

    impl Drop for Shell {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn who(loaded: &Loaded) -> &Value {
        &loaded.config.settings["who"]
    }

    #[test]
    fn a_shell_without_lua_files_starts_no_thread() {
        let shell = Shell::new("");
        shell.write("config/luatest/config.toml", "[settings]\nwho = \"toml\"\n");
        let (loaded, errors, lua) = shell.startup();
        assert_eq!(who(&loaded.unwrap()), "toml");
        assert!(errors.is_empty());
        assert!(!lua.is_running());
    }

    #[test]
    fn the_shells_lua_runs_first_and_the_users_after_it() {
        let shell = Shell::new("lua = \"shell.lua\"");
        shell.write(
            "config/luatest/config.toml",
            "[settings]\nwho = \"toml\"\ntoml_only = 1\n",
        );
        shell.write(
            "shell/shell.lua",
            "return { settings = { who = 'shell', shell_only = 2, both = 'shell' },\n  surfaces = { bar = { height = 50 } } }",
        );
        shell.write(
            "config/luatest/shell.lua",
            "return { settings = { who = 'user', both = 'user' },\n  surfaces = { extra = { anchor = {'top'}, width = 20, height = 5 } } }",
        );
        let (loaded, errors, mut lua) = shell.startup();
        let loaded = loaded.unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        // Lua is on top of the TOML layers, the user's on top of the shell's.
        assert_eq!(who(&loaded), "user");
        let settings = &loaded.config.settings;
        assert_eq!(settings["both"], "user");
        assert_eq!(settings["toml_only"], 1);
        assert_eq!(settings["shell_only"], 2);
        assert_eq!(settings["from_manifest"], true);
        assert_eq!(loaded.config.surfaces["bar"].height, 50);
        // A surface that only the user's Lua names is added, with a warning like config.toml's.
        assert!(loaded.config.surfaces.contains_key("extra"));
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("surface `extra` is not in the shell's manifest")),
            "{:?}",
            loaded.warnings
        );
        assert!(lua.is_running());
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn the_users_lua_alone_is_a_layer_too() {
        let shell = Shell::new("");
        shell.write(
            "config/luatest/shell.lua",
            "config({ settings = { who = 'user' } })",
        );
        let (loaded, errors, mut lua) = shell.startup();
        assert_eq!(who(&loaded.unwrap()), "user");
        assert!(errors.is_empty());
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn the_two_files_cannot_see_each_others_globals() {
        let shell = Shell::new("lua = \"shell.lua\"");
        shell.write("shell/shell.lua", "leak = 'shell'\nstring.upper = nil");
        shell.write(
            "config/luatest/shell.lua",
            "return { settings = { leak = tostring(leak), upper = type(string.upper) } }",
        );
        let (loaded, errors, mut lua) = shell.startup();
        let loaded = loaded.unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(loaded.config.settings["leak"], "nil");
        assert_eq!(loaded.config.settings["upper"], "function");
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_failing_file_is_left_out_and_the_rest_still_applies() {
        let shell = Shell::new("lua = \"shell.lua\"");
        shell.write("shell/shell.lua", "local x = 1\nerror('broken')");
        shell.write(
            "config/luatest/shell.lua",
            "return { settings = { who = 'user' } }",
        );
        let (loaded, errors, mut lua) = shell.startup();
        assert_eq!(who(&loaded.unwrap()), "user");
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("shell.lua:2: broken"), "{}", errors[0]);
        assert!(
            errors[0].contains("starting without this file"),
            "{}",
            errors[0]
        );
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn the_users_lua_cannot_set_what_config_toml_cannot() {
        let shell = Shell::new("");
        shell.write(
            "config/luatest/shell.lua",
            "return { ui = 'evil.js', settings = { who = 'user' } }",
        );
        let (loaded, errors, mut lua) = shell.startup();
        let loaded = loaded.unwrap();
        assert_eq!(who(&loaded), "manifest");
        assert!(
            errors[0].contains("user config cannot set `ui`"),
            "{errors:?}"
        );
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_file_that_never_returns_does_not_stop_the_shell_from_starting() {
        let shell = Shell::new("lua = \"shell.lua\"");
        shell.write("shell/shell.lua", "while true do end");
        shell.write(
            "config/luatest/shell.lua",
            "return { settings = { who = 'user' } }",
        );
        let started = Instant::now();
        let (loaded, errors, mut lua) = shell.startup();
        // The first file is out, the second is a short script and runs as usual.
        assert_eq!(who(&loaded.unwrap()), "user");
        assert!(
            started.elapsed() < CONFIG_BUDGET + GRACE,
            "{:?}",
            started.elapsed()
        );
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].contains("shell.lua: the script did not finish within 2s and was stopped"),
            "{}",
            errors[0]
        );
        assert!(
            errors[0].ends_with("starting without this file"),
            "{}",
            errors[0]
        );
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn layers_that_are_fine_alone_but_not_together_leave_the_toml_config() {
        let shell = Shell::new("");
        // Valid for the layer, refused by the whole config: a lock surface takes no `width`.
        shell.write(
            "config/luatest/shell.lua",
            "return { surfaces = { lock = { kind = 'lock', width = 5 } }, settings = { who = 'user' } }",
        );
        let (loaded, errors, mut lua) = shell.startup();
        let loaded = loaded.unwrap();
        assert_eq!(who(&loaded), "manifest");
        assert!(!loaded.config.surfaces.contains_key("lock"));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].ends_with("starting without the Lua files"),
            "{}",
            errors[0]
        );
        lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_missing_manifest_lua_is_a_warning_and_the_users_still_runs() {
        let shell = Shell::new("lua = \"missing.lua\"");
        shell.write(
            "config/luatest/shell.lua",
            "return { settings = { who = 'user' } }",
        );
        let layers = shell.layers();
        assert_eq!(layers.lua.len(), 1);
        let loaded = layers.finish(&shell.env(), &[]).unwrap();
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("missing.lua can't be read")),
            "{:?}",
            loaded.warnings
        );
    }

    // --- a reload does not wait on the main thread -----------------------------------------

    fn reload_for(shell: &Shell, event_loop: &calloop::EventLoop<'static, ()>) -> ConfigReload {
        let (loaded, _, lua) = {
            let layers = shell.layers();
            let loaded = layers.finish(&shell.env(), &[]).unwrap();
            (loaded, (), LuaHost::new())
        };
        ConfigReload::new(
            shell.env(),
            shell.root.join("shell").into_os_string(),
            loaded,
            lua,
            Rc::default(),
            &event_loop.handle(),
        )
        .unwrap()
    }

    #[test]
    fn a_reload_hands_the_scripts_to_the_thread_and_returns_at_once() {
        let shell = Shell::new("lua = \"shell.lua\"");
        // A script that takes a while but ends: the loop must not wait for it.
        shell.write(
            "shell/shell.lua",
            "local n = 0 for i = 1, 20000000 do n = n + i end\nreturn { settings = { who = 'slow' } }",
        );
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let mut reload = reload_for(&shell, &event_loop);
        reload.signalled.set(true);
        assert!(reload.pending());

        let started = Instant::now();
        let begun = reload.begin();
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "{:?}",
            started.elapsed()
        );
        let Begun::Waiting(waiting) = begun else {
            panic!("a reload with Lua files has to wait");
        };
        reload.waiting = Some(waiting);
        assert!(!reload.pending(), "nothing has answered yet");
        assert!(reload.timeout().unwrap() <= RELOAD_PATIENCE);

        // The loop turns while the thread works, and wakes when the answer comes.
        let mut turns = 0;
        while !reload.pending() && turns < 1000 {
            event_loop
                .dispatch(Some(Duration::from_millis(20)), &mut ())
                .unwrap();
            turns += 1;
        }
        assert!(reload.pending());
        let waiting = reload.waiting.take().unwrap();
        let loaded = reload
            .answer(&waiting)
            .expect("the answer is there")
            .unwrap();
        assert_eq!(who(&loaded), "slow");
        reload.lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_reload_without_the_lua_files_ends_their_thread() {
        let shell = Shell::new("");
        shell.write("config/luatest/shell.lua", "subscribe('system.cpu', print)");
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let mut reload = reload_for(&shell, &event_loop);
        let mut broker = Broker::new();
        reload.lua.configure_and_wait(shell.layers().lua).unwrap();
        reload.lua.adopt();
        assert!(reload.lua.is_running());
        while broker.watchers("system.cpu") == 0 {
            event_loop.dispatch(None, &mut ()).unwrap();
            reload.lua.settle(&mut broker);
        }

        std::fs::remove_file(shell.root.join("config/luatest/shell.lua")).unwrap();
        let Begun::Done(_, result, vms) = reload.begin() else {
            panic!("without Lua files there is nothing to wait for");
        };
        assert!(result.is_ok());
        assert_eq!(vms, Vms::Gone);
        reload.keep(vms);
        assert!(!reload.lua.is_running());
        reload.lua.settle(&mut broker);
        assert_eq!(broker.watchers("system.cpu"), 0);
    }

    #[test]
    fn a_reload_with_an_endless_script_fails_and_keeps_the_running_config() {
        let shell = Shell::new("lua = \"shell.lua\"");
        shell.write("shell/shell.lua", "while true do end");
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let mut reload = reload_for(&shell, &event_loop);
        let before = reload.running.clone();
        reload.signalled.set(true);
        let started = Instant::now();
        let Begun::Waiting(waiting) = reload.begin() else {
            panic!("a reload with Lua files has to wait");
        };
        assert!(started.elapsed() < Duration::from_millis(500));
        let mut result = None;
        while result.is_none() && started.elapsed() < Duration::from_secs(8) {
            event_loop
                .dispatch(Some(Duration::from_millis(50)), &mut ())
                .unwrap();
            result = reload.answer(&waiting);
        }
        let err = result.expect("answered").unwrap_err();
        assert!(
            err.contains("did not finish within 2s and was stopped"),
            "{err}"
        );
        // The loop's caller then keeps `running` and discards the new VMs.
        assert_eq!(reload.running, before);
        reload.lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn one_failing_file_fails_the_reload() {
        let shell = Shell::new("");
        shell.write(
            "config/luatest/shell.lua",
            "return { surfaces = { bar = { wdth = 1 } } }",
        );
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let mut reload = reload_for(&shell, &event_loop);
        reload.signalled.set(true);
        let Begun::Waiting(waiting) = reload.begin() else {
            panic!("waiting");
        };
        let mut result = None;
        while result.is_none() {
            event_loop
                .dispatch(Some(Duration::from_millis(50)), &mut ())
                .unwrap();
            result = reload.answer(&waiting);
        }
        let err = result.unwrap().unwrap_err();
        assert!(
            err.contains("surfaces.bar.wdth: unknown field `wdth`"),
            "{err}"
        );
        reload.lua.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_thread_that_does_not_answer_is_given_up_on() {
        let shell = Shell::new("");
        shell.write("config/luatest/shell.lua", "return {}");
        let event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let mut reload = reload_for(&shell, &event_loop);
        reload.signalled.set(true);
        let Begun::Waiting(mut waiting) = reload.begin() else {
            panic!("waiting");
        };
        // Its answer never comes (as if the thread were stuck in a native function).
        waiting.give_up = Instant::now();
        waiting.id += 1;
        assert!(reload.lua.is_running());
        let err = reload.answer(&waiting).expect("gives up").unwrap_err();
        assert!(err.contains("didn't finish within 4s"), "{err}");
        assert!(!reload.lua.is_running(), "the stuck thread is let go");
    }

    #[test]
    fn a_reload_without_lua_files_never_starts_a_thread() {
        let shell = Shell::new("");
        let event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let mut reload = reload_for(&shell, &event_loop);
        reload.signalled.set(true);
        let Begun::Done(requests, result, _) = reload.begin() else {
            panic!("no Lua, no waiting");
        };
        assert!(requests.is_empty());
        assert_eq!(result.unwrap().config, reload.running.config);
        assert!(!reload.lua.is_running());
        assert!(!reload.signalled.get());
    }
}
