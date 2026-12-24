//! The PipeWire thread: one loop that follows nodes, their volume and the default devices, and
//! changes them.
//!
//! PipeWire calls listeners from C, where a panic aborts the process and dropping the proxy that
//! is calling is undefined behaviour. So **listeners only queue an [`Event`]**. The loop runs here
//! one turn at a time ([`Loop::iterate`](pipewire::loop_::Loop::iterate)), and between turns this
//! code handles the queue: it binds and drops proxies, decodes params and publishes. That gives:
//!
//! - a panic while handling an event unwinds to the runtime, which restarts the service;
//! - `pipewire::channel` holds its lock only while a message is moved to the queue;
//! - all changes of one turn become one snapshot.
//!
//! **Settling.** A new node's volume arrives a round trip after the node. Each bind is therefore
//! followed by a `sync`, and nothing is published until the last one is answered, so no snapshot
//! shows a node at volume 0 that isn't.
//!
//! **Commands** wait for that too, since they need what a node has said about itself. A volume or
//! mute goes to the active route of the node's device, if it has one: that is what the hardware
//! follows and the session manager remembers. Other nodes, such as virtual ones, get it directly.
//!
//! **Streams** are nodes too, kept apart from devices: they have no route, so a command goes to the
//! node's own `Props`. Links and clients are read from the registry as it announces them, without
//! binding. A stream's properties are read again whenever its info changes.
//!
//! **Reconnecting.** A connection that is lost, or can't be made, clears the state. It is retried
//! with a bounded [`Backoff`]. Meanwhile an inotify watch on the socket's directory reports
//! PipeWire coming back, which starts the backoff over, so nothing polls while it stays away.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use inotify::{Inotify, WatchMask};
use pipewire::channel::Receiver;
use pipewire::context::ContextRc;
use pipewire::core::{self, CoreRc, PW_ID_CORE};
use pipewire::device::{Device, DeviceListener};
use pipewire::loop_::{IoSource, Loop, LoopRc, Timeout};
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::node::{Node, NodeChangeMask, NodeListener};
use pipewire::properties::{PropertiesBox, properties};
use pipewire::registry::{self, GlobalObject, RegistryRc};
use pipewire::spa;
use pipewire::spa::param::ParamType;
use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::{Pod, Property, Value, ValueArray};
use pipewire::spa::support::system::IoFlags;
use pipewire::spa::utils::result::AsyncSeq;
use pipewire::types::ObjectType;
use rustix::io::Errno;
use splinter_ipc::schema::audio::{
    AudioSetDefaultArgs, AudioSetMuteArgs, AudioSetVolumeArgs, AudioStreamSetMuteArgs,
    AudioStreamSetVolumeArgs,
};
use splinter_ipc::schema::shell::OkReply;
use splinter_ipc::{ErrorCode, ErrorPayload};

use super::Published;
use super::commands::{self, Balance, Route};
use super::reducer::{AudioKind, AudioState, NodeUpdate};
use super::streams::{self, AppProps, StreamProps};
use super::volume::linear_volume;
use crate::ctx::{Command, ServiceCtx, ServiceResult, ToService};
use crate::runtime::Backoff;

/// How long a connection has to last before losing it starts the backoff over.
const HEALTHY: Duration = Duration::from_secs(30);

/// What a callback saw, for the code between two turns of the loop.
enum Event {
    Message(ToService),
    /// An audio node, an audio device or the default metadata appeared.
    Global(GlobalObject<PropertiesBox>),
    GlobalRemoved(u32),
    /// The `Props` param of a node, as the bytes of its pod.
    Props {
        node: u32,
        pod: Vec<u8>,
    },
    /// The properties of a stream node, as they are now.
    StreamInfo {
        node: u32,
        props: StreamProps,
    },
    /// The device a node belongs to, and which of the device's nodes it is.
    NodeDevice {
        node: u32,
        device: u32,
        profile_device: i32,
    },
    /// A `Route` param of a device, as the bytes of its pod.
    Route {
        device: u32,
        pod: Vec<u8>,
    },
    /// A property of the default metadata: key and value, `None` for all keys or no value.
    Metadata(Option<String>, Option<String>),
    /// The server has handled everything sent before this `sync`.
    Synced(AsyncSeq),
    Error {
        id: u32,
        code: i32,
        message: String,
    },
    /// PipeWire's socket was created.
    SocketCreated,
}

/// Events in the order they happened. Clones share the queue.
#[derive(Clone, Default)]
struct Events(Rc<RefCell<Vec<Event>>>);

