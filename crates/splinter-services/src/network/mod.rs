//! NetworkManager state, devices and access points, and Wi-Fi scans.
//!
//! One session per NetworkManager owner, like the power service: it follows the bus name, points
//! everything at the owner's unique name so that a call never starts NetworkManager, and turns the
//! three channels to their empty snapshots while the daemon is missing.
//!
//! NetworkManager has an ObjectManager at `/org/freedesktop`, so the session needs no proxy per
//! device or access point and no match rule per object. It holds two matches, both on the
//! owner's unique name: the ObjectManager's `InterfacesAdded` and `InterfacesRemoved`, and
//! `PropertiesChanged` under `/org/freedesktop/NetworkManager`. It subscribes first, then reads
//! everything with `GetManagedObjects`, so nothing is lost in between; after that it never asks
//! again, because a change carries its new values.
//!
//! Nothing polls. Changes are not published as they come: the first one that matters opens a
//! short window and one publish ends it. Strength changes, which never stop while the radio sees
//! access points, wait longer than the rest.

pub mod proxy;
pub mod reducer;

use std::cell::RefCell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use futures_lite::StreamExt;
use serde::Serialize;
use splinter_ipc::schema::network::{
    NetworkCommandReply, NetworkDeviceList, NetworkScanArgs, NetworkState, NetworkWifiApList,
};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};
use zbus::fdo::{self, DBusProxy, ObjectManagerProxy};
use zbus::message::Type as MessageType;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Error, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use proxy::WirelessProxy;
use reducer::{Change, MANAGER_PATH, Model, Props, scan_outcome, scan_targets, unavailable_state};

const STATE: &str = "network.state";
const DEVICES: &str = "network.devices";
const APS: &str = "network.wifi.aps";
const SCAN: &str = "network.scan";

const NM: &str = "org.freedesktop.NetworkManager";
/// Where NetworkManager's ObjectManager is. Its own objects are below it.
const OBJECT_MANAGER_PATH: &str = "/org/freedesktop";

/// How long one scan request gets. NetworkManager answers at once; this is for a stuck one.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the first read of all objects gets, before the session fails and is retried.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a burst of changes is gathered before it is published. Started by the first change.
const SETTLE: Duration = Duration::from_millis(100);
/// The same for a change of signal strength alone. Strength never stops moving by a point or two
/// while the radio hears access points, and a bar on screen has no use for a faster update.
const STRENGTH_SETTLE: Duration = Duration::from_secs(2);
/// Queue of each match, for a burst such as a scan that finds many access points. The session
/// handles a message without waiting, so this is room for the time it isn't polled.
const QUEUED: std::num::NonZeroUsize = std::num::NonZeroUsize::new(1024).unwrap();

/// Declares the service: three state channels and one command.
///
/// Unavailable is what each starts with: no daemon, no devices, no access points.
pub fn service() -> Service {
    Service::new("network", run)
        .event(STATE, &unavailable_state())
        .event(
            DEVICES,
            &NetworkDeviceList {
                devices: Vec::new(),
            },
        )
        .event(
            APS,
            &NetworkWifiApList {
                access_points: Vec::new(),
            },
        )
        .command(SCAN)
        // Only a lost system bus ends the run; a missing daemon is handled inside.
        .restart(Backoff::default())
}

/// What a command needs to know, kept up to date by the session.
#[derive(Default)]
struct Targets {
    /// Who runs NetworkManager now.
    owner: Option<OwnedUniqueName>,
    /// Paths of the Wi-Fi devices.
    wifi: Vec<String>,
}

