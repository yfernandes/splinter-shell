//! Screen and keyboard brightness: read from sysfs, written through logind.
//!
//! - **Changes** come from the kernel's `change` uevents ([`uevent`]), so a hardware key, another
//!   tool and our own writes all show up, and nothing polls. On a uevent the service reads sysfs
//!   again and publishes only what differs. The socket is opened before the first read, so a change
//!   in between is not lost.
//! - **`brightness.set`** calls `Session.SetBrightness` on logind, which writes the device for the
//!   user without a udev rule. Only the screen backlight can be set; see `docs/services.md`.
//!   Writes run one at a time, and while one is in flight only the newest requested value is kept:
//!   a slider drag sends many, and the intermediate ones would only delay the last. Every command
//!   still gets an answer, the one of the write that covered it.
//! - **No backlight** is not a failure. Nothing is published for a device that was never there, and
//!   `set` replies with `ok: false`. A device that goes away gets the unavailable snapshot.
//!
//! The session logind needs is found without relying on the environment: this process may run in
//! `user@.service`, which has no session of its own. See [`set_brightness`].

pub mod sysfs;
pub mod uevent;

use std::future::pending;
use std::path::Path;
use std::time::Duration;

use splinter_ipc::schema::brightness::{BrightnessSetArgs, BrightnessSetReply, BrightnessState};
use tokio::task::JoinSet;
use tokio::time::timeout;
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath};
use zbus_systemd::login1::{ManagerProxy, SessionProxy, UserProxy};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use sysfs::{DeviceKind, Options};
use uevent::Uevents;

const SCREEN: &str = "brightness.screen";
const KEYBOARD: &str = "brightness.keyboard";
const SET: &str = "brightness.set";

const SYSFS: &str = "/sys/class";

/// logind resolves this to the caller's own session, or its user's display session.
const AUTO_SESSION: &str = "/org/freedesktop/login1/session/auto";

/// How long one write gets. logind answers at once; this is for a stuck one.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Declares the service: two state channels and one command.
pub fn service() -> Service {
    Service::new("brightness", run)
        .event(SCREEN, &unavailable())
        .event(KEYBOARD, &unavailable())
        .command(SET)
        // Only a lost bus or socket ends the run; a missing backlight is handled inside.
        .restart(Backoff::default())
}

/// What a channel says when the device is gone: no maximum, no name.
fn unavailable() -> BrightnessState {
    BrightnessState {
        value: 0.0,
        raw: 0,
        max: 0,
        device: String::new(),
    }
}

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    // Before the first read of sysfs. Without it the service still works, but sees only its own
    // writes.
    let uevents = match Uevents::open() {
        Ok(uevents) => Some(uevents),
        Err(err) => {
            tracing::warn!("brightness: no uevent socket, hardware changes will not show: {err}");
            None
        }
    };
    let conn = Connection::system().await?;
    let root = Path::new(SYSFS);
    let mut screen = Out::new(&ctx, SCREEN, "screen backlight");
    let mut keyboard = Out::new(&ctx, KEYBOARD, "keyboard backlight");
    refresh(root, &mut screen, &mut keyboard);

    let mut queue = Coalescer::new();
    // Holds at most one write.
    let mut writes: JoinSet<(Vec<Command>, Result<f64, String>)> = JoinSet::new();
    loop {
        tokio::select! {
            result = changed(uevents.as_ref()) => {
                result?;
                refresh(root, &mut screen, &mut keyboard);
            }
            command = commands.recv() => match command {
                Some(command) => accept(&ctx, command, &mut queue),
                None => return Ok(()),
            },
            Some(done) = writes.join_next(), if !writes.is_empty() => match done {
                Ok((commands, result)) => {
                    for command in commands {
                        ctx.reply(command, &set_reply(&result));
                    }
                    // Without a socket this is the only way a change is seen.
                    refresh(root, &mut screen, &mut keyboard);
                }
                // The commands inside were dropped, and so answered with an error.
                Err(err) => tracing::error!("brightness.set task failed: {err}"),
            },
        }
        if writes.is_empty()
            && let Some((value, commands)) = queue.take()
        {
            let conn = conn.clone();
            writes.spawn_local(async move {
                let result = set_brightness(&conn, root, value).await;
                (commands, result)
            });
        }
    }
}