impl Events {
    /// Called from C, so it must not panic. The queue is never borrowed at that time: only this
    /// and [`take`](Self::take) borrow it, and neither calls anything while it does.
    fn push(&self, event: Event) {
        if let Ok(mut queue) = self.0.try_borrow_mut() {
            queue.push(event);
        }
    }

    fn take(&self) -> Vec<Event> {
        self.0.take()
    }
}

/// Runs the PipeWire loop until the service is asked to stop.
pub(super) fn run(ctx: &ServiceCtx, receiver: Receiver<ToService>) -> ServiceResult {
    let events = Events::default();
    let main_loop = LoopRc::new(None)?;
    // Only what following and controlling objects needs. Without streams there is no real-time
    // thread to set up, nor nodes to export.
    let context = ContextRc::new(
        &main_loop,
        Some(properties! {
            "module.rt" => "false",
            "module.client-node" => "false",
            "module.client-device" => "false",
            "module.adapter" => "false",
            "module.session-manager" => "false",
        }),
    )?;
    let queue = events.clone();
    let _receiver = receiver.attach(&main_loop, move |message| {
        queue.push(Event::Message(message));
    });

    let mut state = AudioState::new();
    let mut published = Published::default();
    let mut link = Link::new(&main_loop, context, events.clone());
    let mut waiting = Vec::new();
    while !ctx.is_stopped() {
        link.connect_if_due();
        if link.settled() {
            published.publish(ctx, &state);
            for command in waiting.drain(..) {
                link.command(ctx, command);
            }
        }
        let turn = main_loop.iterate(link.timeout());
        if turn < 0 && turn != -Errno::INTR.raw_os_error() {
            let error = std::io::Error::from_raw_os_error(-turn);
            return Err(format!("the PipeWire loop failed: {error}").into());
        }
        for event in events.take() {
            match event {
                Event::Message(ToService::Stop) => return Ok(()),
                Event::Message(ToService::Command(command)) => waiting.push(command),
                Event::Message(ToService::Watched(_)) => {}
                event => link.handle(event, &mut state),
            }
        }
    }
    Ok(())
}

/// The connection to PipeWire, or the wait for the next attempt.
struct Link<'l> {
    main_loop: &'l Loop,
    context: ContextRc,
    events: Events,
    connection: Option<Connection>,
    backoff: Backoff,
    /// When to try next. `None` while connected, or once only the socket watch is left.
    retry: Option<Instant>,
    socket: Option<IoSource<'l, Inotify>>,
    /// The outage was logged.
    down: bool,
}

impl<'l> Link<'l> {
    fn new(main_loop: &'l Loop, context: ContextRc, events: Events) -> Self {
        Self {
            main_loop,
            context,
            events,
            connection: None,
            backoff: Backoff::default(),
            retry: Some(Instant::now()),
            socket: None,
            down: false,
        }
    }

    fn connect_if_due(&mut self) {
        if self.retry.is_none_or(|retry| retry > Instant::now()) {
            return;
        }
        match Connection::open(&self.context, &self.events) {
            Ok(connection) => {
                self.connection = Some(connection);
                self.retry = None;
                self.socket = None;
            }
            Err(error) => self.wait(&format!("can't connect: {error}")),
        }
    }

    /// Whether the state is complete: everything asked for has arrived, or there is no PipeWire.
    fn settled(&self) -> bool {
        self.connection
            .as_ref()
            .is_none_or(|connection| connection.pending.is_none())
    }

    fn timeout(&self) -> Timeout {
        match self.retry {
            // The loop counts whole milliseconds. Rounding down would spin through the last one.
            Some(retry) => Timeout::Finite(
                retry.saturating_duration_since(Instant::now()) + Duration::from_millis(1),
            ),
            None => Timeout::Infinite,
        }
    }

    /// Schedules the next attempt.
    fn wait(&mut self, reason: &str) {
        if !std::mem::replace(&mut self.down, true) {
            tracing::warn!("PipeWire: {reason}; audio is empty until it is back");
        }
        if self.socket.is_none() {
            self.socket = watch_socket(self.main_loop, &self.events);
        }
        self.retry = self
            .backoff
            .next_delay()
            .map(|delay| Instant::now() + delay);
        if self.retry.is_none() {
            tracing::info!("PipeWire: no more retries, waiting for its socket to appear");
        }
    }

