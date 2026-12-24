//! The six `bt.*` commands.
//!
//! Each command is its own task, so a `Connect` that takes half a minute holds up only its caller.
//! Every call goes to the unique name of whoever owns `org.bluez` when the session started, so a
//! command can never start `bluetoothd`; with no daemon the reply is `ok: false`.
//!
//! What a command needs from the state (the owner, the adapters and devices it may name, the
//! scans it started) lives in [`Targets`], which the session keeps up to date. Paths from a caller
//! are checked against it before anything goes on the bus, so a typo is a refusal and not a call
//! at a stranger's object.
//!
//! A refusal and a BlueZ error are replies with `ok: false` and the text in `error`. A command
//! whose arguments cannot be decoded is a bus error instead, like in the other services.
//!
//! Pairing that needs a PIN or a confirmation needs a BlueZ agent, which the service does not
//! register: BlueZ answers `Pair` with its own error, and that goes back in `error`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::bluetooth::{
    BluetoothAdapter, BluetoothCommandReply, BluetoothDevice, BluetoothDeviceArgs,
    BluetoothRemoveArgs, BluetoothScanArgs, BluetoothSetPoweredArgs,
};
use tokio::time::timeout;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, ObjectPath};

use super::proxy::{Adapter1Proxy, Device1Proxy};
use super::reducer::parent_adapter_path;
use crate::ctx::{Command, ServiceCtx};

pub(super) const SET_POWERED: &str = "bt.set_powered";
pub(super) const SCAN: &str = "bt.scan";
pub(super) const CONNECT: &str = "bt.connect";
pub(super) const DISCONNECT: &str = "bt.disconnect";
pub(super) const PAIR: &str = "bt.pair";
pub(super) const REMOVE: &str = "bt.remove";

/// Calls that BlueZ answers at once: power, scan, remove.
const QUICK: Duration = Duration::from_secs(10);
/// `Disconnect` waits for the link to go down, which a device out of range makes slow.
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// `Connect` resolves services and may page a device that is asleep; BlueZ itself gives up after
/// about half a minute, so this only bounds a daemon that never answers.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
/// `Pair` waits for the remote side and, with an agent, for a person.
const PAIR_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the `CancelPairing` that follows a timed-out `Pair` gets.
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

/// What the commands may act on, kept up to date by the session.
#[derive(Default)]
pub(super) struct Targets {
    /// Who runs `bluetoothd` now.
    owner: Option<OwnedUniqueName>,
    adapters: Vec<BluetoothAdapter>,
    devices: Vec<BluetoothDevice>,
    /// Adapters where this service's own connection has `StartDiscovery` in effect. BlueZ ties a
    /// scan to the client that asked and lets only that client stop it.
    scanning: HashSet<String>,
}

pub(super) type Shared = Rc<RefCell<Targets>>;

impl Targets {
    /// A session starts against `owner`. Nothing of an earlier daemon is true any more, scans
    /// included: BlueZ drops them with the daemon.
    pub(super) fn begin(&mut self, owner: OwnedUniqueName) {
        *self = Self {
            owner: Some(owner),
            ..Self::default()
        };
    }

    /// There is no daemon.
    pub(super) fn lost(&mut self) {
        *self = Self::default();
    }

    /// The state as last published.
    pub(super) fn update(
        &mut self,
        adapters: Vec<BluetoothAdapter>,
        devices: Vec<BluetoothDevice>,
    ) {
        self.adapters = adapters;
        self.devices = devices;
    }

    fn adapter(&self, path: &str) -> Result<&BluetoothAdapter, String> {
        self.adapters
            .iter()
            .find(|adapter| adapter.path == path)
            .ok_or_else(|| format!("unknown Bluetooth adapter {path}"))
    }

    fn device(&self, path: &str) -> Result<&BluetoothDevice, String> {
        self.devices
            .iter()
            .find(|device| device.path == path)
            .ok_or_else(|| format!("unknown Bluetooth device {path}"))
    }