async fn changed(uevents: Option<&Uevents>) -> std::io::Result<()> {
    match uevents {
        Some(uevents) => uevents.changed().await,
        None => pending().await,
    }
}

/// Queues a `brightness.set`, or answers it at once when it can't be used.
fn accept(ctx: &ServiceCtx, command: Command, queue: &mut Coalescer<Command>) {
    match command.args::<BrightnessSetArgs>() {
        // JSON has no NaN, but a value that isn't a number must never become raw 0.
        Ok(args) if args.value.is_finite() => queue.push(args.value, command),
        Ok(_) => ctx.reply(
            command,
            &set_reply(&Err("value must be a number".to_owned())),
        ),
        Err(err) => ctx.fail(command, err),
    }
}

/// Keeps the newest requested value, and the commands waiting for it.
struct Coalescer<C> {
    value: Option<f64>,
    waiting: Vec<C>,
}

impl<C> Coalescer<C> {
    fn new() -> Self {
        Self {
            value: None,
            waiting: Vec::new(),
        }
    }

    /// Adds a request. It replaces any earlier value that wasn't taken yet.
    fn push(&mut self, value: f64, command: C) {
        self.value = Some(value);
        self.waiting.push(command);
    }

    /// Takes the newest value with every command it covers, in the order they arrived.
    fn take(&mut self) -> Option<(f64, Vec<C>)> {
        let value = self.value.take()?;
        Some((value, std::mem::take(&mut self.waiting)))
    }
}

/// The reply for `brightness.set`: a refusal is a reply with `ok: false`, not a bus error.
fn set_reply(result: &Result<f64, String>) -> BrightnessSetReply {
    match result {
        Ok(value) => BrightnessSetReply {
            ok: true,
            value: Some(*value),
            error: None,
        },
        Err(error) => BrightnessSetReply {
            ok: false,
            value: None,
            error: Some(error.clone()),
        },
    }
}

/// What a channel last said, so that only a change is published.
struct Out {
    ctx: ServiceCtx,
    channel: &'static str,
    what: &'static str,
    /// The last snapshot published, the unavailable one included.
    last: Option<BrightnessState>,
    /// Whether the device was there at the last look, for logging only the changes.
    present: Option<bool>,
}

impl Out {
    fn new(ctx: &ServiceCtx, channel: &'static str, what: &'static str) -> Self {
        Self {
            ctx: ctx.clone(),
            channel,
            what,
            last: None,
            present: None,
        }
    }

    fn update(&mut self, now: Option<BrightnessState>) {
        if self.present != Some(now.is_some()) {
            match &now {
                Some(state) => tracing::info!("brightness: {} is {}", self.what, state.device),
                None => tracing::info!("brightness: no {}", self.what),
            }
            self.present = Some(now.is_some());
        }
        if let Some(snapshot) = decide(self.last.as_ref(), now) {
            self.ctx.publish(self.channel, &snapshot);
            self.last = Some(snapshot);
        }
    }
}

/// What to publish, given what was published last and what is there now.
///
/// A device that was never there publishes nothing, so a subscriber sees no event for it. One that
/// was there and is gone publishes the unavailable snapshot, once.
fn decide(last: Option<&BrightnessState>, now: Option<BrightnessState>) -> Option<BrightnessState> {
    match now {
        Some(now) => (last != Some(&now)).then_some(now),
        None => match last {
            Some(last) if *last != unavailable() => Some(unavailable()),
            _ => None,
        },
    }
}

