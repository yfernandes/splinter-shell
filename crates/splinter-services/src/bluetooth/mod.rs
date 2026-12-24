//! Bluetooth adapters and devices, from BlueZ.
//!
//! BlueZ exports every adapter and device as an object under one `ObjectManager`, and adds and
//! removes their interfaces one at a time (`Battery1` shows up only after a device connects). The
//! service keeps no proxy per object. A session against the owner of `org.bluez` subscribes to
//! `InterfacesAdded`, `InterfacesRemoved` and one `PropertiesChanged` match for the whole
//! `/org/bluez` tree, and only then reads `GetManagedObjects`, so a change in between is queued
//! and replayed rather than lost.
//!
//! Like the power service, it follows the daemon's bus name and points everything at the owner's
//! unique name: a call can never make the bus start `bluetoothd`, and a restart is a new owner and
//! a new session. While there is no daemon the lists are empty.
//!
//! The commands (`commands.rs`) run beside the session, one task each. They read what they may act
//! on from the same state the session publishes, and call the owner's unique name too.
//!
//! A scan floods the bus with `RSSI` and `ManufacturerData` updates. The reducer carries neither,
//! so such an update changes nothing; bursts are gathered into one batch, and a snapshot goes out
//! only when it differs from the last one.

mod commands;
pub mod proxy;
pub mod reducer;

use std::cell::RefCell;
use std::convert::Infallible;
use std::future::Future;
use std::num::NonZeroUsize;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use futures_lite::future::poll_once;
use futures_lite::{Stream, StreamExt};
use serde::Serialize;
use splinter_ipc::schema::bluetooth::{BluetoothAdapterList, BluetoothDeviceList};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use zbus::fdo::{
    self, DBusProxy, InterfacesAdded, InterfacesRemoved, ManagedObjects, ObjectManagerProxy,
    PropertiesChanged,
};
use zbus::message::Type;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Error, MatchRule, MessageStream};

use crate::ctx::{Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use commands::Shared;
use proxy::{BLUEZ, MANAGER_PATH, NAMESPACE, decode, interface_kind};
use reducer::{BluetoothInterface, BluetoothState, InterfaceProperties};

const ADAPTERS: &str = "bt.adapters";
const DEVICES: &str = "bt.devices";

/// How long reading the objects gets. BlueZ answers at once; this is for a stuck daemon.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// How long to go on gathering after the first signal of a burst, so that a scan that reveals a
/// dozen devices is one snapshot, not twelve.
const SETTLE: Duration = Duration::from_millis(50);

/// Signals a session can hold before the bus connection drops the oldest. A scan in a crowded
/// place sends tens a second; the session takes them out every [`SETTLE`].
const QUEUE: usize = 4096;

/// Declares the service: two state channels and the six commands.
///
/// Unavailable is the empty lists, which is also what a machine without an adapter publishes.
pub fn service() -> Service {
    let empty = BluetoothState::new();
    Service::new("bluetooth", run)
        .event(ADAPTERS, &empty.adapters())
        .event(DEVICES, &empty.devices())
        .command(commands::SET_POWERED)
        .command(commands::SCAN)
        .command(commands::CONNECT)
        .command(commands::DISCONNECT)
        .command(commands::PAIR)
        .command(commands::REMOVE)
        // Only a lost system bus ends the run; a missing daemon is handled inside.
        .restart(Backoff::default())
}

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    // The long-lived connection: BlueZ ties a scan to the client that started it, so the scan
    // commands must come from this one and not from a connection made per call.
    let conn = Connection::system().await?;
    let out = Outputs::new(&ctx);
    let shared = out.targets.clone();
    let mut daemon = pin!(follow(
        &conn,
        BLUEZ,
        || out.lost(),
        |owner| session(&conn, owner, &out),
    ));
    // One task per command, so a slow connect holds up only its own caller.
    let mut calls = JoinSet::new();
    loop {
        tokio::select! {
            // `follow` returns only when the bus connection fails.
            Err(err) = &mut daemon => return Err(err.into()),
            command = commands.recv() => match command {
                Some(command) => {
                    calls.spawn_local(commands::handle(
                        ctx.clone(),
                        conn.clone(),
                        shared.clone(),
                        command,
                    ));
                }
                None => return Ok(()),
            },
            Some(done) = calls.join_next(), if !calls.is_empty() => {
                if let Err(err) = done {
                    tracing::error!("a bluetooth command task failed: {err}");
                }
            }
        }
    }
}

