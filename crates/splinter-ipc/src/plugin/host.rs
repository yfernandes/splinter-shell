//! The pure plugin host: sessions, grants, ownership, state, commands and events.
//!
//! One [`PluginHost`] holds every enabled package and at most one live connection ("instance")
//! per package. The supervisor feeds it lines and time, and drains messages, [`Action`]s and
//! broker operations. It never reads a clock, spawns, sleeps or touches a socket.
//!
//! Keys and payloads are never copied into error text, `Debug` output or [`Action`]s.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::codec::{Code, DecodeFailure, Kind, Line, Message, SppError, decode_line};
use super::key::{
    self, BUS_DROPPED, Capability, bus_service_channel, bus_service_key, config_key,
    export_channel, ext_channel, split_bus_service_key, split_plugin_key,
};
use super::{HostInfo, InstanceToken, Limits, PluginPackage, Time, Visibility, majors_by_name};
use crate::broker::{Broker, RemoteCall, RequestId};
use crate::envelope::{ErrorCode, ErrorPayload};
use crate::interest::{Edge, OwnerWatch, Transition};
use crate::schema::plugins::{
    PluginCrashReason, PluginKeyKind, PluginServiceState, PluginServiceStatus, PluginState,
    PluginsResolveArgs, PluginsResolveReply, RESOLVE,
};

/// One live connection (one service instance). Never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnId(u64);

/// A call in flight, as seen by whoever answers it outside the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CallId(u64);

/// Why the host wants a connection closed. The supervisor kills the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// The handshake was refused. Not restarted automatically.
    Rejected,
    /// Something other than `hello` came first. Not restarted automatically.
    Protocol,
    /// No `ready` before the start deadline (`crashed`, reason `start_timeout`).
    StartTimeout,
    /// The service fell behind its delivery bound (`crashed`, reason `overloaded`).
    Overloaded,
}

impl CloseReason {
    /// Whether the configured restart policy may restart the service.
    pub fn restartable(self) -> bool {
        matches!(self, Self::StartTimeout | Self::Overloaded)
    }
}

/// Something the process layer must do.
#[derive(Clone, PartialEq)]
pub enum Action {
    /// Close this connection and stop the process.
    Close {
        /// Connection to close.
        conn: ConnId,
        /// Why.
        reason: CloseReason,
    },
    /// A granted host capability was called. Answer with
    /// [`PluginHost::complete_host_call`] before the call's deadline.
    HostCall {
        /// Handle to answer with.
        call: CallId,
        /// Calling connection (for its grants).
        conn: ConnId,
        /// Absolute capability key.
        key: String,
        /// Arguments, absent preserved.
        payload: Option<Value>,
    },
}

impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Close { conn, reason } => f
                .debug_struct("Close")
                .field("conn", conn)
                .field("reason", reason)
                .finish(),
            Self::HostCall { call, conn, .. } => f
                .debug_struct("HostCall")
                .field("call", call)
                .field("conn", conn)
                .finish_non_exhaustive(),
        }
    }
}

/// Why a service is being stopped (`stop.reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// Disabled by the user.
    Disable,
    /// Package removed.
    Uninstall,
    /// Config or package reload.
    Reload,
    /// Shell shutting down.
    Shutdown,
}

impl StopReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Uninstall => "uninstall",
            Self::Reload => "reload",
            Self::Shutdown => "shutdown",
        }
    }
}

/// Who is reading, for access checks. Every typed-bus client is [`Consumer::Public`]: nothing
/// associates a frontend yet, and `hello.for` never produces [`Consumer::Associated`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consumer<'a> {
    /// Another plugin's service, by id.
    Plugin(&'a str),
    /// A frontend the host associated with this plugin id: private access to it.
    Associated(&'a str),
    /// An ordinary client: a shell's TS, Lua, `ctl`. Public exports only.
    Public,
}

/// A watcher-count edge on one of a plugin's exported channels.
#[derive(Clone, PartialEq, Eq)]
pub struct Demand {
    /// Plugin id.
    pub plugin: String,
    /// Whether `key` is state or an event.
    pub kind: PluginKeyKind,
    /// Local key the channel exports.
    pub key: String,
    /// Typed-bus channel.
    pub channel: String,
    /// Channel edge: first watcher or last watcher gone.
    pub edge: Edge,
    /// Set when this is also the plugin's first watched channel or last watched one.
    pub plugin_edge: Option<Edge>,
}

impl fmt::Debug for Demand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Demand")
            .field("plugin", &self.plugin)
            .field("kind", &self.kind)
            .field("edge", &self.edge)
            .field("plugin_edge", &self.plugin_edge)
            .finish_non_exhaustive()
    }
}

/// Why a package was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddError {
    /// Not `<namespace>/<name>`.
    InvalidId,
    /// Not a single channel segment.
    InvalidAlias,
    /// A plugin with this id is already registered.
    DuplicateId,
    /// A plugin with this alias is already registered.
    DuplicateAlias,
    /// `spec` is not 1.
    UnsupportedSpec,
    /// A declared key is not a valid local key, or targets the host-owned `config`.
    InvalidKey,
    /// A declared capability name or request is invalid.
    InvalidCapability,
}

impl fmt::Display for AddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidId => "invalid plugin id",
            Self::InvalidAlias => "invalid plugin alias",
            Self::DuplicateId => "duplicate plugin id",
            Self::DuplicateAlias => "duplicate plugin alias",
            Self::UnsupportedSpec => "unsupported spec version",
            Self::InvalidKey => "invalid provided key",
            Self::InvalidCapability => "invalid capability",
        })
    }
}

impl std::error::Error for AddError {}

/// Why a connection could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// No such package.
    UnknownPlugin,
    /// An instance of this plugin is still active.
    Duplicate,
}

/// Result of a successful [`PluginHost::add_plugin`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Registered {
    /// Public keys that cannot be a typed-bus channel (mixed case, odd characters), so they are
    /// not under `ext.<alias>.*`. Clients reach them through `plugins.resolve`. Don't log them:
    /// key names can be sensitive.
    pub unprojected: Vec<String>,
}

/// Wraps a state value for the typed bus, where an envelope has no way to say "absent".
/// The shape is [`PluginState`].
pub fn project_state(value: Option<&Value>) -> Value {
    serde_json::to_value(PluginState::from(value.cloned())).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    AwaitHello,
    Starting,
    Running,
    Stopping,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Stopped,
    Crashed(PluginCrashReason),
}

/// A message waiting for a service.
struct Queued {
    message: Message,
    /// An event, which may be dropped to make room.
    droppable: bool,
    size: usize,
}

struct Conn {
    plugin: String,
    token: InstanceToken,
    phase: Phase,
    opened: Time,
    grants: BTreeMap<String, u32>,
    held: BTreeMap<String, Option<Value>>,
    owned: BTreeSet<String>,
    handlers: BTreeSet<String>,
    watches: BTreeSet<String>,
    listens: BTreeSet<String>,
    queue: VecDeque<Queued>,
    /// Sum of the queued sizes.
    queued: usize,
    dropped: u64,
    next_req: u64,
    caller_ids: BTreeMap<String, CallId>,
    handler_ids: BTreeMap<String, CallId>,
}