fn refresh(root: &Path, screen: &mut Out, keyboard: &mut Out) {
    let (now_screen, now_keyboard) = read_states(root);
    screen.update(now_screen);
    keyboard.update(now_keyboard);
}

/// Reads the screen and keyboard backlights, each `None` when missing or unreadable.
fn read_states(root: &Path) -> (Option<BrightnessState>, Option<BrightnessState>) {
    let devices = match sysfs::discover(root, &Options::default()) {
        Ok(devices) => devices,
        Err(err) => {
            tracing::warn!("brightness: {err}");
            return (None, None);
        }
    };
    let read = |kind: DeviceKind| {
        let device = devices.iter().find(|device| device.kind == kind)?;
        match sysfs::read_device(device) {
            Ok(state) => Some(state),
            Err(err) => {
                tracing::warn!("brightness: {err}");
                None
            }
        }
    };
    (read(DeviceKind::Screen), read(DeviceKind::Keyboard))
}

/// Sets the screen backlight to `value` (0 to 1) and returns what was set, normalized again.
async fn set_brightness(conn: &Connection, root: &Path, value: f64) -> Result<f64, String> {
    let devices = sysfs::discover(root, &Options::default()).map_err(|err| err.to_string())?;
    let device = devices
        .iter()
        .find(|device| device.kind == DeviceKind::Screen)
        .ok_or("no screen backlight found")?;
    let max = sysfs::read_device(device)
        .map_err(|err| err.to_string())?
        .max;
    let raw = sysfs::normalized_to_raw(value, max);
    match timeout(CALL_TIMEOUT, write_raw(conn, &device.name, raw)).await {
        Ok(result) => result?,
        Err(_) => return Err("logind did not answer in time".to_owned()),
    }
    sysfs::normalized(raw, max).map_err(|err| err.to_string())
}