/// What a channel last said, so that only a change is published.
struct Out<T> {
    ctx: ServiceCtx,
    channel: &'static str,
    last: RefCell<Option<T>>,
}

impl<T: PartialEq + Serialize> Out<T> {
    fn new(ctx: &ServiceCtx, channel: &'static str) -> Self {
        Self {
            ctx: ctx.clone(),
            channel,
            last: RefCell::new(None),
        }
    }

    fn publish(&self, snapshot: T) {
        let mut last = self.last.borrow_mut();
        if last.as_ref() != Some(&snapshot) {
            self.ctx.publish(self.channel, &snapshot);
            *last = Some(snapshot);
        }
    }
}

/// Both channels. Each publishes only its own change.
struct Outputs {
    adapters: Out<BluetoothAdapterList>,
    devices: Out<BluetoothDeviceList>,
    /// What the commands may act on; follows what is published.
    targets: Shared,
}

impl Outputs {
    fn new(ctx: &ServiceCtx) -> Self {
        Self {
            adapters: Out::new(ctx, ADAPTERS),
            devices: Out::new(ctx, DEVICES),
            targets: Rc::default(),
        }
    }

    fn publish(&self, state: &BluetoothState) {
        let (adapters, devices) = (state.adapters(), state.devices());
        self.targets
            .borrow_mut()
            .update(adapters.adapters.clone(), devices.devices.clone());
        self.adapters.publish(adapters);
        self.devices.publish(devices);
    }

    /// There is no daemon: empty lists, and commands are refused.
    fn lost(&self) {
        self.targets.borrow_mut().lost();
        self.publish(&BluetoothState::new());
    }
}

/// Follows who owns a bus name, and reads the owner without starting the name.
///
/// Create it before reading anything from the daemon, so that a change in between is queued.
struct Owner {
    dbus: DBusProxy<'static>,
    name: &'static str,
    changes: zbus::fdo::NameOwnerChangedStream,
}

impl Owner {
    async fn watch(conn: &Connection, name: &'static str) -> zbus::Result<Self> {
        let dbus = DBusProxy::new(conn).await?;
        let changes = dbus
            .receive_name_owner_changed_with_args(&[(0, name)])
            .await?;
        Ok(Self {
            dbus,
            name,
            changes,
        })
    }