    /// Checks a request against the state and says what to call.
    fn plan(&self, request: &Request) -> Result<Action, String> {
        match request {
            Request::SetPowered { adapter, powered } => {
                self.adapter(adapter)?;
                Ok(Action::SetPowered {
                    adapter: adapter.clone(),
                    powered: *powered,
                })
            }
            Request::Scan { adapter, enabled } => {
                let known = self.adapter(adapter)?;
                let ours = self.scanning.contains(adapter);
                Ok(match scan_plan(*enabled, ours, known.discovering) {
                    Scan::Start => Action::StartScan {
                        adapter: adapter.clone(),
                    },
                    Scan::Stop => Action::StopScan {
                        adapter: adapter.clone(),
                    },
                    Scan::Nothing => Action::Nothing,
                    Scan::Refuse(why) => return Err(why.to_owned()),
                })
            }
            Request::Connect { device } => {
                self.device(device)?;
                Ok(Action::Connect(device.clone()))
            }
            Request::Disconnect { device } => {
                self.device(device)?;
                Ok(Action::Disconnect(device.clone()))
            }
            Request::Pair { device } => {
                self.device(device)?;
                Ok(Action::Pair(device.clone()))
            }
            Request::Remove { device, adapter } => Ok(Action::Remove {
                adapter: self.remove_adapter(device, adapter.as_deref())?,
                device: device.clone(),
            }),
        }
    }

    /// The adapter `RemoveDevice` goes to.
    ///
    /// A given adapter must exist and own the device. Otherwise it is the device's own adapter,
    /// from the state and then from its path (`/org/bluez/hci0/dev_...`), and only then, for a
    /// device the state has already lost, the one adapter there is.
    fn remove_adapter(&self, device: &str, given: Option<&str>) -> Result<String, String> {
        let known = self.device(device).ok();
        let own = known
            .and_then(|device| device.adapter.as_deref())
            .or_else(|| parent_adapter_path(device));
        match given {
            Some(adapter) => {
                self.adapter(adapter)?;
                if let Some(own) = own.filter(|own| *own != adapter) {
                    return Err(format!("{device} belongs to {own}, not to {adapter}"));
                }
                Ok(adapter.to_owned())
            }
            None => {
                if known.is_none() {
                    return Err(format!("unknown Bluetooth device {device}"));
                }
                if let Some(own) = own {
                    self.adapter(own)?;
                    return Ok(own.to_owned());
                }
                match self.adapters.as_slice() {
                    [only] => Ok(only.path.clone()),
                    _ => Err(format!("cannot tell which adapter {device} belongs to")),
                }
            }
        }
    }
}

/// What to do about a scan request.
#[derive(Debug, PartialEq, Eq)]
enum Scan {
    Start,
    Stop,
    Nothing,
    Refuse(&'static str),
}

/// Decides a scan request from who started the scan. `ours` is whether this service's connection
/// has `StartDiscovery` in effect; `discovering` is what the adapter reports.
///
/// The commands are meant for a toggle, so repeating one is not an error. A start always asks
/// BlueZ, which counts clients, and treats its own `InProgress` as done; that also restarts a scan
/// BlueZ dropped, say because the adapter was switched off. A stop without a start of ours has
/// nothing to stop: BlueZ would answer "No discovery started" and could not stop another client's
/// scan anyway. If another program is scanning, that is said instead of pretending to stop it.
fn scan_plan(enabled: bool, ours: bool, discovering: bool) -> Scan {
    match (enabled, ours, discovering) {
        (true, _, _) => Scan::Start,
        (false, true, _) => Scan::Stop,
        (false, false, false) => Scan::Nothing,
        (false, false, true) => Scan::Refuse("discovery was started by another program"),
    }
}

/// A command with its arguments.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    SetPowered {
        adapter: String,
        powered: bool,
    },
    Scan {
        adapter: String,
        enabled: bool,
    },
    Connect {
        device: String,
    },
    Disconnect {
        device: String,
    },
    Pair {
        device: String,
    },
    Remove {
        device: String,
        adapter: Option<String>,
    },
}