/// Calls `Session.SetBrightness`, on the first session that accepts it.
///
/// The environment can't be trusted for the session: a process started by `user@.service` has no
/// `XDG_SESSION_ID` and belongs to no session. So, in order: the session of this process, the one
/// named by `XDG_SESSION_ID`, the display session of this process's user, and logind's own `auto`.
/// An error from the first session that was tried is the one reported.
async fn write_raw(conn: &Connection, device: &str, raw: u32) -> Result<(), String> {
    let manager = ManagerProxy::new(conn)
        .await
        .map_err(|err| err.to_string())?;
    let pid = std::process::id();
    let mut tried: Vec<OwnedObjectPath> = Vec::new();
    let mut first_error: Option<String> = None;

    for step in 0..4 {
        let path = match step {
            0 => manager.get_session_by_pid(pid).await.ok(),
            1 => match std::env::var("XDG_SESSION_ID") {
                Ok(id) => manager.get_session(id).await.ok(),
                Err(_) => None,
            },
            2 => display_of_user(conn, &manager, pid).await,
            _ => OwnedObjectPath::try_from(AUTO_SESSION).ok(),
        };
        let Some(path) = path else { continue };
        if tried.contains(&path) {
            continue;
        }
        match set_on(conn, &path, device, raw).await {
            Ok(()) => return Ok(()),
            Err(err) => {
                first_error.get_or_insert(format!("{path}: {err}"));
                tried.push(path);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "no login session found".to_owned()))
}

async fn set_on(
    conn: &Connection,
    session: &OwnedObjectPath,
    device: &str,
    raw: u32,
) -> zbus::Result<()> {
    SessionProxy::builder(conn)
        .path(session.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .set_brightness("backlight".to_owned(), device.to_owned(), raw)
        .await
}

/// The graphical session of the user that `pid` belongs to, even if `pid` has no session.
async fn display_of_user(
    conn: &Connection,
    manager: &ManagerProxy<'_>,
    pid: u32,
) -> Option<OwnedObjectPath> {
    let user = manager.get_user_by_pid(pid).await.ok()?;
    let user = UserProxy::builder(conn)
        .path(user)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    let (id, path) = user.display().await.ok()?;
    display_session(&id, path)
}

/// The session path of a user's `Display` property, which has none as `("", "/")`.
fn display_session(id: &str, path: OwnedObjectPath) -> Option<OwnedObjectPath> {
    (!id.is_empty() && path.as_str() != "/").then_some(path)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    fn state(raw: u32) -> BrightnessState {
        BrightnessState {
            value: f64::from(raw) / 100.0,
            raw,
            max: 100,
            device: "intel_backlight".to_owned(),
        }
    }

    #[test]
    fn a_device_that_was_never_there_publishes_nothing() {
        assert_eq!(decide(None, None), None);
    }

    #[test]
    fn only_a_changed_reading_is_published() {
        assert_eq!(decide(None, Some(state(40))), Some(state(40)));
        assert_eq!(decide(Some(&state(40)), Some(state(40))), None);
        assert_eq!(decide(Some(&state(40)), Some(state(50))), Some(state(50)));
    }

    #[test]
    fn a_device_that_goes_away_publishes_unavailable_once() {
        assert_eq!(decide(Some(&state(40)), None), Some(unavailable()));
        assert_eq!(decide(Some(&unavailable()), None), None);
        // And it comes back.
        assert_eq!(
            decide(Some(&unavailable()), Some(state(40))),
            Some(state(40))
        );
    }

    #[test]
    fn the_newest_value_covers_every_waiting_command() {
        let mut queue = Coalescer::new();
        assert!(queue.take().is_none());
        queue.push(0.1, 1);
        queue.push(0.5, 2);
        queue.push(0.3, 3);
        assert_eq!(queue.take(), Some((0.3, vec![1, 2, 3])));
        assert!(queue.take().is_none());
        // Starts over after a take.
        queue.push(0.9, 4);
        assert_eq!(queue.take(), Some((0.9, vec![4])));
    }

    #[test]
    fn replies_carry_the_value_or_the_error() {
        assert_eq!(
            set_reply(&Ok(0.5)),
            BrightnessSetReply {
                ok: true,
                value: Some(0.5),
                error: None
            }
        );
        let reply = set_reply(&Err("no screen backlight found".to_owned()));
        assert!(!reply.ok);
        assert_eq!(reply.value, None);
        assert_eq!(reply.error.as_deref(), Some("no screen backlight found"));
    }

    #[test]
    fn a_user_without_a_display_session_has_none() {
        let path = |text: &str| OwnedObjectPath::try_from(text).expect("object path");
        assert_eq!(display_session("", path("/")), None);
        assert_eq!(display_session("3", path("/")), None);
        assert_eq!(
            display_session("3", path("/org/freedesktop/login1/session/_33")),
            Some(path("/org/freedesktop/login1/session/_33"))
        );
    }

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "splinter-brightness-test-{}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }

        fn write(&self, rel: &str, contents: &str) {
            let full = self.0.join(rel);
            std::fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
            std::fs::write(full, contents).expect("file");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn no_backlight_reads_as_no_state() {
        let tmp = TempDir::new();
        // Class directories that exist but hold nothing relevant.
        tmp.write("leds/input3::capslock/brightness", "0\n");
        assert_eq!(read_states(&tmp.0), (None, None));
    }

    #[test]
    fn reads_screen_and_keyboard_states() {
        let tmp = TempDir::new();
        tmp.write("backlight/amdgpu_bl1/brightness", "50\n");
        tmp.write("backlight/amdgpu_bl1/max_brightness", "100\n");
        tmp.write("leds/asus::kbd_backlight/brightness", "1\n");
        tmp.write("leds/asus::kbd_backlight/max_brightness", "3\n");
        let (screen, keyboard) = read_states(&tmp.0);
        assert_eq!(screen.map(|s| (s.raw, s.max)), Some((50, 100)));
        assert_eq!(keyboard.map(|s| (s.raw, s.max)), Some((1, 3)));
    }
}