    fn handle(&mut self, event: Event, state: &mut AudioState) {
        let Some(connection) = &mut self.connection else {
            // Anything else is left over from a connection that is gone.
            if matches!(event, Event::SocketCreated) {
                // It doesn't accept connections yet, so wait for the first delay again.
                self.backoff.reset();
                self.wait("its socket appeared");
            }
            return;
        };
        match event {
            Event::Global(global) => connection.bind(&global, &self.events, state),
            Event::GlobalRemoved(id) => connection.remove(id, state),
            Event::Props { node, pod } => {
                let props = decode_props(&pod);
                if let Some(bound) = connection.nodes.get_mut(&node) {
                    if let Some(volumes) = &props.channel_volumes {
                        bound.balance.follow(volumes);
                    }
                    state.update(bound.update(node, &props));
                } else if let Some(stream) = connection.streams.get_mut(&node) {
                    if let Some(volumes) = &props.channel_volumes {
                        stream.balance.follow(volumes);
                    }
                    state.streams.set_levels(node, props.loudest(), props.muted);
                }
            }
            Event::StreamInfo { node, props } => {
                if connection.streams.contains_key(&node) {
                    state.streams.set_props(node, props);
                }
            }
            Event::NodeDevice {
                node,
                device,
                profile_device,
            } => {
                if let Some(bound) = connection.nodes.get_mut(&node) {
                    bound.device = Some((device, profile_device));
                }
            }
            Event::Route { device, pod } => {
                if let Some(bound) = connection.devices.get_mut(&device)
                    && let Some(route) = commands::decode_route(&pod)
                {
                    bound.routes.insert(route.device, route);
                }
            }
            Event::Metadata(key, value) => {
                apply_default(state, key.as_deref(), value.as_deref());
            }
            Event::Synced(seq) => {
                if connection.pending == Some(seq) {
                    connection.pending = None;
                    if std::mem::take(&mut self.down) {
                        tracing::info!("PipeWire: connected");
                    }
                }
            }
            Event::Error {
                id: PW_ID_CORE,
                message,
                ..
            } => {
                if connection.since.elapsed() >= HEALTHY {
                    self.backoff.reset();
                }
                self.connection = None;
                *state = AudioState::new();
                self.wait(&format!("connection lost: {message}"));
            }
            // Usually an object that went away before it was bound.
            Event::Error { id, code, message } => {
                tracing::debug!("PipeWire: error {code} on object {id}: {message}");
            }
            Event::SocketCreated | Event::Message(_) => {}
        }
    }

    /// Carries out a command and answers it.
    fn command(&self, ctx: &ServiceCtx, command: Command) {
        let done = match command.channel() {
            commands::SET_VOLUME => command.args().map(|args: AudioSetVolumeArgs| {
                self.connection
                    .as_ref()
                    .is_some_and(|connection| connection.set_volume(args.id, args.volume))
            }),
            commands::SET_MUTE => command.args().map(|args: AudioSetMuteArgs| {
                self.connection.as_ref().is_some_and(|connection| {
                    connection.set_props(args.id, commands::mute_property(args.muted))
                })
            }),
            commands::SET_DEFAULT => command.args().map(|args: AudioSetDefaultArgs| {
                self.connection
                    .as_ref()
                    .is_some_and(|connection| connection.set_default(&args))
            }),
            streams::SET_VOLUME => command.args().map(|args: AudioStreamSetVolumeArgs| {
                self.connection
                    .as_ref()
                    .is_some_and(|connection| connection.set_stream_volume(args.id, args.volume))
            }),
            streams::SET_MUTE => command.args().map(|args: AudioStreamSetMuteArgs| {
                self.connection.as_ref().is_some_and(|connection| {
                    connection.set_stream_props(args.id, commands::mute_property(args.muted))
                })
            }),
            other => Err(ErrorPayload {
                code: ErrorCode::UnknownCommand,
                message: format!("audio has no command '{other}'"),
            }),
        };
        match done {
            Ok(ok) => ctx.reply(command, &OkReply { ok }),
            Err(error) => ctx.fail(command, error),
        }
    }
}

/// One connection and its proxies.
///
/// The field order is the drop order: listeners before their proxy, everything before the core.
struct Connection {
    nodes: BTreeMap<u32, BoundNode>,
    streams: BTreeMap<u32, BoundStream>,
    devices: BTreeMap<u32, BoundDevice>,
    metadata: Option<BoundMetadata>,
    _registry_listener: registry::Listener,
    registry: RegistryRc,
    _core_listener: core::Listener,
    core: CoreRc,
    /// The last `sync` that isn't answered yet.
    pending: Option<AsyncSeq>,
    since: Instant,
}