/// What the BlueZ side gets after the checks.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    SetPowered { adapter: String, powered: bool },
    StartScan { adapter: String },
    StopScan { adapter: String },
    Connect(String),
    Disconnect(String),
    Pair(String),
    Remove { adapter: String, device: String },
    Nothing,
}

fn bad_command(channel: &str) -> ErrorPayload {
    ErrorPayload {
        code: ErrorCode::UnknownCommand,
        message: format!("{channel} is not a Bluetooth command"),
    }
}

fn request(command: &Command) -> Result<Request, ErrorPayload> {
    Ok(match command.channel() {
        SET_POWERED => {
            let args = command.args::<BluetoothSetPoweredArgs>()?;
            Request::SetPowered {
                adapter: args.adapter,
                powered: args.powered,
            }
        }
        SCAN => {
            let args = command.args::<BluetoothScanArgs>()?;
            Request::Scan {
                adapter: args.adapter,
                enabled: args.enabled,
            }
        }
        CONNECT => Request::Connect {
            device: command.args::<BluetoothDeviceArgs>()?.device,
        },
        DISCONNECT => Request::Disconnect {
            device: command.args::<BluetoothDeviceArgs>()?.device,
        },
        PAIR => Request::Pair {
            device: command.args::<BluetoothDeviceArgs>()?.device,
        },
        REMOVE => {
            let args = command.args::<BluetoothRemoveArgs>()?;
            Request::Remove {
                device: args.device,
                adapter: args.adapter,
            }
        }
        other => return Err(bad_command(other)),
    })
}

/// Handles one command and answers it.
pub(super) async fn handle(ctx: ServiceCtx, conn: Connection, shared: Shared, command: Command) {
    let request = match request(&command) {
        Ok(request) => request,
        Err(err) => return ctx.fail(command, err),
    };
    let result = execute(&conn, &shared, &request).await;
    if let Err(why) = &result {
        tracing::debug!("{} refused or failed: {why}", command.channel());
    }
    ctx.reply(
        command,
        &BluetoothCommandReply {
            ok: result.is_ok(),
            error: result.err(),
        },
    );
}

async fn execute(conn: &Connection, shared: &Shared, request: &Request) -> Result<(), String> {
    let (owner, action) = {
        let targets = shared.borrow();
        let owner = targets
            .owner
            .clone()
            .ok_or_else(|| "BlueZ is not running".to_owned())?;
        (owner, targets.plan(request)?)
    };
    match action {
        Action::Nothing => Ok(()),
        Action::SetPowered { adapter, powered } => {
            let adapter = adapter_proxy(conn, &owner, adapter).await?;
            quick(adapter.set_powered(powered))
                .await
                .map_err(Failure::text)
        }
        Action::StartScan { adapter } => {
            let path = adapter.clone();
            let proxy = adapter_proxy(conn, &owner, adapter).await?;
            // Before the call, so that a stop that comes while it runs is sent and not taken for
            // having nothing to stop. The bus keeps the two calls in order.
            let new = scan_started(shared, &owner, &path);
            match quick(proxy.start_discovery()).await {
                Ok(()) => Ok(()),
                // This connection already has it running.
                Err(Failure::Bus(err)) if error_name(&err) == Some(IN_PROGRESS) => Ok(()),
                Err(Failure::Bus(err)) => {
                    if new {
                        scan_stopped(shared, &owner, &path);
                    }
                    Err(describe(&err))
                }
                // It may still start, so it stays ours to stop.
                Err(err @ Failure::Timeout) => Err(err.text()),
            }
        }
        Action::StopScan { adapter } => {
            let path = adapter.clone();
            let proxy = adapter_proxy(conn, &owner, adapter).await?;
            match quick(proxy.stop_discovery()).await {
                Ok(()) => {}
                Err(Failure::Bus(err)) if is_no_discovery(&err) => {}
                // The scan may still run, so it stays ours and another stop can end it.
                Err(err) => return Err(err.text()),
            }
            scan_stopped(shared, &owner, &path);
            Ok(())
        }
        Action::Connect(device) => {
            let device = device_proxy(conn, &owner, device).await?;
            slow(CONNECT_TIMEOUT, device.connect()).await
        }
        Action::Disconnect(device) => {
            let device = device_proxy(conn, &owner, device).await?;
            slow(DISCONNECT_TIMEOUT, device.disconnect()).await
        }
        Action::Pair(device) => {
            let device = device_proxy(conn, &owner, device).await?;
            match timeout(PAIR_TIMEOUT, device.pair()).await {
                Ok(result) => result.map_err(|err| describe(&err)),
                Err(_) => {
                    // A pairing left running keeps the device busy for the next attempt.
                    let _ = timeout(CANCEL_TIMEOUT, device.cancel_pairing()).await;
                    Err("pairing timed out".to_owned())
                }
            }
        }
        Action::Remove { adapter, device } => {
            let adapter = adapter_proxy(conn, &owner, adapter).await?;
            let path = ObjectPath::try_from(device.as_str()).map_err(|err| err.to_string())?;
            quick(adapter.remove_device(&path))
                .await
                .map_err(Failure::text)
        }
    }
}