struct Plugin {
    pkg: PluginPackage,
    public_state: BTreeSet<String>,
    public_commands: BTreeSet<String>,
    public_events: BTreeSet<String>,
}

enum Caller {
    Conn(ConnId, String),
    Broker(RequestId),
}

enum Handler {
    Conn(ConnId, String),
    Host,
}

struct Call {
    caller: Caller,
    handler: Handler,
    deadline: Time,
}

enum BrokerOp {
    Declare { channel: String, transient: bool },
    Undeclare(String),
    Publish { channel: String, payload: Value },
    RegisterCommand(String),
    UnregisterCommand(String),
    Complete(RequestId, Result<Value, ErrorPayload>),
}

/// The pure SPP host.
pub struct PluginHost {
    limits: Limits,
    info: HostInfo,
    clock: Time,
    plugins: BTreeMap<String, Plugin>,
    aliases: BTreeMap<String, String>,
    conns: BTreeMap<ConnId, Conn>,
    active: BTreeMap<String, ConnId>,
    next_conn: u64,
    next_call: u64,
    handlers: BTreeMap<String, ConnId>,
    watchers: BTreeMap<String, BTreeSet<ConnId>>,
    listeners: BTreeMap<String, BTreeSet<ConnId>>,
    state: BTreeMap<String, Value>,
    calls: BTreeMap<CallId, Call>,
    broker_calls: BTreeMap<RequestId, CallId>,
    actions: VecDeque<Action>,
    ops: VecDeque<BrokerOp>,
    command_channels: BTreeMap<String, (String, String)>,
    /// Declared channel to the plugin id, kind and local key it exports.
    exported: BTreeMap<String, (String, PluginKeyKind, String)>,
    demand: OwnerWatch,
}

impl fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginHost")
            .field("plugins", &self.plugins.len())
            .field("connections", &self.conns.len())
            .field("calls", &self.calls.len())
            .finish_non_exhaustive()
    }
}

fn err(code: Code, message: &str) -> SppError {
    SppError::new(code, message)
}

fn deadline_after(now: Time, ms: u64) -> Time {
    now.checked_add(Duration::from_millis(ms))
        .unwrap_or(Duration::MAX)
}

fn native_error(e: &SppError) -> ErrorPayload {
    let code = match e.code {
        Code::Invalid => ErrorCode::InvalidPayload,
        Code::NotFound | Code::Unavailable => ErrorCode::HandlerNotRegistered,
        _ => ErrorCode::Internal,
    };
    ErrorPayload {
        code,
        message: format!("{}: {}", e.code.as_str(), e.message),
    }
}

impl PluginHost {
    /// An empty host.
    pub fn new(info: HostInfo, limits: Limits) -> Self {
        Self {
            limits,
            info,
            clock: Duration::ZERO,
            plugins: BTreeMap::new(),
            aliases: BTreeMap::new(),
            conns: BTreeMap::new(),
            active: BTreeMap::new(),
            next_conn: 1,
            next_call: 1,
            handlers: BTreeMap::new(),
            watchers: BTreeMap::new(),
            listeners: BTreeMap::new(),
            state: BTreeMap::new(),
            calls: BTreeMap::new(),
            broker_calls: BTreeMap::new(),
            actions: VecDeque::new(),
            ops: VecDeque::from([BrokerOp::RegisterCommand(RESOLVE.to_owned())]),
            command_channels: BTreeMap::new(),
            exported: BTreeMap::new(),
            demand: OwnerWatch::new(),
        }
    }

    fn touch(&mut self, now: Time) {
        self.clock = self.clock.max(now);
    }

    // ---- packages -------------------------------------------------------------------------

    /// Registers a validated package. Nothing runs yet: no instance, no status.
    pub fn add_plugin(&mut self, pkg: PluginPackage) -> Result<Registered, AddError> {
        if !key::is_valid_plugin_id(&pkg.id) {
            return Err(AddError::InvalidId);
        }
        if !key::is_valid_alias(&pkg.alias) {
            return Err(AddError::InvalidAlias);
        }
        if self.plugins.contains_key(&pkg.id) {
            return Err(AddError::DuplicateId);
        }
        if self.aliases.contains_key(&pkg.alias) {
            return Err(AddError::DuplicateAlias);
        }
        if pkg.spec != 1 {
            return Err(AddError::UnsupportedSpec);
        }
        let mut plugin = Plugin {
            public_state: BTreeSet::new(),
            public_commands: BTreeSet::new(),
            public_events: BTreeSet::new(),
            pkg,
        };
        for provide in &plugin.pkg.provides {
            if Capability::parse(&provide.capability).is_none() {
                return Err(AddError::InvalidCapability);
            }
            let keys = provide
                .state
                .iter()
                .chain(&provide.commands)
                .chain(&provide.events);
            for local in keys {
                if !key::is_valid_local_key(local) || local == "config" {
                    return Err(AddError::InvalidKey);
                }
            }
        }
        for provide in &plugin.pkg.provides {
            if provide.visibility == Visibility::Public {
                plugin.public_state.extend(provide.state.iter().cloned());
                plugin
                    .public_commands
                    .extend(provide.commands.iter().cloned());
                plugin.public_events.extend(provide.events.iter().cloned());
            }
        }
        let id = plugin.pkg.id.clone();
        let alias = plugin.pkg.alias.clone();
        let mut registered = Registered::default();

        self.ops.push_back(BrokerOp::Declare {
            channel: bus_service_channel(&alias),
            transient: false,
        });
        let kinds = [
            (PluginKeyKind::State, &plugin.public_state),
            (PluginKeyKind::Event, &plugin.public_events),
            (PluginKeyKind::Command, &plugin.public_commands),
        ];
        for (kind, keys) in kinds {
            for local in keys {
                if ext_channel(&alias, local).is_none() {
                    registered.unprojected.push(local.clone());
                }
                let channel = export_channel(kind, &alias, local);
                if kind == PluginKeyKind::Command {
                    self.command_channels
                        .insert(channel, (id.clone(), local.clone()));
                    continue;
                }
                self.ops.push_back(BrokerOp::Declare {
                    channel: channel.clone(),
                    transient: kind == PluginKeyKind::Event,
                });
                if kind == PluginKeyKind::State {
                    self.ops.push_back(BrokerOp::Publish {
                        channel: channel.clone(),
                        payload: project_state(None),
                    });
                }
                self.exported
                    .insert(channel, (id.clone(), kind, local.clone()));
            }
        }
        self.aliases.insert(alias, id.clone());
        self.plugins.insert(id, plugin);
        Ok(registered)
    }