type Shared = Rc<RefCell<Targets>>;

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    let conn = Connection::system().await?;
    let shared = Shared::default();
    let outs = Outs::new(&ctx);
    let mut network = pin!(follow(&conn, NM, &outs, &shared));
    // One task per command, so a slow daemon holds up only its own caller.
    let mut calls = JoinSet::new();
    loop {
        tokio::select! {
            // Returns only when the bus connection fails.
            Err(err) = &mut network => return Err(err.into()),
            command = commands.recv() => match command {
                Some(command) => {
                    calls.spawn_local(scan(ctx.clone(), conn.clone(), shared.clone(), command));
                }
                None => return Ok(()),
            },
            Some(done) = calls.join_next(), if !calls.is_empty() => {
                if let Err(err) = done {
                    tracing::error!("network.scan task failed: {err}");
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

/// The three channels.
struct Outs {
    state: Out<NetworkState>,
    devices: Out<NetworkDeviceList>,
    aps: Out<NetworkWifiApList>,
}

impl Outs {
    fn new(ctx: &ServiceCtx) -> Self {
        Self {
            state: Out::new(ctx, STATE),
            devices: Out::new(ctx, DEVICES),
            aps: Out::new(ctx, APS),
        }
    }

    fn publish(&self, model: &Model) {
        self.state.publish(model.state());
        self.devices.publish(model.device_list());
        self.aps.publish(model.access_point_list());
    }

    fn absent(&self) {
        self.state.publish(unavailable_state());
        self.devices.publish(NetworkDeviceList {
            devices: Vec::new(),
        });
        self.aps.publish(NetworkWifiApList {
            access_points: Vec::new(),
        });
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

/// Runs a session against whoever owns `name`, for as long as the owner stays.
///
/// A session that fails while its owner is still there is retried with a bounded backoff; a new
/// owner starts over at once. Returns only when the bus connection fails.
async fn follow(
    conn: &Connection,
    name: &'static str,
    outs: &Outs,
    shared: &Shared,
) -> zbus::Result<Infallible> {
    let absent = || {
        *shared.borrow_mut() = Targets::default();
        outs.absent();
    };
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
            Err(err) = session(conn, current.clone(), outs, shared) => {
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

/// The messages of one match, filtered by the bus to NetworkManager alone.
async fn matched(
    conn: &Connection,
    owner: &OwnedUniqueName,
    rule: zbus::match_rule::Builder<'_>,
) -> zbus::Result<MessageStream> {
    let rule: MatchRule<'_> = rule
        .msg_type(MessageType::Signal)
        .sender(owner.clone())
        .build()?;
    MessageStream::for_match_rule(rule, conn, Some(QUEUED)).await
}

/// One owner of NetworkManager: reads it, then follows its signals until it fails.
async fn session(
    conn: &Connection,
    owner: OwnedUniqueName,
    outs: &Outs,
    shared: &Shared,
) -> zbus::Result<Infallible> {
    // Subscribe before reading, so that a change in between is queued.
    let mut objects = matched(
        conn,
        &owner,
        MatchRule::builder()
            .interface("org.freedesktop.DBus.ObjectManager")
            .path(OBJECT_MANAGER_PATH),
    )
    .await?;
    let mut properties = matched(
        conn,
        &owner,
        MatchRule::builder()
            .interface("org.freedesktop.DBus.Properties")
            .member("PropertiesChanged")
            .path_namespace(MANAGER_PATH),
    )
    .await?;

    let manager = ObjectManagerProxy::builder(conn)
        .destination(owner.clone())
        .path(OBJECT_MANAGER_PATH)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let mut model = Model::default();
    let objects_now = timeout(READ_TIMEOUT, manager.get_managed_objects())
        .await
        .map_err(|_| Error::Failure("NetworkManager did not list its objects in time".into()))??;
    for (path, interfaces) in objects_now {
        for (interface, props) in interfaces {
            model.apply(path.as_str(), interface.as_str(), &props);
        }
    }
    publish(outs, shared, &owner, &model);

    // When the pending changes are due, and the longest the first of them may wait.
    let mut due: Option<Instant> = None;
    loop {
        tokio::select! {
            // Objects first: a property signal for an object only counts once the signal that
            // made the object has been seen. Both streams are filled in the order the bus sent.
            biased;
            message = objects.next() => {
                let message = message.ok_or_else(|| stopped("the object manager"))??;
                arm(&mut due, Instant::now(), handle_object(&mut model, &message));
            }
            message = properties.next() => {
                let message = message.ok_or_else(|| stopped("property changes"))??;
                arm(&mut due, Instant::now(), handle_changed(&mut model, &message));
            }
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                due = None;
                publish(outs, shared, &owner, &model);
            }
        }
    }
}

fn stopped(what: &str) -> Error {
    Error::Failure(format!("NetworkManager stopped sending {what}"))
}

fn publish(outs: &Outs, shared: &Shared, owner: &OwnedUniqueName, model: &Model) {
    {
        let mut targets = shared.borrow_mut();
        targets.owner = Some(owner.clone());
        targets.wifi = model.wifi_devices();
    }
    outs.publish(model);
}

/// Opens the window for a change, or leaves the open one as it is: the first change decides when
/// the publish happens, so a stream of changes can't hold it back. A change that matters more
/// may shorten the wait.
fn arm(due: &mut Option<Instant>, now: Instant, change: Change) {
    let wait = match change {
        Change::None => return,
        Change::Strength => STRENGTH_SETTLE,
        Change::Structural => SETTLE,
    };
    let at = now + wait;
    *due = Some(due.map_or(at, |open| open.min(at)));
}

/// `InterfacesAdded` and `InterfacesRemoved`.
fn handle_object(model: &mut Model, message: &Message) -> Change {
    let header = message.header();
    let body = message.body();
    match header.member().map(|member| member.as_str()) {
        Some("InterfacesAdded") => {
            let Ok((path, interfaces)) =
                body.deserialize::<(OwnedObjectPath, HashMap<String, Props>)>()
            else {
                tracing::warn!("NetworkManager sent an InterfacesAdded this service can't read");
                return Change::None;
            };
            interfaces
                .iter()
                .map(|(interface, props)| model.apply(path.as_str(), interface, props))
                .max()
                .unwrap_or(Change::None)
        }
        Some("InterfacesRemoved") => {
            let Ok((path, interfaces)) = body.deserialize::<(OwnedObjectPath, Vec<String>)>()
            else {
                tracing::warn!("NetworkManager sent an InterfacesRemoved this service can't read");
                return Change::None;
            };
            model.remove(path.as_str(), &interfaces)
        }
        _ => Change::None,
    }
}

/// `PropertiesChanged`. The signals that only carry values this service ignores end here.
fn handle_changed(model: &mut Model, message: &Message) -> Change {
    let header = message.header();
    let Some(path) = header.path() else {
        return Change::None;
    };
    let body = message.body();
    let Ok((interface, changed, _invalidated)) =
        body.deserialize::<(String, HashMap<String, OwnedVariant>, Vec<String>)>()
    else {
        tracing::warn!("NetworkManager sent a PropertiesChanged this service can't read");
        return Change::None;
    };
    model.apply_changed(path.as_str(), &interface, &changed)
}

/// Handles `network.scan`. A refusal is a reply with `ok: false`, not a bus error.
async fn scan(ctx: ServiceCtx, conn: Connection, shared: Shared, command: Command) {
    let args = match command.args::<NetworkScanArgs>() {
        Ok(args) => args,
        Err(err) => return ctx.fail(command, err),
    };
    let (owner, wifi) = {
        let targets = shared.borrow();
        (targets.owner.clone(), targets.wifi.clone())
    };
    let result = match owner {
        None => Err("NetworkManager is not running".to_owned()),
        Some(owner) => match scan_targets(&wifi, args.device.as_deref()) {
            Err(err) => Err(err),
            Ok(devices) => {
                match timeout(CALL_TIMEOUT, request_scans(&conn, owner, devices)).await {
                    Ok(result) => result,
                    Err(_) => Err("NetworkManager did not answer in time".to_owned()),
                }
            }
        },
    };
    ctx.reply(
        command,
        &NetworkCommandReply {
            ok: result.is_ok(),
            error: result.err(),
        },
    );
}

/// Asks each device for a scan at once. NetworkManager refuses one that follows another too
/// closely; that comes back as the error. The new access points arrive as signals.
async fn request_scans(
    conn: &Connection,
    owner: OwnedUniqueName,
    devices: Vec<String>,
) -> Result<(), String> {
    let mut results = Vec::with_capacity(devices.len());
    // One after the other: a request is answered at once, and there are rarely two adapters.
    for device in devices {
        results.push(request_scan(conn, &owner, device).await);
    }
    scan_outcome(results)
}

async fn request_scan(
    conn: &Connection,
    owner: &OwnedUniqueName,
    device: String,
) -> Result<(), String> {
    let wifi = WirelessProxy::builder(conn)
        .destination(owner.clone())
        .path(device)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|err| err.to_string())?;
    wifi.request_scan(HashMap::new())
        .await
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_change_opens_the_window_and_later_ones_do_not_move_it() {
        let start = Instant::now();
        let mut due = None;
        arm(&mut due, start, Change::Strength);
        assert_eq!(due, Some(start + STRENGTH_SETTLE));
        // A burst of strength changes, each later than the last, never extends the wait.
        arm(
            &mut due,
            start + Duration::from_millis(900),
            Change::Strength,
        );
        arm(
            &mut due,
            start + Duration::from_millis(1900),
            Change::Strength,
        );
        assert_eq!(due, Some(start + STRENGTH_SETTLE));
    }

    #[test]
    fn a_structural_change_shortens_a_strength_wait_but_never_the_other_way() {
        let start = Instant::now();
        let mut due = None;
        arm(&mut due, start, Change::Strength);
        let later = start + Duration::from_millis(500);
        arm(&mut due, later, Change::Structural);
        assert_eq!(due, Some(later + SETTLE));
        arm(&mut due, later, Change::Strength);
        assert_eq!(due, Some(later + SETTLE));
    }

    #[test]
    fn a_change_nobody_sees_opens_no_window() {
        let mut due = None;
        arm(&mut due, Instant::now(), Change::None);
        assert_eq!(due, None);
    }
}