/// Records that this connection asks for a scan on `adapter`, unless the daemon changed
/// meanwhile. Returns whether that is new.
fn scan_started(shared: &Shared, owner: &OwnedUniqueName, adapter: &str) -> bool {
    let mut targets = shared.borrow_mut();
    targets.owner.as_ref() == Some(owner) && targets.scanning.insert(adapter.to_owned())
}

/// Records that this connection has no scan on `adapter`, unless the daemon changed meanwhile.
///
/// The adapter's own `discovering` is cleared too, ahead of the signal that will say the same: a
/// stop repeated before that signal must not take our own scan for another program's.
fn scan_stopped(shared: &Shared, owner: &OwnedUniqueName, adapter: &str) {
    let mut targets = shared.borrow_mut();
    if targets.owner.as_ref() != Some(owner) {
        return;
    }
    targets.scanning.remove(adapter);
    if let Some(known) = targets.adapters.iter_mut().find(|a| a.path == adapter) {
        known.discovering = false;
    }
}

async fn adapter_proxy(
    conn: &Connection,
    owner: &OwnedUniqueName,
    path: String,
) -> Result<Adapter1Proxy<'static>, String> {
    Adapter1Proxy::builder(conn)
        .destination(owner.clone())
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|err| err.to_string())
}

async fn device_proxy(
    conn: &Connection,
    owner: &OwnedUniqueName,
    path: String,
) -> Result<Device1Proxy<'static>, String> {
    Device1Proxy::builder(conn)
        .destination(owner.clone())
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|err| err.to_string())
}

/// Why a call failed.
enum Failure {
    Bus(zbus::Error),
    Timeout,
}

impl Failure {
    fn text(self) -> String {
        match self {
            Self::Bus(err) => describe(&err),
            Self::Timeout => "BlueZ did not answer in time".to_owned(),
        }
    }
}

async fn quick(call: impl Future<Output = zbus::Result<()>>) -> Result<(), Failure> {
    match timeout(QUICK, call).await {
        Ok(result) => result.map_err(Failure::Bus),
        Err(_) => Err(Failure::Timeout),
    }
}

async fn slow(limit: Duration, call: impl Future<Output = zbus::Result<()>>) -> Result<(), String> {
    match timeout(limit, call).await {
        Ok(result) => result.map_err(|err| describe(&err)),
        Err(_) => Err("BlueZ did not answer in time".to_owned()),
    }
}

const IN_PROGRESS: &str = "org.bluez.Error.InProgress";

/// The D-Bus error name of a failed call.
fn error_name(err: &zbus::Error) -> Option<&str> {
    match err {
        zbus::Error::MethodError(name, _, _) => Some(name.as_str()),
        _ => None,
    }
}