    /// Removes a package that has no live instance, with its host-owned keys and channels.
    pub fn remove_plugin(&mut self, id: &str) -> Result<(), OpenError> {
        if self.active.contains_key(id) {
            return Err(OpenError::Duplicate);
        }
        let Some(plugin) = self.plugins.remove(id) else {
            return Err(OpenError::UnknownPlugin);
        };
        self.set_key(&bus_service_key(id), None);
        self.set_key(&config_key(id), None);
        self.aliases.remove(&plugin.pkg.alias);
        let alias = plugin.pkg.alias;
        let owned: Vec<String> = self
            .exported
            .iter()
            .filter(|(_, (pid, _, _))| pid == id)
            .map(|(c, _)| c.clone())
            .collect();
        for channel in owned {
            self.exported.remove(&channel);
            self.ops.push_back(BrokerOp::Undeclare(channel));
        }
        self.command_channels.retain(|_, (pid, _)| pid != id);
        self.ops
            .push_back(BrokerOp::Undeclare(bus_service_channel(&alias)));
        let prefix = format!("plugin.{id}.");
        self.watchers.retain(|k, _| !k.starts_with(&prefix));
        self.listeners.retain(|k, _| !k.starts_with(&prefix));
        Ok(())
    }

    /// Sets the host-owned, private `plugin.<id>.config`. It survives service restarts.
    pub fn set_config(&mut self, id: &str, config: Option<Value>) {
        if self.plugins.contains_key(id) {
            self.set_key(&config_key(id), config);
        }
    }

    // ---- connections ----------------------------------------------------------------------

    /// Binds a new connection to plugin `id` and `token` and reports it `starting`.
    ///
    /// The connection's identity comes from here, never from `hello`.
    pub fn open(&mut self, id: &str, token: InstanceToken, now: Time) -> Result<ConnId, OpenError> {
        self.touch(now);
        if !self.plugins.contains_key(id) {
            return Err(OpenError::UnknownPlugin);
        }
        if self.active.contains_key(id) {
            return Err(OpenError::Duplicate);
        }
        let conn = ConnId(self.next_conn);
        self.next_conn += 1;
        self.conns.insert(
            conn,
            Conn {
                plugin: id.to_owned(),
                token,
                phase: Phase::AwaitHello,
                opened: self.clock,
                grants: BTreeMap::new(),
                held: BTreeMap::new(),
                owned: BTreeSet::new(),
                handlers: BTreeSet::new(),
                watches: BTreeSet::new(),
                listens: BTreeSet::new(),
                queue: VecDeque::new(),
                queued: 0,
                dropped: 0,
                next_req: 1,
                caller_ids: BTreeMap::new(),
                handler_ids: BTreeMap::new(),
            },
        );
        self.active.insert(id.to_owned(), conn);
        self.set_status(id, PluginServiceState::Starting, None);
        Ok(conn)
    }

    /// The registered package for `id`.
    #[cfg(test)]
    pub(crate) fn package(&self, id: &str) -> PluginPackage {
        self.plugins[id].pkg.clone()
    }

    /// Plugin id a live connection is bound to.
    pub fn plugin_of(&self, conn: ConnId) -> Option<&str> {
        self.conns.get(&conn).map(|c| c.plugin.as_str())
    }

    /// Instance token a connection was opened with.
    pub fn token_of(&self, conn: ConnId) -> Option<InstanceToken> {
        self.conns.get(&conn).map(|c| c.token)
    }

    /// Grants resolved for a connection: capability name to its one major.
    pub fn grants(&self, conn: ConnId) -> Option<&BTreeMap<String, u32>> {
        self.conns.get(&conn).map(|c| &c.grants)
    }

    /// Whether the service of `conn` reached `ready` and is not stopping.
    pub fn is_running(&self, conn: ConnId) -> bool {
        self.conns
            .get(&conn)
            .is_some_and(|c| c.phase == Phase::Running)
    }

    /// Pops the next message for the service, oldest first. A pending `bus.dropped` notice
    /// comes first.
    pub fn next_outbound(&mut self, conn: ConnId) -> Option<Message> {
        let c = self.conns.get_mut(&conn)?;
        if c.dropped > 0 {
            let count = std::mem::take(&mut c.dropped);
            return Some(
                Message::new(Kind::Event)
                    .with_key(BUS_DROPPED)
                    .with_payload(Some(json!({ "count": count }))),
            );
        }
        let next = c.queue.pop_front()?;
        c.queued -= next.size;
        Some(next.message)
    }

    /// Pops the next process-level action.
    pub fn drain_action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    /// Feeds one framed line.
    pub fn receive(&mut self, conn: ConnId, line: &[u8], now: Time) {
        self.touch(now);
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.phase == Phase::Closed {
            return;
        }
        self.receive_decoded(conn, decode_line(line, self.limits.max_line), now);
    }

    /// Like [`receive`](Self::receive) for a line that [`decode_line`] already decoded, so that
    /// a big one can be parsed on another thread.
    pub fn receive_decoded(
        &mut self,
        conn: ConnId,
        line: Result<Message, DecodeFailure>,
        now: Time,
    ) {
        self.touch(now);
        if self
            .conns
            .get(&conn)
            .is_none_or(|c| c.phase == Phase::Closed)
        {
            return;
        }
        match line {
            Ok(msg) => self.dispatch(conn, msg),
            Err(failure) => self.bad_line(conn, failure),
        }
    }

    /// Feeds one item from a [`LineSplitter`](super::codec::LineSplitter).
    pub fn receive_line(&mut self, conn: ConnId, line: Line, now: Time) {
        match line {
            Line::Complete(bytes) => self.receive(conn, &bytes, now),
            Line::Oversize => self.bad_line(
                conn,
                DecodeFailure {
                    error: super::codec::CodecError::TooLong,
                    id: None,
                },
            ),
        }
    }

