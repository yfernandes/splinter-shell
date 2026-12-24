//! Battery and power profile, from UPower and power-profiles-daemon.
//!
//! The two daemons are independent: each has its own task, which follows the daemon's bus name
//! and gives up nothing when the other is missing, late or restarting. A task never touches a
//! name that has no owner: proxies point at the owner's unique name, so a call can't make the bus
//! start the daemon (both are D-Bus activatable). The shell shows power state; it must not wake
//! a daemon the user turned off.
//!
//! Nothing polls. Each task subscribes to its signals first, then reads the state, so a change in
//! between is not lost; after that it reads again only when told.

pub mod proxy;
pub mod reducer;

use std::cell::RefCell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::future::{Future, pending};
use std::pin::pin;
use std::time::Duration;

use futures_lite::StreamExt;
use serde::Serialize;
use splinter_ipc::schema::power::{
    PowerBattery, PowerProfile, PowerProfileSetArgs, PowerProfileSetReply,
};
use tokio::task::JoinSet;
use tokio::time::timeout;
use zbus::fdo::{self, DBusProxy, PropertiesChanged, PropertiesChangedStream, PropertiesProxy};
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Error};
use zbus::{OwnedObjectPath, OwnedVariant};

use crate::ctx::{Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use proxy::{DeviceProxy, PowerProfilesProxy, UPowerProxy};
use reducer::{BatteryProperties, BatteryReducer, ProfileEntry, ProfileProperties, ProfileReducer};

const BATTERY: &str = "power.battery";
const PROFILE: &str = "power.profile";
const SET_PROFILE: &str = "power.profile.set";

const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const PPD: &str = "org.freedesktop.UPower.PowerProfiles";
const PPD_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

/// How long one profile change gets. The daemon answers at once; this is for a stuck one.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Declares the service: two state channels and one command.
///
/// Unavailable is what each reducer starts with: no battery, and no profiles.
pub fn service() -> Service {
    Service::new("power", run)
        .event(BATTERY, &BatteryReducer::new().snapshot())
        .event(PROFILE, ProfileReducer::new().snapshot())
        .command(SET_PROFILE)
        // Only a lost system bus ends the run; a missing daemon is handled inside.
        .restart(Backoff::default())
}

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    let conn = Connection::system().await?;
    let mut battery = pin!(follow_battery(&ctx, &conn));
    let mut profile = pin!(follow_profile(&ctx, &conn));
    // One task per command, so a slow daemon holds up only its own caller.
    let mut calls = JoinSet::new();
    loop {
        tokio::select! {
            // The followers return only when the bus connection fails.
            Err(err) = &mut battery => return Err(err.into()),
            Err(err) = &mut profile => return Err(err.into()),
            command = commands.recv() => match command {
                Some(command) => {
                    calls.spawn_local(set_profile(ctx.clone(), conn.clone(), command));
                }
                None => return Ok(()),
            },
            Some(done) = calls.join_next(), if !calls.is_empty() => {
                if let Err(err) = done {
                    tracing::error!("power.profile.set task failed: {err}");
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
        owner_of(&self.dbus, self.name).await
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

async fn owner_of(dbus: &DBusProxy<'_>, name: &str) -> zbus::Result<Option<OwnedUniqueName>> {
    match dbus.get_name_owner(name.try_into()?).await {
        Ok(owner) => Ok(Some(owner)),
        Err(fdo::Error::NameHasNoOwner(_)) => Ok(None),
        Err(err) => Err(err.into()),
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

async fn follow_battery(ctx: &ServiceCtx, conn: &Connection) -> zbus::Result<Infallible> {
    let out = Out::new(ctx, BATTERY);
    follow(
        conn,
        UPOWER,
        || out.publish(BatteryReducer::new().snapshot()),
        |owner| battery_session(conn, owner, &out),
    )
    .await
}

/// The device that stands for all batteries, and the signals of its properties.
struct Display {
    path: OwnedObjectPath,
    device: DeviceProxy<'static>,
    changes: PropertiesChangedStream,
}

async fn properties_changes(
    conn: &Connection,
    owner: &OwnedUniqueName,
    path: &str,
) -> zbus::Result<PropertiesChangedStream> {
    PropertiesProxy::builder(conn)
        .destination(owner.clone())
        .path(path.to_owned())
        .build()
        .await?
        .receive_properties_changed()
        .await
}

/// Opens the display device UPower names now, or `None` when it names none.
async fn open_display(
    conn: &Connection,
    owner: &OwnedUniqueName,
    upower: &UPowerProxy<'_>,
) -> zbus::Result<Option<Display>> {
    let path = match upower.get_display_device().await {
        Ok(path) => path,
        Err(Error::MethodError(..)) => return Ok(None),
        Err(err) => return Err(err),
    };
    // Subscribe before the caller reads, as everywhere.
    let changes = properties_changes(conn, owner, path.as_str()).await?;
    let device = DeviceProxy::builder(conn)
        .destination(owner.clone())
        .path(path.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    Ok(Some(Display {
        path,
        device,
        changes,
    }))
}

async fn read_device(device: &DeviceProxy<'_>) -> BatteryProperties {
    let (state, percentage, energy_rate, time_to_empty, time_to_full, is_present, device_type) = tokio::join!(
        device.state(),
        device.percentage(),
        device.energy_rate(),
        device.time_to_empty(),
        device.time_to_full(),
        device.is_present(),
        device.type_(),
    );
    // A property that can't be read keeps its last value.
    BatteryProperties {
        state: state.ok(),
        percentage: percentage.ok(),
        energy_rate: energy_rate.ok(),
        time_to_empty: time_to_empty.ok(),
        time_to_full: time_to_full.ok(),
        is_present: is_present.ok(),
        device_type: device_type.ok(),
    }
}

/// Why the session looks at UPower again.
enum Wake {
    /// UPower itself changed, or a device came or went: `OnBattery` and the display device may
    /// have changed.
    Upower,
    /// The display device's properties changed.
    Device,
}

async fn battery_session(
    conn: &Connection,
    owner: OwnedUniqueName,
    out: &Out<PowerBattery>,
) -> zbus::Result<Infallible> {
    let upower = UPowerProxy::builder(conn)
        .destination(owner.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let mut upower_changes = properties_changes(conn, &owner, UPOWER_PATH).await?;
    let mut added = upower.receive_device_added().await?;
    let mut removed = upower.receive_device_removed().await?;

    let mut reducer = BatteryReducer::new();
    let mut display: Option<Display> = None;
    let mut wake = Wake::Upower;
    loop {
        let mut on_battery = None;
        if matches!(wake, Wake::Upower) {
            on_battery = Some(upower.on_battery().await?);
            // The display device can change while running: follow whatever UPower names now.
            let named = open_display(conn, &owner, &upower).await?;
            if named.as_ref().map(|d| &d.path) != display.as_ref().map(|d| &d.path) {
                display = named;
            }
        }
        let props = match &display {
            Some(display) => read_device(&display.device).await,
            // No display device means no battery.
            None => BatteryProperties {
                is_present: Some(false),
                ..BatteryProperties::default()
            },
        };
        reducer.update(&props, on_battery);
        out.publish(reducer.snapshot());

        wake = tokio::select! {
            Some(_) = upower_changes.next() => Wake::Upower,
            Some(_) = added.next() => Wake::Upower,
            Some(_) = removed.next() => Wake::Upower,
            Some(_) = display_changed(&mut display) => Wake::Device,
            else => return Err(Error::Failure("UPower stopped sending signals".into())),
        };
    }
}

async fn display_changed(display: &mut Option<Display>) -> Option<PropertiesChanged> {
    match display {
        Some(display) => display.changes.next().await,
        None => pending().await,
    }
}

async fn follow_profile(ctx: &ServiceCtx, conn: &Connection) -> zbus::Result<Infallible> {
    let out = Out::new(ctx, PROFILE);
    follow(
        conn,
        PPD,
        || out.publish(ProfileReducer::new().snapshot().clone()),
        |owner| profile_session(conn, owner, &out),
    )
    .await
}

async fn profile_session(
    conn: &Connection,
    owner: OwnedUniqueName,
    out: &Out<PowerProfile>,
) -> zbus::Result<Infallible> {
    let daemon = PowerProfilesProxy::builder(conn)
        .destination(owner.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let mut changes = properties_changes(conn, &owner, PPD_PATH).await?;

    let mut reducer = ProfileReducer::new();
    loop {
        let (active, profiles) = tokio::join!(daemon.active_profile(), daemon.profiles());
        reducer.update(ProfileProperties {
            active_profile: Some(active?),
            profiles: Some(profile_entries(&profiles?)),
        });
        out.publish(reducer.snapshot().clone());

        if changes.next().await.is_none() {
            return Err(Error::Failure(
                "power-profiles-daemon stopped sending signals".into(),
            ));
        }
    }
}

/// Reads the `Profiles` property: one dictionary per profile.
fn profile_entries(profiles: &[HashMap<String, OwnedVariant>]) -> Vec<ProfileEntry> {
    let text = |entry: &HashMap<String, OwnedVariant>, key: &str| {
        let value = entry.get(key)?;
        value.downcast_ref::<&str>().ok().map(str::to_owned)
    };
    profiles
        .iter()
        .map(|entry| ProfileEntry {
            profile: text(entry, "Profile"),
            driver: text(entry, "Driver"),
        })
        .collect()
}

async fn set_profile(ctx: ServiceCtx, conn: Connection, command: crate::ctx::Command) {
    let args = match command.args::<PowerProfileSetArgs>() {
        Ok(args) => args,
        Err(err) => return ctx.fail(command, err),
    };
    let result = match timeout(CALL_TIMEOUT, write_profile(&conn, &args.profile)).await {
        Ok(result) => result,
        Err(_) => Err("power-profiles-daemon did not answer in time".to_owned()),
    };
    ctx.reply(command, &profile_set_reply(&args.profile, result));
}

/// Sets `ActiveProfile`. The daemon rejects a profile it doesn't have. The new value reaches
/// `power.profile` through the daemon's change signal, like any other change.
async fn write_profile(conn: &Connection, profile: &str) -> Result<(), String> {
    let dbus = DBusProxy::new(conn).await.map_err(|err| err.to_string())?;
    let owner = match owner_of(&dbus, PPD).await {
        Ok(Some(owner)) => owner,
        Ok(None) => return Err("power-profiles-daemon is not running".to_owned()),
        Err(err) => return Err(err.to_string()),
    };
    let daemon = async {
        PowerProfilesProxy::builder(conn)
            .destination(owner)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }
    .await
    .map_err(|err| err.to_string())?;
    daemon
        .set_active_profile(profile)
        .await
        .map_err(|err| err.to_string())
}

/// The reply for `power.profile.set`: a refusal is a reply with `ok: false`, not a bus error.
fn profile_set_reply(profile: &str, result: Result<(), String>) -> PowerProfileSetReply {
    PowerProfileSetReply {
        ok: result.is_ok(),
        profile: profile.to_owned(),
        error: result.err(),
    }
}

#[cfg(test)]
mod tests {
    use zbus::Variant;

    use super::*;

    fn entry(pairs: &[(&str, &str)]) -> HashMap<String, OwnedVariant> {
        pairs
            .iter()
            .map(|(key, value)| {
                let value = OwnedVariant::try_from(Variant::from(*value)).expect("string value");
                ((*key).to_owned(), value)
            })
            .collect()
    }

    #[test]
    fn reads_profile_entries() {
        let entries = profile_entries(&[
            entry(&[("Profile", "power-saver"), ("Driver", "amd_pstate")]),
            entry(&[("Profile", "balanced")]),
            entry(&[("Driver", "x")]),
        ]);
        assert_eq!(
            entries,
            vec![
                ProfileEntry {
                    profile: Some("power-saver".into()),
                    driver: Some("amd_pstate".into()),
                },
                ProfileEntry {
                    profile: Some("balanced".into()),
                    driver: None,
                },
                ProfileEntry {
                    profile: None,
                    driver: Some("x".into()),
                },
            ]
        );
    }

    #[test]
    fn an_accepted_profile_replies_ok() {
        let reply = profile_set_reply("performance", Ok(()));
        assert_eq!(
            reply,
            PowerProfileSetReply {
                ok: true,
                profile: "performance".into(),
                error: None,
            }
        );
    }

    #[test]
    fn a_refused_profile_replies_with_the_error() {
        let reply = profile_set_reply("turbo", Err("no such profile".into()));
        assert!(!reply.ok);
        assert_eq!(reply.profile, "turbo");
        assert_eq!(reply.error.as_deref(), Some("no such profile"));
    }
}