    /// The current owner, or `None` when the name is free. `GetNameOwner` doesn't start anything.
    async fn current(&self) -> zbus::Result<Option<OwnedUniqueName>> {
        match self.dbus.get_name_owner(self.name.try_into()?).await {
            Ok(owner) => Ok(Some(owner)),
            Err(fdo::Error::NameHasNoOwner(_)) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Waits for the next change of owner.
    async fn changed(&mut self) -> zbus::Result<Option<OwnedUniqueName>> {
        let Some(signal) = self.changes.next().await else {
            return Err(Error::Failure("the bus stopped sending signals".into()));
        };
        let args = signal.args()?;
        Ok(args
            .new_owner
            .as_ref()
            .map(|owner| OwnedUniqueName::from(owner.to_owned())))
    }
}

/// Runs `session` against whoever owns `name`, for as long as the owner stays.
///
/// `absent` publishes the unavailable snapshot. A session that fails while its owner is still
/// there is retried with a bounded backoff; a new owner starts over at once. Returns only when the
/// bus connection fails.
async fn follow<S, Fut>(
    conn: &Connection,
    name: &'static str,
    absent: impl Fn(),
    session: S,
) -> zbus::Result<Infallible>
where
    S: Fn(OwnedUniqueName) -> Fut,
    Fut: Future<Output = zbus::Result<Infallible>>,
{
    let mut owners = Owner::watch(conn, name).await?;
    let mut owner = owners.current().await?;
    let mut backoff = Backoff::default();
    loop {
        let Some(current) = owner.clone() else {
            tracing::info!("{name} is not running; waiting for it");
            absent();
            owner = owners.changed().await?;
            backoff.reset();
            continue;
        };
        let next = tokio::select! {
            next = owners.changed() => Some(next?),
            Err(err) = session(current.clone()) => {
                tracing::warn!("{name} failed: {err}");
                absent();
                // Retry the same owner a few times; a new owner skips the wait.
                tokio::select! {
                    next = owners.changed() => Some(next?),
                    true = backoff.wait() => None,
                    else => Some(owners.changed().await?),
                }
            }
        };
        if let Some(next) = next {
            // The queue may repeat what `current` already read.
            if next != owner {
                backoff.reset();
            }
            owner = next;
        }
    }
}

/// One change to the object tree, from one signal.
#[derive(Debug, Clone, PartialEq)]
enum Update {
    Added {
        path: String,
        interfaces: Vec<InterfaceProperties>,
    },
    Removed {
        path: String,
        interfaces: Vec<BluetoothInterface>,
    },
    Changed {
        path: String,
        interface: BluetoothInterface,
        properties: InterfaceProperties,
        invalidated: Vec<String>,
    },
}

/// A signal's serial number says where it stood in the daemon's stream of messages.
type Serial = u32;

/// Applies one update and returns whether the state changed.
fn apply(state: &mut BluetoothState, update: &Update) -> bool {
    match update {
        Update::Added { path, interfaces } => state.interfaces_added(path, interfaces.clone()),
        Update::Removed { path, interfaces } => {
            state.interfaces_removed(path, interfaces.iter().copied())
        }
        Update::Changed {
            path,
            interface,
            properties,
            invalidated,
        } => {
            let changed = state.properties_changed(path, properties.clone());
            let forgotten = state.properties_invalidated(
                path,
                *interface,
                invalidated.iter().map(String::as_str),
            );
            changed | forgotten
        }
    }
}

/// Applies a burst in the order the daemon sent it and returns whether the state changed.
///
/// The three subscriptions deliver to separate queues, so arrival order across them is not the
/// daemon's order, and a property change must not be applied before the interfaces it belongs to.
fn apply_batch(state: &mut BluetoothState, mut batch: Vec<(Serial, Update)>) -> bool {
    batch.sort_by_key(|(serial, _)| *serial);
    batch
        .iter()
        .fold(false, |changed, (_, update)| apply(state, update) | changed)
}

/// The state `GetManagedObjects` describes.
fn state_from(objects: &ManagedObjects) -> BluetoothState {
    let mut state = BluetoothState::new();
    for (path, interfaces) in objects {
        let known = interfaces.iter().filter_map(|(name, properties)| {
            let kind = interface_kind(name.as_str())?;
            let properties = properties
                .iter()
                .map(|(name, value)| (name.as_str(), &**value));
            Some(decode(kind, properties))
        });
        state.interfaces_added(path.as_str(), known);
    }
    state
}

fn added_update(signal: &InterfacesAdded) -> Option<(Serial, Update)> {
    let args = signal.args().ok()?;
    let interfaces = args
        .interfaces_and_properties
        .iter()
        .filter_map(|(name, properties)| {
            let kind = interface_kind(name.as_str())?;
            Some(decode(
                kind,
                properties.iter().map(|(name, value)| (*name, value)),
            ))
        })
        .collect::<Vec<_>>();
    // A new object with only interfaces we don't follow is not our business.
    if interfaces.is_empty() {
        return None;
    }
    Some((
        serial(signal.message()),
        Update::Added {
            path: args.object_path.to_string(),
            interfaces,
        },
    ))
}

fn removed_update(signal: &InterfacesRemoved) -> Option<(Serial, Update)> {
    let args = signal.args().ok()?;
    let interfaces = args
        .interfaces
        .iter()
        .filter_map(|name| interface_kind(name.as_str()))
        .collect::<Vec<_>>();
    if interfaces.is_empty() {
        return None;
    }
    Some((
        serial(signal.message()),
        Update::Removed {
            path: args.object_path.to_string(),
            interfaces,
        },
    ))
}

fn changed_update(message: &zbus::Message) -> Option<(Serial, Update)> {
    let signal = PropertiesChanged::from_message(message.clone())?;
    let args = signal.args().ok()?;
    let interface = interface_kind(args.interface_name.as_str())?;
    let properties = decode(
        interface,
        args.changed_properties
            .iter()
            .map(|(name, value)| (*name, value)),
    );
    let invalidated = args
        .invalidated_properties
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let header = message.header();
    Some((
        serial(message),
        Update::Changed {
            path: header.path()?.to_string(),
            interface,
            properties,
            invalidated,
        },
    ))
}

fn serial(message: &zbus::Message) -> Serial {
    message.primary_header().serial_num().get()
}

/// Takes what is already queued, without waiting. Returns `false` when the stream has ended.
async fn drain<S: Stream + Unpin>(stream: &mut S, into: &mut Vec<S::Item>) -> bool {
    loop {
        match poll_once(stream.next()).await {
            Some(Some(item)) => into.push(item),
            Some(None) => return false,
            None => return true,
        }
    }
}

fn gone() -> Error {
    Error::Failure("the bus stopped sending BlueZ signals".into())
}

/// Follows one `bluetoothd` until it goes away or fails.
async fn session(
    conn: &Connection,
    owner: OwnedUniqueName,
    out: &Outputs,
) -> zbus::Result<Infallible> {
    out.targets.borrow_mut().begin(owner.clone());
    let manager = ObjectManagerProxy::builder(conn)
        .destination(owner.clone())
        .path(MANAGER_PATH)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    // Subscribe first, read after.
    let mut added = manager.receive_interfaces_added().await?;
    let mut removed = manager.receive_interfaces_removed().await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(owner.clone())
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path_namespace(NAMESPACE)
        .build()?;
    let mut changed = MessageStream::for_match_rule(rule, conn, NonZeroUsize::new(QUEUE)).await?;

    let objects = timeout(READ_TIMEOUT, manager.get_managed_objects())
        .await
        .map_err(|_| Error::Failure("BlueZ did not list its objects in time".into()))??;
    // What was queued meanwhile is replayed over this; the last signal wins, as it should.
    let mut state = state_from(&objects);
    out.publish(&state);

    loop {
        let mut batch: Vec<(Serial, Update)> = Vec::new();
        // Idle here: the first signal of a burst is the only thing that wakes the session.
        tokio::select! {
            Some(signal) = added.next() => batch.extend(added_update(&signal)),
            Some(signal) = removed.next() => batch.extend(removed_update(&signal)),
            Some(message) = changed.next() => {
                batch.extend(message.ok().and_then(|m| changed_update(&m)));
            }
            else => return Err(gone()),
        }
        sleep(SETTLE).await;

        let (mut added_signals, mut removed_signals, mut changed_messages) =
            (Vec::new(), Vec::new(), Vec::new());
        let open = drain(&mut added, &mut added_signals).await
            & drain(&mut removed, &mut removed_signals).await
            & drain(&mut changed, &mut changed_messages).await;
        if !open {
            return Err(gone());
        }
        batch.extend(added_signals.iter().filter_map(added_update));
        batch.extend(removed_signals.iter().filter_map(removed_update));
        batch.extend(
            changed_messages
                .iter()
                .filter_map(|message| changed_update(message.as_ref().ok()?)),
        );

        if apply_batch(&mut state, batch) {
            out.publish(&state);
        }
    }
}

#[cfg(test)]
mod tests {
    use zbus::OwnedVariant;
    use zbus::Variant;

    use super::*;
    use reducer::{BatteryProperties, DeviceProperties};

    const DEVICE: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

    fn device(connected: bool) -> InterfaceProperties {
        InterfaceProperties::Device(DeviceProperties {
            alias: Some("Speaker".into()),
            connected: Some(connected),
            paired: Some(true),
            ..DeviceProperties::default()
        })
    }

    fn change(properties: InterfaceProperties) -> Update {
        Update::Changed {
            path: DEVICE.into(),
            interface: BluetoothInterface::Device,
            properties,
            invalidated: Vec::new(),
        }
    }

    fn added(interfaces: Vec<InterfaceProperties>) -> Update {
        Update::Added {
            path: DEVICE.into(),
            interfaces,
        }
    }

    #[test]
    fn a_scan_flood_changes_nothing() {
        let mut state = BluetoothState::new();
        assert!(apply(&mut state, &added(vec![device(false)])));
        let before = state.clone();
        // What `decode` makes of a payload that holds only `RSSI` and `ManufacturerData`.
        let noise = vec![
            (
                1,
                change(InterfaceProperties::Device(DeviceProperties::default())),
            ),
            (
                2,
                change(InterfaceProperties::Device(DeviceProperties::default())),
            ),
        ];
        assert!(!apply_batch(&mut state, noise));
        assert_eq!(state, before);
    }

    #[test]
    fn connect_and_battery_show_up() {
        let mut state = BluetoothState::new();
        apply(&mut state, &added(vec![device(false)]));

        // Connecting: the flag flips, then `Battery1` appears as an interface of its own.
        assert!(apply(
            &mut state,
            &change(InterfaceProperties::Device(DeviceProperties {
                connected: Some(true),
                ..DeviceProperties::default()
            })),
        ));
        assert!(apply(
            &mut state,
            &added(vec![InterfaceProperties::Battery(BatteryProperties {
                percentage: Some(80),
            })]),
        ));
        let devices = state.devices().devices;
        assert!(devices[0].connected);
        assert_eq!(devices[0].battery, Some(0.8));

        let battery = Update::Changed {
            path: DEVICE.into(),
            interface: BluetoothInterface::Battery,
            properties: InterfaceProperties::Battery(BatteryProperties {
                percentage: Some(75),
            }),
            invalidated: Vec::new(),
        };
        assert!(apply(&mut state, &battery));
        assert!(!apply(&mut state, &battery));
        assert_eq!(state.devices().devices[0].battery, Some(0.75));

        // Disconnecting takes the battery interface away again.
        let gone = Update::Removed {
            path: DEVICE.into(),
            interfaces: vec![BluetoothInterface::Battery],
        };
        assert!(apply(&mut state, &gone));
        assert_eq!(state.devices().devices[0].battery, None);
    }

    #[test]
    fn invalidated_properties_are_forgotten() {
        let mut state = BluetoothState::new();
        apply(&mut state, &added(vec![device(true)]));
        let update = Update::Changed {
            path: DEVICE.into(),
            interface: BluetoothInterface::Device,
            properties: InterfaceProperties::Device(DeviceProperties::default()),
            invalidated: vec!["Connected".into(), "RSSI".into()],
        };
        assert!(apply(&mut state, &update));
        assert!(!state.devices().devices[0].connected);
    }

    #[test]
    fn a_burst_is_applied_in_the_daemons_order() {
        // The property change arrived in a queue that was read before the one with the add.
        let mut state = BluetoothState::new();
        let batch = vec![
            (
                11,
                change(InterfaceProperties::Device(DeviceProperties {
                    connected: Some(true),
                    ..DeviceProperties::default()
                })),
            ),
            (10, added(vec![device(false)])),
        ];
        assert!(apply_batch(&mut state, batch));
        assert!(state.devices().devices[0].connected);
    }

    #[test]
    fn a_burst_that_ends_where_it_began_reports_the_change_it_made() {
        let mut state = BluetoothState::new();
        apply(&mut state, &added(vec![device(false)]));
        let flip = |connected| {
            change(InterfaceProperties::Device(DeviceProperties {
                connected: Some(connected),
                ..DeviceProperties::default()
            }))
        };
        // Intermediate changes count; publishing is guarded by comparing snapshots, not here.
        assert!(apply_batch(
            &mut state,
            vec![(1, flip(true)), (2, flip(false))]
        ));
        assert!(!state.devices().devices[0].connected);
    }

    #[test]
    fn no_adapter_means_empty_lists() {
        let state = BluetoothState::new();
        assert!(state.adapters().adapters.is_empty());
        assert!(state.devices().devices.is_empty());
        let from_nothing = state_from(&ManagedObjects::new());
        assert_eq!(from_nothing, state);
    }

    #[test]
    fn reads_the_managed_objects() {
        let value = |v: Variant<'_>| OwnedVariant::try_from(v).expect("plain value");
        let props = |items: Vec<(&str, OwnedVariant)>| {
            items
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect()
        };
        let mut objects = ManagedObjects::new();
        objects.insert(
            "/org/bluez".try_into().unwrap(),
            [("org.bluez.AgentManager1".try_into().unwrap(), props(vec![]))].into(),
        );
        objects.insert(
            "/org/bluez/hci0".try_into().unwrap(),
            [(
                "org.bluez.Adapter1".try_into().unwrap(),
                props(vec![
                    ("Powered", value(Variant::from(true))),
                    ("Alias", value(Variant::from("laptop"))),
                ]),
            )]
            .into(),
        );
        objects.insert(
            DEVICE.try_into().unwrap(),
            [
                (
                    "org.bluez.Device1".try_into().unwrap(),
                    props(vec![("Connected", value(Variant::from(true)))]),
                ),
                (
                    "org.bluez.Battery1".try_into().unwrap(),
                    props(vec![("Percentage", value(Variant::from(40_u8)))]),
                ),
            ]
            .into(),
        );

        let state = state_from(&objects);
        let adapters = state.adapters().adapters;
        assert_eq!(adapters.len(), 1);
        assert!(adapters[0].powered);
        let devices = state.devices().devices;
        assert_eq!(devices.len(), 1);
        assert!(devices[0].connected);
        assert_eq!(devices[0].battery, Some(0.4));
        assert_eq!(devices[0].adapter.as_deref(), Some("/org/bluez/hci0"));
    }
}