/// A sink or source. The listener comes first, so it is dropped before its proxy.
struct BoundNode {
    _listener: NodeListener,
    proxy: Node,
    kind: AudioKind,
    name: String,
    nick: String,
    balance: Balance,
    /// Its device, and which of the device's nodes it is. `None` for a virtual node.
    device: Option<(u32, i32)>,
}

/// An application stream. Same order as [`BoundNode`].
struct BoundStream {
    _listener: NodeListener,
    proxy: Node,
    balance: Balance,
}

/// A sound card or Bluetooth device. Same order as [`BoundNode`].
struct BoundDevice {
    _listener: DeviceListener,
    proxy: Device,
    /// The active routes by [`Route::device`]. PipeWire doesn't say when one goes away, but then
    /// its node goes too.
    routes: BTreeMap<i32, Route>,
}

/// The metadata object that names the defaults. Same order as [`BoundNode`].
struct BoundMetadata {
    _listener: MetadataListener,
    proxy: Metadata,
    id: u32,
}

impl Connection {
    fn open(context: &ContextRc, events: &Events) -> Result<Self, pipewire::Error> {
        let core = context.connect_rc(None)?;
        let (synced, failed) = (events.clone(), events.clone());
        let core_listener = core
            .add_listener_local()
            .done(move |id, seq| {
                if id == PW_ID_CORE {
                    synced.push(Event::Synced(seq));
                }
            })
            .error(move |id, _seq, code, message| {
                failed.push(Event::Error {
                    id,
                    code,
                    message: message.to_owned(),
                });
            })
            .register();
        let registry = core.get_registry_rc()?;
        let (added, removed) = (events.clone(), events.clone());
        let registry_listener = registry
            .add_listener_local()
            .global(move |global| {
                if is_relevant(global) {
                    added.push(Event::Global(global.to_owned()));
                }
            })
            .global_remove(move |id| removed.push(Event::GlobalRemoved(id)))
            .register();
        let mut connection = Self {
            nodes: BTreeMap::new(),
            streams: BTreeMap::new(),
            devices: BTreeMap::new(),
            metadata: None,
            _registry_listener: registry_listener,
            registry,
            _core_listener: core_listener,
            core,
            pending: None,
            since: Instant::now(),
        };
        connection.sync();
        Ok(connection)
    }

    /// Holds publishing back until the server has answered everything asked so far.
    fn sync(&mut self) {
        self.pending = self.core.sync(0).ok();
    }

    fn bind(
        &mut self,
        global: &GlobalObject<PropertiesBox>,
        events: &Events,
        state: &mut AudioState,
    ) {
        let bound = match global.type_ {
            ObjectType::Node if is_stream(global) => self.bind_stream(global, events, state),
            ObjectType::Node => self.bind_node(global, events, state),
            // Read from what the registry says; there is nothing to bind or wait for.
            ObjectType::Link => return track_link(global, state),
            ObjectType::Client => return track_client(global, state),
            ObjectType::Device => self.bind_device(global, events),
            // Only one is named `default`; if there ever are two, the first one stays.
            ObjectType::Metadata if self.metadata.is_none() => self.bind_metadata(global, events),
            _ => return,
        };
        match bound {
            Ok(()) => self.sync(),
            Err(error) => tracing::warn!("PipeWire: can't follow object {}: {error}", global.id),
        }
    }

    fn bind_node(
        &mut self,
        global: &GlobalObject<PropertiesBox>,
        events: &Events,
        state: &mut AudioState,
    ) -> Result<(), pipewire::Error> {
        let id = global.id;
        let prop = |key| global.props.as_ref().and_then(|props| props.get(key));
        let Some(kind) = prop(*pipewire::keys::MEDIA_CLASS).and_then(audio_kind) else {
            return Ok(());
        };
        let (name, nick) = labels(
            prop(*pipewire::keys::NODE_NAME),
            prop(*pipewire::keys::NODE_NICK),
            prop(*pipewire::keys::NODE_DESCRIPTION),
        );
        let proxy: Node = self.registry.bind(global)?;
        let (linked, events) = (events.clone(), events.clone());
        let listener = proxy
            .add_listener_local()
            // The registry leaves `card.profile.device` out.
            .info(move |info| {
                let prop = |key| info.props().and_then(|props| props.get(key));
                if let Some(device) = prop(*pipewire::keys::DEVICE_ID)
                    && let Some(profile_device) = prop("card.profile.device")
                    && let (Ok(device), Ok(profile_device)) =
                        (device.parse(), profile_device.parse())
                {
                    linked.push(Event::NodeDevice {
                        node: id,
                        device,
                        profile_device,
                    });
                }
            })
            .param(move |_seq, param, _index, _next, pod| {
                if param == ParamType::Props
                    && let Some(pod) = pod
                {
                    events.push(Event::Props {
                        node: id,
                        pod: pod.as_bytes().to_vec(),
                    });
                }
            })
            .register();
        proxy.subscribe_params(&[ParamType::Props]);
        let node = BoundNode {
            _listener: listener,
            proxy,
            kind,
            name,
            nick,
            balance: Balance::default(),
            device: None,
        };
        state.update(node.update(id, &NodeProps::default()));
        self.nodes.insert(id, node);
        Ok(())
    }