/// `StopDiscovery` without a start: BlueZ says `Failed` with this text.
fn is_no_discovery(err: &zbus::Error) -> bool {
    match err {
        zbus::Error::MethodError(name, Some(text), _) => {
            name.as_str() == "org.bluez.Error.Failed" && text.contains("No discovery started")
        }
        _ => false,
    }
}

/// The text of a failed call, for `error`.
fn describe(err: &zbus::Error) -> String {
    match err {
        zbus::Error::MethodError(name, text, _) => bus_error_text(name.as_str(), text.as_deref()),
        other => other.to_string(),
    }
}

/// BlueZ's own text first, then the error's short name: `Authentication Failed
/// (AuthenticationFailed)`.
fn bus_error_text(name: &str, text: Option<&str>) -> String {
    let short = name
        .strip_prefix("org.bluez.Error.")
        .or_else(|| name.strip_prefix("org.freedesktop.DBus.Error."))
        .unwrap_or(name);
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) if text == short => text.to_owned(),
        Some(text) => format!("{text} ({short})"),
        None => short.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(path: &str, discovering: bool) -> BluetoothAdapter {
        BluetoothAdapter {
            path: path.into(),
            address: None,
            alias: None,
            powered: true,
            discovering,
            discoverable: false,
        }
    }

    fn device(path: &str, adapter: Option<&str>) -> BluetoothDevice {
        BluetoothDevice {
            path: path.into(),
            adapter: adapter.map(Into::into),
            address: None,
            alias: None,
            icon: None,
            connected: false,
            paired: false,
            battery: None,
        }
    }

    const HCI0: &str = "/org/bluez/hci0";
    const HCI1: &str = "/org/bluez/hci1";
    const ON0: &str = "/org/bluez/hci0/dev_00_00_5E_00_53_01";
    const ON1: &str = "/org/bluez/hci1/dev_00_00_5E_00_53_02";

    fn targets() -> Targets {
        Targets {
            adapters: vec![adapter(HCI0, false), adapter(HCI1, false)],
            devices: vec![device(ON0, Some(HCI0)), device(ON1, None)],
            ..Targets::default()
        }
    }

    fn remove(device: &str, adapter: Option<&str>) -> Result<String, String> {
        targets().remove_adapter(device, adapter)
    }

    #[test]
    fn remove_uses_the_adapter_that_was_given() {
        assert_eq!(remove(ON0, Some(HCI0)).unwrap(), HCI0);
    }

    #[test]
    fn remove_takes_the_devices_own_adapter_from_the_state() {
        // Not the first adapter, and not what the path says either.
        let mut targets = targets();
        targets.devices = vec![device(ON0, Some(HCI1))];
        assert_eq!(targets.remove_adapter(ON0, None).unwrap(), HCI1);
    }

    #[test]
    fn remove_takes_the_adapter_from_the_path_when_the_state_has_none() {
        assert_eq!(remove(ON1, None).unwrap(), HCI1);
    }

    #[test]
    fn remove_falls_back_to_the_only_adapter() {
        let mut targets = targets();
        targets.adapters = vec![adapter(HCI0, false)];
        targets.devices = vec![device("/odd/path", None)];
        assert_eq!(targets.remove_adapter("/odd/path", None).unwrap(), HCI0);
        // With two adapters and nothing to go by, guessing would remove from the wrong one.
        targets.adapters.push(adapter(HCI1, false));
        assert!(targets.remove_adapter("/odd/path", None).is_err());
    }

    #[test]
    fn remove_refuses_what_does_not_match() {
        assert!(remove("/org/bluez/hci0/dev_unknown", None).is_err());
        assert!(remove(ON0, Some("/org/bluez/hci9")).is_err());
        let wrong = remove(ON0, Some(HCI1)).unwrap_err();
        assert!(wrong.contains("belongs to"), "{wrong}");
    }

    #[test]
    fn scan_toggle_is_idempotent() {
        // Start always asks BlueZ; it knows about its own InProgress.
        for (ours, discovering) in [(false, false), (true, true), (true, false), (false, true)] {
            assert_eq!(scan_plan(true, ours, discovering), Scan::Start);
        }
        assert_eq!(scan_plan(false, true, true), Scan::Stop);
        assert_eq!(scan_plan(false, true, false), Scan::Stop);
        // Nothing of ours to stop.
        assert_eq!(scan_plan(false, false, false), Scan::Nothing);
        assert!(matches!(scan_plan(false, false, true), Scan::Refuse(_)));
    }

    #[test]
    fn plans_check_paths_against_the_state() {
        let targets = targets();
        let unknown = Request::Connect {
            device: "/org/bluez/hci0/dev_FF".into(),
        };
        assert!(targets.plan(&unknown).unwrap_err().contains("unknown"));
        let power = Request::SetPowered {
            adapter: "/org/bluez/hci7".into(),
            powered: true,
        };
        assert!(targets.plan(&power).is_err());
        let ok = Request::Pair { device: ON0.into() };
        assert_eq!(targets.plan(&ok).unwrap(), Action::Pair(ON0.into()));
        let remove = Request::Remove {
            device: ON1.into(),
            adapter: None,
        };
        assert_eq!(
            targets.plan(&remove).unwrap(),
            Action::Remove {
                adapter: HCI1.into(),
                device: ON1.into()
            }
        );
    }

    #[test]
    fn a_scan_of_ours_is_stopped_and_a_new_daemon_forgets_it() {
        let mut targets = targets();
        targets.scanning.insert(HCI0.into());
        let stop = Request::Scan {
            adapter: HCI0.into(),
            enabled: false,
        };
        assert_eq!(
            targets.plan(&stop).unwrap(),
            Action::StopScan {
                adapter: HCI0.into()
            }
        );
        targets.begin(":1.5".try_into().unwrap());
        assert!(targets.scanning.is_empty());
        assert!(targets.adapters.is_empty());
    }

    #[test]
    fn our_own_scan_is_not_taken_for_another_programs() {
        let shared = Shared::default();
        let owner: OwnedUniqueName = ":1.5".try_into().unwrap();
        shared.borrow_mut().begin(owner.clone());
        shared
            .borrow_mut()
            .update(vec![adapter(HCI0, false)], vec![]);
        let stop = Request::Scan {
            adapter: HCI0.into(),
            enabled: false,
        };

        // A stop while the start is still under way is sent, before any signal says "discovering".
        assert!(scan_started(&shared, &owner, HCI0));
        assert!(!scan_started(&shared, &owner, HCI0));
        assert_eq!(
            shared.borrow().plan(&stop).unwrap(),
            Action::StopScan {
                adapter: HCI0.into()
            }
        );

        shared
            .borrow_mut()
            .update(vec![adapter(HCI0, true)], vec![]);
        scan_stopped(&shared, &owner, HCI0);
        // The signal that says "not discovering" has not come yet, and a second stop must pass.
        assert_eq!(shared.borrow().plan(&stop).unwrap(), Action::Nothing);

        // A daemon that came and went since the call changes nothing.
        let other: OwnedUniqueName = ":1.9".try_into().unwrap();
        assert!(!scan_started(&shared, &other, HCI0));
        assert!(shared.borrow().scanning.is_empty());
    }

    #[test]
    fn error_text_leads_with_bluez_own_words() {
        assert_eq!(
            bus_error_text(
                "org.bluez.Error.AuthenticationFailed",
                Some("Authentication Failed")
            ),
            "Authentication Failed (AuthenticationFailed)"
        );
        assert_eq!(bus_error_text("org.bluez.Error.NotReady", None), "NotReady");
        assert_eq!(
            bus_error_text("org.freedesktop.DBus.Error.NoReply", Some("")),
            "NoReply"
        );
        assert_eq!(
            bus_error_text("org.bluez.Error.Failed", Some("Failed")),
            "Failed"
        );
    }
}