    fn bad_line(&mut self, conn: ConnId, failure: DecodeFailure) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.phase == Phase::AwaitHello {
            self.reject_as(
                conn,
                Code::Invalid,
                "hello must be the first message",
                None,
                CloseReason::Protocol,
            );
            return;
        }
        if c.phase != Phase::Closed {
            let e = SppError::new(Code::Invalid, failure.error.to_string());
            self.reply_err(conn, failure.id, e);
        }
    }

    /// Advances deadlines: call timeouts and start timeouts.
    pub fn tick(&mut self, now: Time) {
        self.touch(now);
        let due: Vec<CallId> = self
            .calls
            .iter()
            .filter(|(_, call)| call.deadline <= self.clock)
            .map(|(id, _)| *id)
            .collect();
        for call in due {
            self.finish_call(
                call,
                Err(err(Code::Timeout, "command deadline passed")),
                true,
            );
        }
        let late: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(_, c)| {
                matches!(c.phase, Phase::AwaitHello | Phase::Starting)
                    && self.clock >= c.opened.saturating_add(self.limits.start_deadline)
            })
            .map(|(id, _)| *id)
            .collect();
        for conn in late {
            self.fail(conn, CloseReason::StartTimeout);
        }
    }

    /// The earliest time [`tick`](Self::tick) has work, or `None`. A supervisor sleeps until
    /// this instead of polling.
    pub fn next_deadline(&self) -> Option<Time> {
        let calls = self.calls.values().map(|c| c.deadline);
        let starts = self
            .conns
            .values()
            .filter(|c| matches!(c.phase, Phase::AwaitHello | Phase::Starting))
            .map(|c| c.opened.saturating_add(self.limits.start_deadline));
        calls.chain(starts).min()
    }

    /// The transport closed or the process exited. Cleans everything this instance owned and
    /// forgets the connection; later input for it is discarded. An exit nobody asked for is
    /// `crashed`, even with code 0.
    pub fn disconnect(&mut self, conn: ConnId, now: Time) {
        self.touch(now);
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        match c.phase {
            Phase::Closed => {}
            Phase::Stopping => self.end(conn, Outcome::Stopped),
            _ => self.end(conn, Outcome::Crashed(PluginCrashReason::Exit)),
        }
        self.conns.remove(&conn);
    }

    /// Cleanup keyed by instance token: ignored unless `token` is the live instance's.
    pub fn exited(&mut self, id: &str, token: InstanceToken, now: Time) {
        let live = self
            .active
            .get(id)
            .copied()
            .filter(|conn| self.conns.get(conn).is_some_and(|c| c.token == token));
        if let Some(conn) = live {
            self.disconnect(conn, now);
        }
    }

    /// Tells the service to clean up and exit. Calls into it fail from now on; it may still
    /// call out. The 3 s TERM and 2 s KILL timers belong to the supervisor.
    pub fn request_stop(&mut self, conn: ConnId, reason: StopReason, now: Time) {
        self.touch(now);
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if !matches!(c.phase, Phase::Starting | Phase::Running) {
            return;
        }
        c.phase = Phase::Stopping;
        let plugin = c.plugin.clone();
        self.unproject_commands(conn);
        self.enqueue(
            conn,
            Message::new(Kind::Stop).with_payload(Some(json!({ "reason": reason.as_str() }))),
            false,
        );
        self.set_status(&plugin, PluginServiceState::Stopping, None);
    }

    /// Sends `suspend` to every running service.
    pub fn suspend_all(&mut self) {
        self.broadcast_session(Kind::Suspend);
    }

    /// Sends `resume` to every running service.
    pub fn resume_all(&mut self) {
        self.broadcast_session(Kind::Resume);
    }

    fn broadcast_session(&mut self, kind: Kind) {
        let running: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(_, c)| c.phase == Phase::Running)
            .map(|(id, _)| *id)
            .collect();
        for conn in running {
            self.enqueue(conn, Message::new(kind), false);
        }
    }

    // ---- access ---------------------------------------------------------------------------

    /// Reads a state key as `who`. `Ok(None)` is absent, which is not null.
    ///
    /// Plugins read their own keys, other plugins' public state and `bus.service.*`. Ordinary
    /// clients read public state and `bus.service.*`. Private keys and config answer `denied`
    /// whether or not they exist.
    pub fn read_state(&self, who: &Consumer, key: &str) -> Result<Option<&Value>, SppError> {
        if self.may_read(who, key) {
            Ok(self.state.get(key))
        } else {
            Err(err(Code::Denied, "access denied"))
        }
    }

    fn may_read(&self, who: &Consumer, key: &str) -> bool {
        if let Some(id) = split_bus_service_key(key) {
            return self.plugins.contains_key(id);
        }
        let Some((id, local)) = split_plugin_key(key) else {
            return false;
        };
        let Some(plugin) = self.plugins.get(id) else {
            return false;
        };
        match who {
            Consumer::Plugin(me) | Consumer::Associated(me) if *me == id => true,
            _ => plugin.public_state.contains(local),
        }
    }

    fn may_use_event(&self, me: &str, key: &str) -> bool {
        split_plugin_key(key).is_some_and(|(id, local)| {
            id == me
                || self
                    .plugins
                    .get(id)
                    .is_some_and(|p| p.public_events.contains(local))
        })
    }

    fn own_local(&self, conn: ConnId, key: Option<&str>) -> Result<(String, String), SppError> {
        let Some(key) = key else {
            return Err(err(Code::Invalid, "missing key"));
        };
        let me = &self.conns[&conn].plugin;
        match split_plugin_key(key) {
            Some((id, local)) if id == me && local != "config" => {
                Ok((key.to_owned(), local.to_owned()))
            }
            _ => Err(err(Code::Denied, "key is outside the plugin's scope")),
        }
    }

    // ---- state ----------------------------------------------------------------------------

    fn state_channel(&self, key: &str) -> Option<String> {
        if let Some(id) = split_bus_service_key(key) {
            return Some(bus_service_channel(&self.plugins.get(id)?.pkg.alias));
        }
        let (id, local) = split_plugin_key(key)?;
        let plugin = self.plugins.get(id)?;
        plugin
            .public_state
            .contains(local)
            .then(|| export_channel(PluginKeyKind::State, &plugin.pkg.alias, local))
    }

    /// Writes or removes a key, notifying watchers and the typed bus. Deep-equal writes and
    /// removal of an absent key do nothing.
    fn set_key(&mut self, key: &str, value: Option<Value>) {
        if self.state.get(key) == value.as_ref() {
            return;
        }
        match &value {
            Some(v) => {
                self.state.insert(key.to_owned(), v.clone());
            }
            None => {
                self.state.remove(key);
            }
        }
        if let Some(channel) = self.state_channel(key) {
            self.ops.push_back(BrokerOp::Publish {
                channel,
                payload: project_state(value.as_ref()),
            });
        }
        let targets: Vec<ConnId> = self
            .watchers
            .get(key)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let msg = Message::new(Kind::Value).with_key(key).with_payload(value);
        for target in targets {
            self.enqueue(target, msg.clone(), false);
        }
    }

    fn set_status(
        &mut self,
        id: &str,
        state: PluginServiceState,
        reason: Option<PluginCrashReason>,
    ) {
        let status = PluginServiceStatus {
            state,
            since: self.clock.as_millis() as u64,
            reason,
        };
        let value = serde_json::to_value(status).unwrap_or_default();
        self.set_key(&bus_service_key(id), Some(value));
    }

    // ---- queues ---------------------------------------------------------------------------

    /// Queues a message for a service. Events are droppable; anything else that cannot fit
    /// fails the service as `overloaded`.
    fn enqueue(&mut self, conn: ConnId, message: Message, droppable: bool) {
        let (limit, max_bytes) = (self.limits.queue, self.limits.queue_bytes);
        let size = message.size();
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if c.phase == Phase::Closed {
            return;
        }
        // A message over the byte limit still goes into an empty queue: it fits a line.
        while c.queue.len() >= limit || (!c.queue.is_empty() && c.queued + size > max_bytes) {
            if let Some(at) = c.queue.iter().position(|q| q.droppable) {
                c.queued -= c.queue.remove(at).map_or(0, |q| q.size);
                c.dropped += 1;
            } else if droppable {
                c.dropped += 1;
                return;
            } else {
                self.fail(conn, CloseReason::Overloaded);
                return;
            }
        }
        c.queued += size;
        c.queue.push_back(Queued {
            message,
            droppable,
            size,
        });
    }

    fn reply_ok(&mut self, conn: ConnId, id: Option<String>) {
        if let Some(id) = id {
            self.enqueue(conn, Message::new(Kind::Result).with_id(id), false);
        }
    }

    fn reply_err(&mut self, conn: ConnId, id: Option<String>, e: SppError) {
        let mut msg = Message::new(Kind::Error).with_payload(Some(e.to_payload()));
        msg.id = id;
        self.enqueue(conn, msg, false);
    }

    // ---- ending a connection --------------------------------------------------------------

    fn fail(&mut self, conn: ConnId, reason: CloseReason) {
        let outcome = match reason {
            CloseReason::StartTimeout => Outcome::Crashed(PluginCrashReason::StartTimeout),
            CloseReason::Overloaded => Outcome::Crashed(PluginCrashReason::Overloaded),
            CloseReason::Rejected | CloseReason::Protocol => Outcome::Stopped,
        };
        if self
            .conns
            .get(&conn)
            .is_none_or(|c| c.phase == Phase::Closed)
        {
            return;
        }
        self.end(conn, outcome);
        self.actions.push_back(Action::Close { conn, reason });
    }

    fn reject(&mut self, conn: ConnId, code: Code, message: &str, caps: Option<Vec<String>>) {
        self.reject_as(conn, code, message, caps, CloseReason::Rejected);
    }

    fn reject_as(
        &mut self,
        conn: ConnId,
        code: Code,
        message: &str,
        caps: Option<Vec<String>>,
        reason: CloseReason,
    ) {
        let mut payload = Map::new();
        payload.insert("code".into(), Value::from(code.as_str()));
        payload.insert("message".into(), Value::from(message));
        if let Some(caps) = caps {
            payload.insert("caps".into(), json!(caps));
        }
        self.enqueue(
            conn,
            Message::new(Kind::Reject).with_payload(Some(Value::Object(payload))),
            false,
        );
        // Keep the queued `reject`: `end` leaves a rejected connection's queue alone.
        self.fail(conn, reason);
    }

    /// Removes everything an instance owned. The connection record stays, `Closed`, until
    /// [`disconnect`](Self::disconnect) so its last messages can still be drained.
    fn end(&mut self, conn: ConnId, outcome: Outcome) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        let keep_queue = c.queue.iter().any(|q| q.message.kind == Kind::Reject);
        c.phase = Phase::Closed;
        let plugin = c.plugin.clone();
        let handlers = std::mem::take(&mut c.handlers);
        let watches = std::mem::take(&mut c.watches);
        let listens = std::mem::take(&mut c.listens);
        let owned = std::mem::take(&mut c.owned);
        let handled_calls: Vec<CallId> = std::mem::take(&mut c.handler_ids).into_values().collect();
        let made_calls: Vec<CallId> = std::mem::take(&mut c.caller_ids).into_values().collect();
        c.held.clear();
        if !keep_queue {
            c.queue.clear();
            c.queued = 0;
            c.dropped = 0;
        }
        if self.active.get(&plugin) == Some(&conn) {
            self.active.remove(&plugin);
        }
        for call in handled_calls {
            self.finish_call(
                call,
                Err(err(Code::Unavailable, "handler disconnected")),
                false,
            );
        }
        for call in made_calls {
            self.abandon_call(call);
        }
        for key in handlers {
            self.handlers.remove(&key);
            self.unproject_command(&key);
        }
        for key in watches {
            if let Some(set) = self.watchers.get_mut(&key) {
                set.remove(&conn);
            }
        }
        for key in listens {
            if let Some(set) = self.listeners.get_mut(&key) {
                set.remove(&conn);
            }
        }
        for key in owned {
            self.set_key(&key, None);
        }
        match outcome {
            Outcome::Stopped => self.set_status(&plugin, PluginServiceState::Stopped, None),
            Outcome::Crashed(reason) => {
                self.set_status(&plugin, PluginServiceState::Crashed, Some(reason))
            }
        }
    }

    // ---- dispatch -------------------------------------------------------------------------

    fn dispatch(&mut self, conn: ConnId, msg: Message) {
        let phase = self.conns[&conn].phase;
        if phase == Phase::AwaitHello {
            if msg.kind == Kind::Hello {
                self.on_hello(conn, msg);
            } else {
                self.reject_as(
                    conn,
                    Code::Invalid,
                    "hello must be the first message",
                    None,
                    CloseReason::Protocol,
                );
            }
            return;
        }
        let id = msg.id.clone();
        let result = match msg.kind {
            Kind::Hello => Err(err(Code::Invalid, "hello was already received")),
            Kind::Ready => self.on_ready(conn),
            Kind::Set => self.on_set(conn, msg, true),
            Kind::Unset => self.on_set(conn, msg, false),
            Kind::Get => self.on_get(conn, msg),
            Kind::Watch => self.on_watch(conn, msg),
            Kind::Unwatch => self.on_unwatch(conn, msg),
            Kind::Handle => self.on_handle(conn, msg),
            Kind::Unhandle => self.on_unhandle(conn, msg),
            Kind::Call => self.on_call(conn, msg),
            Kind::Cancel => self.on_cancel(conn, msg),
            Kind::Result | Kind::Error => self.on_reply(conn, msg),
            Kind::Emit => self.on_emit(conn, msg),
            Kind::On => self.on_listen(conn, msg, true),
            Kind::Off => self.on_listen(conn, msg, false),
            Kind::Welcome
            | Kind::Reject
            | Kind::Stop
            | Kind::Suspend
            | Kind::Resume
            | Kind::Value
            | Kind::Event => Err(err(Code::Invalid, "message is not valid from a service")),
        };
        if let Err(e) = result {
            self.reply_err(conn, id, e);
        }
    }

    fn on_hello(&mut self, conn: ConnId, msg: Message) {
        let id = self.conns[&conn].plugin.clone();
        let pkg = self.plugins[&id].pkg.clone();
        let Some(Value::Object(body)) = msg.payload else {
            return self.reject(conn, Code::Invalid, "hello payload must be an object", None);
        };
        if body.contains_key("role") || body.contains_key("for") {
            return self.reject(
                conn,
                Code::Denied,
                "frontends connect through the host, not as services",
                None,
            );
        }
        if body.get("plugin").and_then(Value::as_str) != Some(id.as_str()) {
            return self.reject(
                conn,
                Code::Invalid,
                "plugin id does not match the package",
                None,
            );
        }
        if body.get("spec").and_then(Value::as_u64) != Some(u64::from(pkg.spec)) {
            return self.reject(conn, Code::Invalid, "unsupported spec version", None);
        }
        let (Some(requires), Some(optional)) = (
            parse_caps(body.get("requires")),
            parse_caps(body.get("optional")),
        ) else {
            return self.reject(conn, Code::Invalid, "capability lists are malformed", None);
        };
        let want = |v: &Vec<Capability>| v.iter().cloned().collect::<BTreeSet<_>>();
        if want(&requires) != want(&pkg.requires) || want(&optional) != want(&pkg.optional) {
            return self.reject(
                conn,
                Code::Invalid,
                "requests differ from the package",
                None,
            );
        }
        match self.resolve(&pkg) {
            Err((code, names)) => {
                self.reject(
                    conn,
                    code,
                    "required capabilities are not available",
                    Some(names),
                );
            }
            Ok(grants) => {
                let caps: Map<String, Value> = grants
                    .iter()
                    .map(|(name, major)| (name.clone(), Value::from(*major)))
                    .collect();
                let mut context = Map::new();
                context.insert("plugin".into(), Value::from(id.as_str()));
                context.insert(
                    "dirs".into(),
                    json!({
                        "package": pkg.dirs.package,
                        "data": pkg.dirs.data,
                        "cache": pkg.dirs.cache,
                    }),
                );
                if let Some(locale) = &self.info.locale {
                    context.insert("locale".into(), Value::from(locale.as_str()));
                }
                let welcome = json!({
                    "host": { "name": self.info.name, "version": self.info.version },
                    "caps": caps,
                    "context": context,
                });
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.grants = grants;
                    c.phase = Phase::Starting;
                }
                self.enqueue(
                    conn,
                    Message::new(Kind::Welcome).with_payload(Some(welcome)),
                    false,
                );
            }
        }
    }

    /// One major per capability: the highest in requests ∩ policy ∩ host support.
    #[allow(clippy::type_complexity)]
    fn resolve(&self, pkg: &PluginPackage) -> Result<BTreeMap<String, u32>, (Code, Vec<String>)> {
        let requested: BTreeSet<Capability> =
            pkg.requires.iter().chain(&pkg.optional).cloned().collect();
        let asked = majors_by_name(&requested);
        let host = majors_by_name(&self.info.supports);
        let policy = majors_by_name(&pkg.policy.allow);
        let mut grants = BTreeMap::new();
        let mut missing = Vec::new();
        let mut denied = false;
        for (name, majors) in &asked {
            let supported: BTreeSet<u32> = host
                .get(name)
                .map(|h| majors.intersection(h).copied().collect())
                .unwrap_or_default();
            let allowed: BTreeSet<u32> = if *name == "system.log" {
                supported.clone()
            } else {
                policy
                    .get(name)
                    .map(|p| supported.intersection(p).copied().collect())
                    .unwrap_or_default()
            };
            match allowed.last() {
                Some(major) => {
                    grants.insert((*name).to_owned(), *major);
                }
                None => {
                    let required = pkg.requires.iter().any(|c| c.name == *name);
                    if required {
                        denied |= !supported.is_empty();
                        missing.push((*name).to_owned());
                    }
                }
            }
        }
        if missing.is_empty() {
            Ok(grants)
        } else {
            let code = if denied {
                Code::Denied
            } else {
                Code::Unavailable
            };
            Err((code, missing))
        }
    }

    fn on_ready(&mut self, conn: ConnId) -> Result<(), SppError> {
        let c = self.conns.get_mut(&conn).expect("live connection");
        if c.phase != Phase::Starting {
            return Err(err(Code::Invalid, "ready is not valid now"));
        }
        c.phase = Phase::Running;
        let plugin = c.plugin.clone();
        let held = std::mem::take(&mut c.held);
        let handlers: Vec<String> = c.handlers.iter().cloned().collect();
        self.set_status(&plugin, PluginServiceState::Running, None);
        for (key, value) in held {
            // A service watching its own keys can overflow its queue here and be closed. Nothing
            // may be published for it after that, since its cleanup already ran.
            if !self.is_running(conn) {
                return Ok(());
            }
            if value.is_some()
                && let Some(c) = self.conns.get_mut(&conn)
            {
                c.owned.insert(key.clone());
            }
            self.set_key(&key, value);
        }
        if self.is_running(conn) {
            for key in handlers {
                self.project_command(&key);
            }
        }
        Ok(())
    }

    fn on_set(&mut self, conn: ConnId, msg: Message, set: bool) -> Result<(), SppError> {
        let (key, _) = self.own_local(conn, msg.key.as_deref())?;
        let value = if set {
            Some(
                msg.payload
                    .ok_or_else(|| err(Code::Invalid, "set needs a payload"))?,
            )
        } else {
            None
        };
        let c = self.conns.get_mut(&conn).expect("live connection");
        if c.phase == Phase::Starting {
            c.held.insert(key, value);
        } else {
            match &value {
                Some(_) => c.owned.insert(key.clone()),
                None => c.owned.remove(&key),
            };
            self.set_key(&key, value);
        }
        self.reply_ok(conn, msg.id);
        Ok(())
    }

    fn view(&self, conn: ConnId, key: &str) -> Option<Value> {
        let c = &self.conns[&conn];
        match c.held.get(key) {
            Some(held) => held.clone(),
            None => self.state.get(key).cloned(),
        }
    }

    fn reader(&self, conn: ConnId, key: Option<&str>) -> Result<String, SppError> {
        let key = key.ok_or_else(|| err(Code::Invalid, "missing key"))?;
        let me = &self.conns[&conn].plugin;
        if self.may_read(&Consumer::Plugin(me), key) {
            Ok(key.to_owned())
        } else {
            Err(err(Code::Denied, "access denied"))
        }
    }

    fn on_get(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let key = self.reader(conn, msg.key.as_deref())?;
        let id = msg
            .id
            .ok_or_else(|| err(Code::Invalid, "get needs an id"))?;
        let value = self.view(conn, &key);
        self.enqueue(
            conn,
            Message::new(Kind::Value)
                .with_id(id)
                .with_key(key)
                .with_payload(value),
            false,
        );
        Ok(())
    }

    fn on_watch(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let key = self.reader(conn, msg.key.as_deref())?;
        self.watchers.entry(key.clone()).or_default().insert(conn);
        self.conns
            .get_mut(&conn)
            .expect("live connection")
            .watches
            .insert(key.clone());
        // Snapshot and subscription happen in one step: nothing can interleave.
        let value = self.view(conn, &key);
        let mut snapshot = Message::new(Kind::Value).with_key(key).with_payload(value);
        snapshot.id = msg.id;
        self.enqueue(conn, snapshot, false);
        Ok(())
    }

    fn on_unwatch(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let key = msg.key.ok_or_else(|| err(Code::Invalid, "missing key"))?;
        if let Some(set) = self.watchers.get_mut(&key) {
            set.remove(&conn);
        }
        self.conns
            .get_mut(&conn)
            .expect("live connection")
            .watches
            .remove(&key);
        self.reply_ok(conn, msg.id);
        Ok(())
    }

    // ---- commands -------------------------------------------------------------------------

    fn on_handle(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let (key, _) = self.own_local(conn, msg.key.as_deref())?;
        if self.handlers.contains_key(&key) {
            return Err(err(Code::Conflict, "a handler is already registered"));
        }
        self.handlers.insert(key.clone(), conn);
        let c = self.conns.get_mut(&conn).expect("live connection");
        c.handlers.insert(key.clone());
        if c.phase == Phase::Running {
            self.project_command(&key);
        }
        self.reply_ok(conn, msg.id);
        Ok(())
    }

    fn on_unhandle(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let (key, _) = self.own_local(conn, msg.key.as_deref())?;
        let c = self.conns.get_mut(&conn).expect("live connection");
        if !c.handlers.remove(&key) {
            return Err(err(Code::NotFound, "no such handler"));
        }
        self.handlers.remove(&key);
        self.unproject_command(&key);
        self.reply_ok(conn, msg.id);
        Ok(())
    }

    fn command_channel(&self, key: &str) -> Option<String> {
        let (id, local) = split_plugin_key(key)?;
        let plugin = self.plugins.get(id)?;
        plugin
            .public_commands
            .contains(local)
            .then(|| export_channel(PluginKeyKind::Command, &plugin.pkg.alias, local))
    }

    fn project_command(&mut self, key: &str) {
        if let Some(channel) = self.command_channel(key) {
            self.ops.push_back(BrokerOp::RegisterCommand(channel));
        }
    }

    fn unproject_command(&mut self, key: &str) {
        if let Some(channel) = self.command_channel(key) {
            self.ops.push_back(BrokerOp::UnregisterCommand(channel));
        }
    }

    fn unproject_commands(&mut self, conn: ConnId) {
        let keys: Vec<String> = self.conns[&conn].handlers.iter().cloned().collect();
        for key in keys {
            self.unproject_command(&key);
        }
    }

    fn on_call(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let id = msg
            .id
            .ok_or_else(|| err(Code::Invalid, "call needs an id"))?;
        let key = msg.key.ok_or_else(|| err(Code::Invalid, "missing key"))?;
        if self.conns[&conn].caller_ids.contains_key(&id) {
            // No id on the reply: it would pass for the terminal reply of the call in flight.
            self.reply_err(
                conn,
                None,
                err(Code::Invalid, "request id is already in use"),
            );
            return Ok(());
        }
        let target = match self.resolve_target(conn, &key) {
            Ok(t) => t,
            Err(e) => {
                self.reply_err(conn, Some(id), e);
                return Ok(());
            }
        };
        if let Err(e) = self.start_call(
            Caller::Conn(conn, id.clone()),
            target,
            key,
            msg.payload,
            msg.timeout_ms,
        ) {
            self.reply_err(conn, Some(id), e);
        }
        Ok(())
    }

    fn resolve_target(&self, conn: ConnId, key: &str) -> Result<Handler, SppError> {
        let c = &self.conns[&conn];
        if let Some((pid, local)) = split_plugin_key(key) {
            let plugin = self
                .plugins
                .get(pid)
                .ok_or_else(|| err(Code::NotFound, "no such command"))?;
            if pid != c.plugin && !plugin.public_commands.contains(local) {
                return Err(err(Code::Denied, "access denied"));
            }
            return self
                .handler_conn(key)
                .map(|h| Handler::Conn(h, String::new()));
        }
        let granted = c.grants.keys().any(|name| {
            key.strip_prefix(name.as_str())
                .is_some_and(|r| r.starts_with('.'))
        });
        if granted {
            Ok(Handler::Host)
        } else {
            Err(err(Code::Denied, "access denied"))
        }
    }

    fn handler_conn(&self, key: &str) -> Result<ConnId, SppError> {
        self.handlers
            .get(key)
            .copied()
            .filter(|h| self.conns.get(h).is_some_and(|c| c.phase == Phase::Running))
            .ok_or_else(|| err(Code::Unavailable, "no running handler"))
    }

    fn start_call(
        &mut self,
        caller: Caller,
        target: Handler,
        key: String,
        payload: Option<Value>,
        timeout_ms: Option<u64>,
    ) -> Result<(), SppError> {
        let call_id = CallId(self.next_call);
        let deadline = match timeout_ms {
            Some(ms) => deadline_after(self.clock, ms),
            None => self.clock.saturating_add(self.limits.command_deadline),
        };
        let handler = match target {
            Handler::Host => {
                let Caller::Conn(conn, _) = &caller else {
                    return Err(err(Code::Denied, "access denied"));
                };
                self.actions.push_back(Action::HostCall {
                    call: call_id,
                    conn: *conn,
                    key,
                    payload,
                });
                Handler::Host
            }
            Handler::Conn(h, _) => {
                let hc = self.conns.get_mut(&h).expect("live handler");
                if hc.handler_ids.len() >= self.limits.max_inflight {
                    self.fail(h, CloseReason::Overloaded);
                    return Err(err(Code::Unavailable, "handler is overloaded"));
                }
                let hid = hc.next_req.to_string();
                hc.next_req += 1;
                hc.handler_ids.insert(hid.clone(), call_id);
                let mut call = Message::new(Kind::Call)
                    .with_id(hid.clone())
                    .with_key(key)
                    .with_payload(payload);
                call.timeout_ms = timeout_ms;
                self.enqueue(h, call, false);
                if !self.conns.get(&h).is_some_and(|c| c.phase != Phase::Closed) {
                    return Err(err(Code::Unavailable, "handler is overloaded"));
                }
                Handler::Conn(h, hid)
            }
        };
        self.next_call += 1;
        match &caller {
            Caller::Conn(conn, id) => {
                if let Some(c) = self.conns.get_mut(conn) {
                    c.caller_ids.insert(id.clone(), call_id);
                }
            }
            Caller::Broker(request) => {
                self.broker_calls.insert(*request, call_id);
            }
        }
        self.calls.insert(
            call_id,
            Call {
                caller,
                handler,
                deadline,
            },
        );
        Ok(())
    }

    /// Delivers the single terminal reply of a call and forgets it. `notify_handler` sends a
    /// best-effort `cancel` to the handler (timeouts and cancellation).
    fn finish_call(
        &mut self,
        call_id: CallId,
        result: Result<Option<Value>, SppError>,
        notify_handler: bool,
    ) {
        let Some(call) = self.calls.remove(&call_id) else {
            return;
        };
        if let Handler::Conn(h, hid) = &call.handler {
            if let Some(hc) = self.conns.get_mut(h) {
                hc.handler_ids.remove(hid);
            }
            if notify_handler {
                self.enqueue(*h, Message::new(Kind::Cancel).with_id(hid.clone()), false);
            }
        }
        match call.caller {
            Caller::Conn(conn, id) => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.caller_ids.remove(&id);
                }
                let msg = match result {
                    Ok(payload) => Message::new(Kind::Result).with_id(id).with_payload(payload),
                    Err(e) => Message::new(Kind::Error)
                        .with_id(id)
                        .with_payload(Some(e.to_payload())),
                };
                self.enqueue(conn, msg, false);
            }
            Caller::Broker(request) => {
                self.broker_calls.remove(&request);
                let outcome = match result {
                    Ok(payload) => Ok(payload.unwrap_or(Value::Null)),
                    Err(e) => Err(native_error(&e)),
                };
                self.ops.push_back(BrokerOp::Complete(request, outcome));
            }
        }
    }

    /// Forgets a call whose caller is gone. The handler is told to cancel.
    fn abandon_call(&mut self, call_id: CallId) {
        let Some(call) = self.calls.remove(&call_id) else {
            return;
        };
        if let Handler::Conn(h, hid) = call.handler {
            if let Some(hc) = self.conns.get_mut(&h) {
                hc.handler_ids.remove(&hid);
            }
            self.enqueue(h, Message::new(Kind::Cancel).with_id(hid), false);
        }
    }

    fn on_cancel(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let id = msg
            .id
            .ok_or_else(|| err(Code::Invalid, "cancel needs an id"))?;
        // An unknown id already has its terminal reply: nothing more to say.
        if let Some(call) = self.conns[&conn].caller_ids.get(&id).copied() {
            self.finish_call(call, Err(err(Code::Cancelled, "call was cancelled")), true);
        }
        Ok(())
    }

    fn on_reply(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let Some(id) = msg.id else {
            return Err(err(Code::Invalid, "reply needs an id"));
        };
        // A reply for an id that is no longer in flight is late: discard it.
        let Some(call) = self.conns[&conn].handler_ids.get(&id).copied() else {
            return Ok(());
        };
        let result = if msg.kind == Kind::Result {
            Ok(msg.payload)
        } else {
            Err(SppError::from_payload(msg.payload.as_ref()))
        };
        self.finish_call(call, result, false);
        Ok(())
    }

    /// Answers a [`Action::HostCall`]. Ignored if the call already ended.
    pub fn complete_host_call(&mut self, call: CallId, result: Result<Option<Value>, SppError>) {
        if self
            .calls
            .get(&call)
            .is_some_and(|c| matches!(c.handler, Handler::Host))
        {
            self.finish_call(call, result, false);
        }
    }

    /// Finds the channel of a public key for an ordinary client. A key that isn't public is
    /// `denied` whether or not it exists.
    fn resolve_export(&self, args: Value) -> Result<Value, SppError> {
        let PluginsResolveArgs { plugin, kind, key } =
            serde_json::from_value(args).map_err(|_| err(Code::Invalid, "invalid request"))?;
        let exports = self
            .aliases
            .get(&plugin)
            .and_then(|id| self.plugins.get(id))
            .ok_or_else(|| err(Code::NotFound, "no such plugin"))?;
        let public = match kind {
            PluginKeyKind::State => &exports.public_state,
            PluginKeyKind::Event => &exports.public_events,
            PluginKeyKind::Command => &exports.public_commands,
        };
        if !public.contains(&key) {
            return Err(err(Code::Denied, "access denied"));
        }
        let channel = export_channel(kind, &plugin, &key);
        Ok(serde_json::to_value(PluginsResolveReply { channel }).unwrap_or_default())
    }

    /// Answers `plugins.resolve`, or routes a typed-bus command on a plugin's exported command
    /// channel to the running service.
    pub fn broker_call(&mut self, call: RemoteCall, now: Time) {
        self.touch(now);
        if call.channel == RESOLVE {
            let result = self
                .resolve_export(call.payload)
                .map_err(|e| native_error(&e));
            self.ops.push_back(BrokerOp::Complete(call.request, result));
            return;
        }
        let routed = self
            .command_channels
            .get(&call.channel)
            .map(|(id, local)| key::plugin_key(id, local))
            .ok_or_else(|| err(Code::Unavailable, "no running handler"))
            .and_then(|key| Ok((self.handler_conn(&key)?, key)));
        let request = call.request;
        let started = routed.and_then(|(h, key)| {
            self.start_call(
                Caller::Broker(request),
                Handler::Conn(h, String::new()),
                key,
                Some(call.payload),
                None,
            )
        });
        if let Err(e) = started {
            self.ops
                .push_back(BrokerOp::Complete(request, Err(native_error(&e))));
        }
    }

    /// Cancels the call a typed-bus caller made, if it is still in flight. The caller gets
    /// `cancelled`, the handler a best-effort `cancel`.
    pub fn cancel_broker_call(&mut self, request: RequestId) {
        if let Some(call) = self.broker_calls.get(&request).copied() {
            self.finish_call(call, Err(err(Code::Cancelled, "call was cancelled")), true);
        }
    }

    // ---- events ---------------------------------------------------------------------------

    fn on_emit(&mut self, conn: ConnId, msg: Message) -> Result<(), SppError> {
        let (key, local) = self.own_local(conn, msg.key.as_deref())?;
        if self.conns[&conn].phase == Phase::Starting {
            return Err(err(Code::Unavailable, "events start at ready"));
        }
        let me = self.conns[&conn].plugin.clone();
        let listeners: Vec<ConnId> = self
            .listeners
            .get(&key)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let event = Message::new(Kind::Event)
            .with_key(key)
            .with_payload(msg.payload.clone());
        for target in listeners {
            self.enqueue(target, event.clone(), true);
        }
        let plugin = &self.plugins[&me];
        if plugin.public_events.contains(&local) {
            self.ops.push_back(BrokerOp::Publish {
                channel: export_channel(PluginKeyKind::Event, &plugin.pkg.alias, &local),
                payload: msg.payload.unwrap_or(Value::Null),
            });
        }
        self.reply_ok(conn, msg.id);
        Ok(())
    }

    fn on_listen(&mut self, conn: ConnId, msg: Message, on: bool) -> Result<(), SppError> {
        let key = msg.key.ok_or_else(|| err(Code::Invalid, "missing key"))?;
        let me = self.conns[&conn].plugin.clone();
        if on {
            if !self.may_use_event(&me, &key) {
                return Err(err(Code::Denied, "access denied"));
            }
            self.listeners.entry(key.clone()).or_default().insert(conn);
            self.conns
                .get_mut(&conn)
                .expect("live connection")
                .listens
                .insert(key);
        } else {
            if let Some(set) = self.listeners.get_mut(&key) {
                set.remove(&conn);
            }
            self.conns
                .get_mut(&conn)
                .expect("live connection")
                .listens
                .remove(&key);
        }
        self.reply_ok(conn, msg.id);
        Ok(())
    }

    // ---- typed bus ------------------------------------------------------------------------

    /// Applies queued operations to `broker` and forwards the commands it is holding for
    /// plugins, until both are quiet.
    pub fn sync(&mut self, broker: &mut Broker, now: Time) {
        self.touch(now);
        loop {
            while let Some(op) = self.ops.pop_front() {
                match op {
                    BrokerOp::Declare { channel, transient } => {
                        let _ = broker.declare_channel(&channel, transient);
                    }
                    BrokerOp::Undeclare(channel) => broker.undeclare_channel(&channel),
                    BrokerOp::Publish { channel, payload } => {
                        let _ = broker.publish(&channel, payload);
                    }
                    BrokerOp::RegisterCommand(channel) => {
                        let _ = broker.register_remote_command(&channel);
                    }
                    BrokerOp::UnregisterCommand(channel) => {
                        broker.unregister_remote_command(&channel);
                    }
                    BrokerOp::Complete(request, result) => {
                        broker.complete(request, result);
                    }
                }
            }
            let Some(call) = broker.drain_remote_call() else {
                break;
            };
            self.broker_call(call, now);
        }
    }

    /// Folds a broker watcher transition on an exported channel into a [`Demand`]. Other
    /// channels return `None`. This is the host-side hook only: telling a service about demand
    /// needs a negotiated extension.
    pub fn demand(&mut self, transition: &Transition) -> Option<Demand> {
        let (plugin, kind, key) = self.exported.get(&transition.channel)?.clone();
        let plugin_edge = self.demand.apply(&plugin, transition.edge);
        Some(Demand {
            plugin,
            kind,
            key,
            channel: transition.channel.clone(),
            edge: transition.edge,
            plugin_edge,
        })
    }
}

fn parse_caps(value: Option<&Value>) -> Option<Vec<Capability>> {
    match value {
        None => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().and_then(Capability::parse))
            .collect(),
        Some(_) => None,
    }
}