    fn bind_stream(
        &mut self,
        global: &GlobalObject<PropertiesBox>,
        events: &Events,
        state: &mut AudioState,
    ) -> Result<(), pipewire::Error> {
        let id = global.id;
        let Some(dict) = global.props.as_ref() else {
            return Ok(());
        };
        let Some(kind) = dict
            .get(*pipewire::keys::MEDIA_CLASS)
            .and_then(streams::stream_kind)
        else {
            return Ok(());
        };
        let props = StreamProps::read(|key| dict.get(key));
        let proxy: Node = self.registry.bind(global)?;
        let (changed, events) = (events.clone(), events.clone());
        let listener = proxy
            .add_listener_local()
            .info(move |info| {
                // Most infos are about ports or params and carry no properties at all.
                if info.change_mask().contains(NodeChangeMask::PROPS)
                    && let Some(props) = info.props()
                {
                    changed.push(Event::StreamInfo {
                        node: id,
                        props: StreamProps::read(|key| props.get(key)),
                    });
                }
            })
            .param(move |_seq, param, _index, _next, pod| {
                if param == ParamType::Props
                    && let Some(pod) = pod
                {
                    events.push(Event::Props {
                        node: id,
                        pod: pod.as_bytes().to_vec(),
                    });
                }
            })
            .register();
        proxy.subscribe_params(&[ParamType::Props]);
        state.streams.set_stream(id, kind, props);
        self.streams.insert(
            id,
            BoundStream {
                _listener: listener,
                proxy,
                balance: Balance::default(),
            },
        );
        Ok(())
    }

    fn bind_device(
        &mut self,
        global: &GlobalObject<PropertiesBox>,
        events: &Events,
    ) -> Result<(), pipewire::Error> {
        let id = global.id;
        let proxy: Device = self.registry.bind(global)?;
        let events = events.clone();
        let listener = proxy
            .add_listener_local()
            .param(move |_seq, param, _index, _next, pod| {
                if param == ParamType::Route
                    && let Some(pod) = pod
                {
                    events.push(Event::Route {
                        device: id,
                        pod: pod.as_bytes().to_vec(),
                    });
                }
            })
            .register();
        proxy.subscribe_params(&[ParamType::Route]);
        let device = BoundDevice {
            _listener: listener,
            proxy,
            routes: BTreeMap::new(),
        };
        self.devices.insert(id, device);
        Ok(())
    }

    fn bind_metadata(
        &mut self,
        global: &GlobalObject<PropertiesBox>,
        events: &Events,
    ) -> Result<(), pipewire::Error> {
        let proxy: Metadata = self.registry.bind(global)?;
        let events = events.clone();
        let listener = proxy
            .add_listener_local()
            .property(move |subject, key, _type, value| {
                // Other subjects are per-stream targets.
                if subject == PW_ID_CORE {
                    events.push(Event::Metadata(
                        key.map(str::to_owned),
                        value.map(str::to_owned),
                    ));
                }
                0
            })
            .register();
        self.metadata = Some(BoundMetadata {
            _listener: listener,
            proxy,
            id: global.id,
        });
        Ok(())
    }

    fn remove(&mut self, id: u32, state: &mut AudioState) {
        if self.nodes.remove(&id).is_some() {
            state.remove(id);
        } else if self.streams.remove(&id).is_some() {
            state.streams.remove(id);
        } else if state.streams.remove(id) {
            // A link or client, which was only read.
        } else if self.devices.remove(&id).is_some() {
            // Its nodes are removed on their own.
        } else if self
            .metadata
            .take_if(|metadata| metadata.id == id)
            .is_some()
        {
            // The session manager is gone, and its choice of defaults with it.
            state.set_defaults(None, None);
        }
    }

    /// Returns whether there is such a node and PipeWire was asked, as the other two do.
    fn set_volume(&self, id: u32, volume: f64) -> bool {
        self.nodes
            .get(&id)
            .and_then(|node| node.balance.at(linear_volume(volume)))
            .is_some_and(|channels| self.set_props(id, commands::volume_property(channels)))
    }

    /// Only streams are asked: `id` is a node id, and others are not the caller's to change here.
    fn set_stream_volume(&self, id: u32, volume: f64) -> bool {
        self.streams
            .get(&id)
            .and_then(|stream| stream.balance.at(linear_volume(volume)))
            .is_some_and(|channels| self.set_stream_props(id, commands::volume_property(channels)))
    }

    /// A stream has no route: its `Props` are what it follows.
    fn set_stream_props(&self, id: u32, property: Property) -> bool {
        let Some(stream) = self.streams.get(&id) else {
            return false;
        };
        let Some(pod) = commands::props_pod(property) else {
            return false;
        };
        let Some(pod) = Pod::from_bytes(&pod) else {
            return false;
        };
        stream.proxy.set_param(ParamType::Props, 0, pod);
        true
    }

    fn set_props(&self, id: u32, property: Property) -> bool {
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        let route = node.device.and_then(|(device, profile_device)| {
            let device = self.devices.get(&device)?;
            Some((&device.proxy, *device.routes.get(&profile_device)?))
        });
        let pod = match route {
            Some((_, route)) => commands::route_pod(route, property),
            None => commands::props_pod(property),
        };
        let Some(pod) = pod.as_deref().and_then(Pod::from_bytes) else {
            return false;
        };
        match route {
            Some((device, _)) => device.set_param(ParamType::Route, 0, pod),
            None => node.proxy.set_param(ParamType::Props, 0, pod),
        }
        true
    }

    fn set_default(&self, args: &AudioSetDefaultArgs) -> bool {
        let Some(kind) = commands::default_kind(&args.kind) else {
            return false;
        };
        let known = self
            .nodes
            .values()
            .any(|node| node.kind == kind && node.name == args.name);
        if let Some(metadata) = &self.metadata
            && known
            && let Some((key, value)) = commands::default_property(kind, &args.name)
        {
            let json = Some("Spa:String:JSON");
            metadata
                .proxy
                .set_property(PW_ID_CORE, key, json, Some(&value));
            return true;
        }
        false
    }
}

impl BoundNode {
    fn update(&self, id: u32, props: &NodeProps) -> NodeUpdate {
        NodeUpdate {
            id,
            name: self.name.clone(),
            nick: self.nick.clone(),
            kind: self.kind,
            linear_volume: props.loudest(),
            muted: props.muted,
        }
    }
}

/// Whether a global is worth binding. Called from C for every object, so it must not panic.
fn is_relevant(global: &GlobalObject<&spa::utils::dict::DictRef>) -> bool {
    let prop = |key| global.props.and_then(|props| props.get(key));
    match global.type_ {
        ObjectType::Node => {
            let class = prop(*pipewire::keys::MEDIA_CLASS);
            class.and_then(audio_kind).is_some() || class.and_then(streams::stream_kind).is_some()
        }
        ObjectType::Device => prop(*pipewire::keys::MEDIA_CLASS) == Some("Audio/Device"),
        ObjectType::Link | ObjectType::Client => true,
        ObjectType::Metadata => prop("metadata.name") == Some("default"),
        _ => false,
    }
}

/// Whether a node is an application stream.
fn is_stream(global: &GlobalObject<PropertiesBox>) -> bool {
    global
        .props
        .as_ref()
        .and_then(|props| props.get(*pipewire::keys::MEDIA_CLASS))
        .and_then(streams::stream_kind)
        .is_some()
}

/// Notes which nodes a link joins. Links that don't say are of no use.
fn track_link(global: &GlobalObject<PropertiesBox>, state: &mut AudioState) {
    let node = |key| {
        let props = global.props.as_ref()?;
        props.get(key)?.parse::<u32>().ok()
    };
    if let (Some(output), Some(input)) = (
        node(*pipewire::keys::LINK_OUTPUT_NODE),
        node(*pipewire::keys::LINK_INPUT_NODE),
    ) {
        state.streams.set_link(global.id, output, input);
    }
}

/// Notes what a client says about its application, for streams that leave it off the node.
fn track_client(global: &GlobalObject<PropertiesBox>, state: &mut AudioState) {
    if let Some(props) = global.props.as_ref() {
        state
            .streams
            .set_client(global.id, AppProps::read(|key| props.get(key)));
    }
}

fn audio_kind(media_class: &str) -> Option<AudioKind> {
    match media_class {
        "Audio/Sink" => Some(AudioKind::Sink),
        "Audio/Source" | "Audio/Source/Virtual" => Some(AudioKind::Source),
        _ => None,
    }
}

/// A node's name and the label to show for it.
fn labels(name: Option<&str>, nick: Option<&str>, description: Option<&str>) -> (String, String) {
    let filled = |label: Option<&str>| label.filter(|label| !label.is_empty()).map(str::to_owned);
    let name = name.unwrap_or_default().to_owned();
    let nick = filled(nick)
        .or_else(|| filled(description))
        .unwrap_or_else(|| name.clone());
    (name, nick)
}

/// What a node's `Props` param says. A node sends several, and most say only part of it.
#[derive(Debug, Default, PartialEq)]
struct NodeProps {
    /// Linear, one per channel.
    channel_volumes: Option<Vec<f32>>,
    muted: Option<bool>,
}

impl NodeProps {
    /// The volume of the loudest channel, which is what mixers show.
    fn loudest(&self) -> Option<f32> {
        self.channel_volumes
            .as_ref()?
            .iter()
            .copied()
            .reduce(f32::max)
    }
}

fn decode_props(pod: &[u8]) -> NodeProps {
    let mut props = NodeProps::default();
    let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(pod) else {
        return props;
    };
    for property in object.properties {
        match (property.key, property.value) {
            (spa::sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(volumes))) => {
                props.channel_volumes = Some(volumes);
            }
            (spa::sys::SPA_PROP_mute, Value::Bool(muted)) => props.muted = Some(muted),
            _ => {}
        }
    }
    props
}

/// Applies a property of the default metadata. No key means that all were removed.
fn apply_default(state: &mut AudioState, key: Option<&str>, value: Option<&str>) -> bool {
    let current = state.defaults();
    let name = value.and_then(default_name);
    match key {
        Some("default.audio.sink") => state.set_defaults(name, current.source),
        Some("default.audio.source") => state.set_defaults(current.sink, name),
        Some(_) => false,
        None => state.set_defaults(None, None),
    }
}

/// The node name in a value such as `{"name":"alsa_output.pci"}`.
fn default_name(value: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(value).ok()?;
    Some(value.get("name")?.as_str()?.to_owned())
}

/// Reports PipeWire's socket being created, for as long as the returned source lives.
fn watch_socket<'l>(main_loop: &'l Loop, events: &Events) -> Option<IoSource<'l, Inotify>> {
    let socket = socket_path(|key| std::env::var_os(key))?;
    let (dir, name) = (socket.parent()?, socket.file_name()?.to_owned());
    let inotify = Inotify::init().and_then(|inotify| {
        inotify
            .watches()
            .add(dir, WatchMask::CREATE | WatchMask::MOVED_TO)?;
        Ok(inotify)
    });
    match inotify {
        Ok(inotify) => {
            let events = events.clone();
            Some(main_loop.add_io(inotify, IoFlags::IN, move |inotify| {
                if saw_file(inotify, &name) {
                    events.push(Event::SocketCreated);
                }
            }))
        }
        Err(error) => {
            tracing::debug!("PipeWire: can't watch {}: {error}", dir.display());
            None
        }
    }
}

/// Reads what is queued. Called from C, so it must not panic.
fn saw_file(inotify: &mut Inotify, name: &OsStr) -> bool {
    let mut buffer = [0; 1024];
    let mut seen = false;
    // Fails with `WouldBlock` once everything is read.
    while let Ok(events) = inotify.read_events(&mut buffer) {
        for event in events {
            seen |= event.name == Some(name);
        }
    }
    seen
}

/// Where libpipewire looks for the socket. `None` if `PIPEWIRE_REMOTE` isn't a plain name or path.
fn socket_path(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |key| env(key).filter(|value| !value.is_empty());
    let remote = set("PIPEWIRE_REMOTE").unwrap_or_else(|| OsString::from("pipewire-0"));
    let remote = Path::new(&remote);
    if remote.is_absolute() {
        return Some(remote.to_path_buf());
    }
    if remote.components().count() != 1 {
        return None;
    }
    let dir = set("PIPEWIRE_RUNTIME_DIR").or_else(|| set("XDG_RUNTIME_DIR"))?;
    Some(Path::new(&dir).join(remote))
}

#[cfg(test)]
mod tests {
    use pipewire::spa::pod::serialize::PodSerializer;
    use pipewire::spa::pod::{Object, Property};
    use splinter_ipc::schema::audio::AudioDefault;

    use super::*;

    fn props_pod(properties: Vec<Property>) -> Vec<u8> {
        let object = Value::Object(Object {
            type_: spa::sys::SPA_TYPE_OBJECT_Props,
            id: spa::sys::SPA_PARAM_Props,
            properties,
        });
        PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &object)
            .expect("a valid pod")
            .0
            .into_inner()
    }

    #[test]
    fn props_give_volumes_and_mute() {
        let pod = props_pod(vec![
            Property::new(spa::sys::SPA_PROP_volume, Value::Float(1.0)),
            Property::new(spa::sys::SPA_PROP_mute, Value::Bool(true)),
            Property::new(
                spa::sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(vec![0.125, 0.5, 0.25])),
            ),
        ]);
        let props = decode_props(&pod);
        assert_eq!(props.channel_volumes, Some(vec![0.125, 0.5, 0.25]));
        assert_eq!(props.loudest(), Some(0.5));
        assert_eq!(props.muted, Some(true));
    }

    #[test]
    fn props_without_volume_or_broken_change_nothing() {
        let volume_only = props_pod(vec![Property::new(
            spa::sys::SPA_PROP_volume,
            Value::Float(0.3),
        )]);
        assert_eq!(decode_props(&volume_only), NodeProps::default());

        let whole = props_pod(vec![Property::new(
            spa::sys::SPA_PROP_mute,
            Value::Bool(true),
        )]);
        for end in 0..whole.len() - 4 {
            assert_eq!(decode_props(&whole[..end]), NodeProps::default());
        }

        let no_channels = NodeProps {
            channel_volumes: Some(Vec::new()),
            muted: None,
        };
        assert_eq!(no_channels.loudest(), None);
    }

    #[test]
    fn only_devices_are_followed() {
        assert_eq!(audio_kind("Audio/Sink"), Some(AudioKind::Sink));
        assert_eq!(audio_kind("Audio/Source"), Some(AudioKind::Source));
        assert_eq!(audio_kind("Audio/Source/Virtual"), Some(AudioKind::Source));
        assert_eq!(audio_kind("Stream/Output/Audio"), None);
        assert_eq!(audio_kind("Video/Source"), None);
    }

    #[test]
    fn label_falls_back_to_description_then_name() {
        let nick = |nick, description| labels(Some("alsa"), nick, description).1;
        assert_eq!(nick(Some("Nick"), Some("Description")), "Nick");
        assert_eq!(nick(Some(""), Some("Description")), "Description");
        assert_eq!(nick(None, None), "alsa");
        assert_eq!(labels(None, None, None), (String::new(), String::new()));
    }

    #[test]
    fn defaults_follow_the_metadata() {
        let defaults = |sink: Option<&str>, source: Option<&str>| AudioDefault {
            sink: sink.map(str::to_owned),
            source: source.map(str::to_owned),
        };
        let mut state = AudioState::new();
        let sink = Some("default.audio.sink");
        let source = Some("default.audio.source");

        assert!(apply_default(&mut state, sink, Some(r#"{"name":"out"}"#)));
        assert!(apply_default(
            &mut state,
            source,
            Some(r#"{ "name": "in \"1\"" }"#)
        ));
        assert_eq!(state.defaults(), defaults(Some("out"), Some("in \"1\"")));

        // What the user asked for, not what is in use.
        let configured = Some("default.configured.audio.sink");
        assert!(!apply_default(
            &mut state,
            configured,
            Some(r#"{"name":"x"}"#)
        ));

        assert!(apply_default(&mut state, sink, None));
        assert_eq!(state.defaults(), defaults(None, Some("in \"1\"")));
        assert!(apply_default(&mut state, source, Some("not json")));
        assert_eq!(state.defaults(), defaults(None, None));

        apply_default(&mut state, sink, Some(r#"{"name":"out"}"#));
        assert!(apply_default(&mut state, None, None));
        assert_eq!(state.defaults(), defaults(None, None));
    }

    #[test]
    fn socket_is_where_libpipewire_looks() {
        let path = |vars: &[(&str, &str)]| {
            socket_path(|key| {
                vars.iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| OsString::from(value))
            })
        };
        let xdg = ("XDG_RUNTIME_DIR", "/run/user/1");
        assert_eq!(path(&[xdg]), Some("/run/user/1/pipewire-0".into()));
        assert_eq!(
            path(&[xdg, ("PIPEWIRE_RUNTIME_DIR", "/pw")]),
            Some("/pw/pipewire-0".into())
        );
        assert_eq!(
            path(&[xdg, ("PIPEWIRE_REMOTE", "other")]),
            Some("/run/user/1/other".into())
        );
        assert_eq!(
            path(&[("PIPEWIRE_REMOTE", "/tmp/pw")]),
            Some("/tmp/pw".into())
        );
        assert_eq!(path(&[]), None);
    }
}
