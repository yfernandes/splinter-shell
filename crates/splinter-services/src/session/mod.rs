//! Sleep and resume, and the power, suspend and logout actions, through logind.
//!
//! # `session.sleep`
//!
//! A **state** channel, not an ephemeral event: see [`SessionSleep`]. A shell whose JavaScript was
//! frozen during the sleep, or one that subscribes late, gets the latest value from the cache; the
//! `sleeps` counter tells it that a sleep happened even if it never saw `sleeping: true`.
//!
//! The service holds a `sleep` **delay** inhibitor, so that logind waits for it before sleeping:
//!
//! 1. `PrepareForSleep(true)`: publish `sleeping: true`, wait [`grace`], drop the inhibitor. The
//!    wait is a fifth of logind's `InhibitDelayMaxUSec`, from 250 ms to 1.5 s (default 5 s: 1 s), so we are
//!    always done well before logind gives up on us and sleeps anyway. There is no way for a
//!    shell to answer that it is ready, so the time is fixed and the shell has to be quick.
//! 2. `PrepareForSleep(false)`: publish `sleeping: false` and take the inhibitor again. If the
//!    sleep was cancelled before the inhibitor was dropped, it is simply kept.
//!
//! The only timers are the grace wait and the retries of a failed `Inhibit`, so an idle service
//! sleeps like everything else. Without the inhibitor (logind refused, or the retries ran out) the
//! signals are still published, only with no time for the shell to react.
//!
//! logind missing at start, appearing late, or restarting is the usual follow-the-owner loop of
//! the power service: proxies point at the owner's unique name, so a call never starts logind,
//! and a new owner starts a fresh session with a fresh inhibitor (the old fd died with the old
//! logind).
//!
//! # Commands
//!
//! `session.poweroff`, `.reboot`, `.suspend` and `.hibernate` call the same-named method of
//! logind's `Manager`. A denied or unsupported action is a reply with `ok: false` and logind's
//! error, `name: message`; logind says it itself (`Sleep verb 'hibernate' not supported`), so
//! there is no `Can*` pre-check to go stale.
//!
//! `interactive` is `true`: the user just chose the action, so if polkit needs a password
//! (other users logged in, an inhibitor in the way) a polkit agent should be allowed to ask. With
//! `false` those cases would simply be denied. Without an agent they are denied either way. Such
//! a call can wait for a person, so it gets [`ACTION_TIMEOUT`], and each runs as its own task so
//! it blocks nobody else.
//!
//! `session.logout` asks logind to **terminate our own session**. Not the compositor's own exit:
//! that is Hyprland-specific and a shell framework should work the same under any compositor.
//! Which session is ours is found without trusting the environment, because the process may run
//! in `user@.service` where `GetSessionByPID` fails: the session of this process, the one in
//! `XDG_SESSION_ID`, then the display session of our user. A session that belongs to another user
//! is never used. **Untested on a real session:** under a greeter plus a session manager such as
//! uwsm the compositor lives in user units rather than the session scope, so whether terminating
//! the session also ends the compositor and the apps depends on the setup. If it doesn't, the
//! fix is to call the session manager's stop from the shell, not to guess here.

use std::cell::RefCell;
use std::convert::Infallible;
use std::future::pending;
use std::os::unix::fs::MetadataExt;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use futures_lite::StreamExt;
use splinter_ipc::schema::session::{SessionActionArgs, SessionActionReply, SessionSleep};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};
use zbus::fdo::{self, DBusProxy};
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Error, OwnedFd, OwnedObjectPath};
use zbus_systemd::login1::{ManagerProxy, SessionProxy, UserProxy};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};

const SLEEP: &str = "session.sleep";
const POWEROFF: &str = "session.poweroff";
const REBOOT: &str = "session.reboot";
const SUSPEND: &str = "session.suspend";
const HIBERNATE: &str = "session.hibernate";
const LOGOUT: &str = "session.logout";

const LOGIND: &str = "org.freedesktop.login1";

/// Shown by `systemd-inhibit --list`.
const INHIBIT_WHO: &str = "Splinter";
const INHIBIT_WHY: &str = "Lets the shell react before the system sleeps";

/// What logind uses when `InhibitDelayMaxUSec` can't be read.
const DEFAULT_DELAY_MAX: Duration = Duration::from_secs(5);

/// How long an action gets. Longer than a normal call because polkit may be asking a person.
const ACTION_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a lookup or an `Inhibit` gets. logind answers at once; this is for a stuck one.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Declares the service: one state channel and the five actions.
///
/// Unavailable is awake with no sleeps counted.
pub fn service() -> Service {
    Service::new("session", run)
        .event(SLEEP, &awake(0))
        .command(POWEROFF)
        .command(REBOOT)
        .command(SUSPEND)
        .command(HIBERNATE)
        .command(LOGOUT)
        // Only a lost system bus ends the run; a missing logind is handled inside.
        .restart(Backoff::default())
}

fn awake(sleeps: u32) -> SessionSleep {
    SessionSleep {
        sleeping: false,
        sleeps,
    }
}

/// The state after `PrepareForSleep(start)`, or `None` when it changes nothing.
fn after_signal(now: SessionSleep, start: bool) -> Option<SessionSleep> {
    let next = if start {
        SessionSleep {
            sleeping: true,
            // A repeated `true` is not another sleep.
            sleeps: if now.sleeping {
                now.sleeps
            } else {
                now.sleeps.saturating_add(1)
            },
        }
    } else {
        awake(now.sleeps)
    };
    (next != now).then_some(next)
}

/// How long the shell gets between `sleeping: true` and the inhibitor being dropped.
///
/// A fifth of logind's `InhibitDelayMaxUSec`, from 250 ms up to 1.5 s: enough to lock a screen,
/// far from the point where logind loses patience. A tiny maximum shrinks it to half of itself.
fn grace(delay_max: Option<Duration>) -> Duration {
    let max = delay_max.unwrap_or(DEFAULT_DELAY_MAX);
    let floor = Duration::from_millis(250).min(max / 2);
    (max / 5).clamp(floor, Duration::from_millis(1500))
}

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    let conn = Connection::system().await?;
    // The owner of login1 as the follower last saw it, for the commands.
    let owner: Rc<RefCell<Option<OwnedUniqueName>>> = Rc::default();
    let out = Out::new(&ctx);
    let mut follower = pin!(follow(&conn, &owner, &out));
    // One task per command, so a stuck polkit prompt holds up only its own caller.
    let mut calls = JoinSet::new();
    loop {
        tokio::select! {
            // Returns only when the bus connection fails.
            Err(err) = &mut follower => return Err(err.into()),
            command = commands.recv() => match command {
                Some(command) => {
                    calls.spawn_local(act(ctx.clone(), conn.clone(), owner.borrow().clone(), command));
                }
                None => return Ok(()),
            },
            Some(done) = calls.join_next(), if !calls.is_empty() => {
                if let Err(err) = done {
                    tracing::error!("session action task failed: {err}");
                }
            }
        }
    }
}

/// What `session.sleep` last said, so that only a change is published.
struct Out {
    ctx: ServiceCtx,
    state: RefCell<SessionSleep>,
}

impl Out {
    /// Publishes the awake state, so that `get` and a late subscriber have a value from the start
    /// even while logind is missing.
    fn new(ctx: &ServiceCtx) -> Self {
        ctx.publish(SLEEP, &awake(0));
        Self {
            ctx: ctx.clone(),
            state: RefCell::new(awake(0)),
        }
    }

    fn signal(&self, start: bool) {
        let mut state = self.state.borrow_mut();
        if let Some(next) = after_signal(*state, start) {
            self.ctx.publish(SLEEP, &next);
            *state = next;
        }
    }
}

/// Follows who owns `org.freedesktop.login1`, and runs a [`session`] for each owner.
///
/// Create the watch before reading the owner, so that a change in between is queued. A session that
/// fails while its owner is still there is retried with a bounded backoff; a new owner starts over
/// at once. Returns only when the bus connection fails.
async fn follow(
    conn: &Connection,
    shared: &RefCell<Option<OwnedUniqueName>>,
    out: &Out,
) -> zbus::Result<Infallible> {
    let dbus = DBusProxy::new(conn).await?;
    let mut changes = dbus
        .receive_name_owner_changed_with_args(&[(0, LOGIND)])
        .await?;
    let mut owner = owner_of(&dbus).await?;
    let mut backoff = Backoff::default();
    loop {
        *shared.borrow_mut() = owner.clone();
        let Some(current) = owner.clone() else {
            tracing::info!("logind is not running; waiting for it");
            // Nothing to hold, and no sleep can be announced.
            out.signal(false);
            owner = next_owner(&mut changes).await?;
            backoff.reset();
            continue;
        };
        let next = tokio::select! {
            next = next_owner(&mut changes) => Some(next?),
            Err(err) = session(conn, current.clone(), out) => {
                tracing::warn!("logind session failed: {err}");
                tokio::select! {
                    next = next_owner(&mut changes) => Some(next?),
                    true = backoff.wait() => None,
                    else => Some(next_owner(&mut changes).await?),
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

async fn owner_of(dbus: &DBusProxy<'_>) -> zbus::Result<Option<OwnedUniqueName>> {
    match dbus.get_name_owner(LOGIND.try_into()?).await {
        Ok(owner) => Ok(Some(owner)),
        Err(fdo::Error::NameHasNoOwner(_)) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

async fn next_owner(
    changes: &mut zbus::fdo::NameOwnerChangedStream,
) -> zbus::Result<Option<OwnedUniqueName>> {
    let Some(signal) = changes.next().await else {
        return Err(Error::Failure("the bus stopped sending signals".into()));
    };
    let args = signal.args()?;
    Ok(args
        .new_owner
        .as_ref()
        .map(|owner| OwnedUniqueName::from(owner.to_owned())))
}

async fn manager_of<'a>(
    conn: &Connection,
    owner: &OwnedUniqueName,
) -> zbus::Result<ManagerProxy<'a>> {
    ManagerProxy::builder(conn)
        .destination(owner.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// Takes the delay inhibitor. The inhibitor is held as long as the descriptor is open.
async fn take_inhibitor(manager: &ManagerProxy<'_>) -> Result<OwnedFd, String> {
    let call = manager.inhibit(
        "sleep".to_owned(),
        INHIBIT_WHO.to_owned(),
        INHIBIT_WHY.to_owned(),
        "delay".to_owned(),
    );
    match timeout(CALL_TIMEOUT, call).await {
        Ok(Ok(fd)) => Ok(fd),
        Ok(Err(err)) => Err(describe(&err)),
        Err(_) => Err("logind did not answer in time".to_owned()),
    }
}

async fn at(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}

/// Holds the inhibitor and publishes sleep and resume against one owner of logind.
///
/// Subscribes first, then takes the inhibitor, so a sleep that starts in between is announced.
async fn session(conn: &Connection, owner: OwnedUniqueName, out: &Out) -> zbus::Result<Infallible> {
    let manager = manager_of(conn, &owner).await?;
    let mut signals = manager.receive_prepare_for_sleep().await?;
    let grace = grace(
        manager
            .inhibit_delay_max_u_sec()
            .await
            .ok()
            .map(Duration::from_micros),
    );
    // A new owner knows nothing of an earlier sleep.
    out.signal(false);

    let mut inhibitor: Option<OwnedFd> = None;
    // The two things that wait for a time. Both are `None` when idle.
    let mut release_at: Option<Instant> = None;
    let mut retake_at: Option<Instant> = Some(Instant::now());
    let mut backoff = Backoff::default();
    let mut warned = false;
    loop {
        tokio::select! {
            signal = signals.next() => {
                let Some(signal) = signal else {
                    return Err(Error::Failure("the bus stopped sending signals".into()));
                };
                let start = signal.args()?.start;
                out.signal(start);
                if start {
                    // Too late to take it now: the sleep has begun.
                    retake_at = None;
                    release_at = inhibitor.as_ref().map(|_| Instant::now() + grace);
                } else {
                    // The sleep was cancelled, or is over.
                    release_at = None;
                    if inhibitor.is_none() {
                        backoff.reset();
                        retake_at = Some(Instant::now());
                    }
                }
            }
            () = at(release_at) => {
                release_at = None;
                inhibitor = None;
                tracing::debug!("session: sleep inhibitor released");
            }
            () = at(retake_at) => match take_inhibitor(&manager).await {
                Ok(fd) => {
                    inhibitor = Some(fd);
                    retake_at = None;
                    backoff.reset();
                    warned = false;
                    tracing::debug!("session: sleep inhibitor taken");
                }
                Err(err) => {
                    if !warned {
                        tracing::warn!("session: no sleep inhibitor, the shell gets no time to react: {err}");
                        warned = true;
                    }
                    retake_at = backoff.next_delay().map(|delay| Instant::now() + delay);
                }
            },
        }
    }
}

/// A logind action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    PowerOff,
    Reboot,
    Suspend,
    Hibernate,
    Logout,
}

impl Action {
    fn of(channel: &str) -> Option<Self> {
        Some(match channel {
            POWEROFF => Self::PowerOff,
            REBOOT => Self::Reboot,
            SUSPEND => Self::Suspend,
            HIBERNATE => Self::Hibernate,
            LOGOUT => Self::Logout,
            _ => return None,
        })
    }
}

/// Whether polkit may ask the user. See the module docs.
const INTERACTIVE: bool = true;

/// Runs one action command and answers it.
async fn act(ctx: ServiceCtx, conn: Connection, owner: Option<OwnedUniqueName>, command: Command) {
    if let Err(err) = command.args::<SessionActionArgs>() {
        return ctx.fail(command, err);
    }
    let result = match (Action::of(command.channel()), owner) {
        (None, _) => Err(format!("{} is not a session action", command.channel())),
        (_, None) => Err("logind is not running".to_owned()),
        (Some(action), Some(owner)) => {
            match timeout(ACTION_TIMEOUT, perform(&conn, &owner, action)).await {
                Ok(result) => result,
                Err(_) => Err("logind did not answer in time".to_owned()),
            }
        }
    };
    ctx.reply(command, &reply(&result));
}

/// The reply for an action: a refusal is a reply with `ok: false`, not a bus error.
fn reply(result: &Result<(), String>) -> SessionActionReply {
    SessionActionReply {
        ok: result.is_ok(),
        error: result.as_ref().err().cloned(),
    }
}

async fn perform(conn: &Connection, owner: &OwnedUniqueName, action: Action) -> Result<(), String> {
    let manager = manager_of(conn, owner).await.map_err(|e| describe(&e))?;
    let result = match action {
        Action::PowerOff => manager.power_off(INTERACTIVE).await,
        Action::Reboot => manager.reboot(INTERACTIVE).await,
        Action::Suspend => manager.suspend(INTERACTIVE).await,
        Action::Hibernate => manager.hibernate(INTERACTIVE).await,
        Action::Logout => {
            let session = own_session(conn, owner, &manager).await?;
            let session = SessionProxy::builder(conn)
                .destination(owner.clone())
                .path(session)
                .cache_properties(CacheProperties::No)
                .build()
                .await
                .map_err(|e| describe(&e))?;
            session.terminate().await
        }
    };
    result.map_err(|err| describe(&err))
}

/// logind's error as `name: message`, which says more than zbus's own text.
fn describe(err: &Error) -> String {
    match err {
        Error::MethodError(name, message, _) => join_error(name.as_str(), message.as_deref()),
        other => other.to_string(),
    }
}

fn join_error(name: &str, message: Option<&str>) -> String {
    match message {
        Some(message) if !message.is_empty() => format!("{name}: {message}"),
        _ => name.to_owned(),
    }
}

/// The login session this process belongs to, in the order the module docs give.
async fn own_session(
    conn: &Connection,
    owner: &OwnedUniqueName,
    manager: &ManagerProxy<'_>,
) -> Result<OwnedObjectPath, String> {
    let uid = std::fs::metadata("/proc/self")
        .map_err(|err| format!("cannot tell which user this is: {err}"))?
        .uid();
    let by_pid = timeout(CALL_TIMEOUT, manager.get_session_by_pid(std::process::id()));
    let mut candidates: Vec<OwnedObjectPath> = Vec::new();
    candidates.extend(by_pid.await.ok().and_then(Result::ok));
    if let Ok(id) = std::env::var("XDG_SESSION_ID") {
        candidates.extend(manager.get_session(id).await.ok());
    }
    if let Some(path) = display_of(conn, owner, manager, uid).await {
        candidates.push(path);
    }
    for path in candidates {
        if session_uid(conn, owner, &path).await == Some(uid) {
            return Ok(path);
        }
    }
    Err("no login session of this user found".to_owned())
}

/// The graphical session of `uid`, even if this process has no session.
async fn display_of(
    conn: &Connection,
    owner: &OwnedUniqueName,
    manager: &ManagerProxy<'_>,
    uid: u32,
) -> Option<OwnedObjectPath> {
    let user = manager.get_user(uid).await.ok()?;
    let user = UserProxy::builder(conn)
        .destination(owner.clone())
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

async fn session_uid(
    conn: &Connection,
    owner: &OwnedUniqueName,
    path: &OwnedObjectPath,
) -> Option<u32> {
    let proxy = SessionProxy::builder(conn)
        .destination(owner.clone())
        .path(path.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    Some(proxy.user().await.ok()?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sleeping(sleeps: u32) -> SessionSleep {
        SessionSleep {
            sleeping: true,
            sleeps,
        }
    }

    #[test]
    fn a_sleep_counts_once_and_resume_keeps_the_count() {
        assert_eq!(after_signal(awake(0), true), Some(sleeping(1)));
        assert_eq!(after_signal(sleeping(1), true), None);
        assert_eq!(after_signal(sleeping(1), false), Some(awake(1)));
        assert_eq!(after_signal(awake(1), false), None);
        assert_eq!(after_signal(awake(1), true), Some(sleeping(2)));
    }

    #[test]
    fn the_count_does_not_overflow() {
        assert_eq!(
            after_signal(awake(u32::MAX), true),
            Some(sleeping(u32::MAX))
        );
    }

    #[test]
    fn grace_is_a_fifth_of_the_delay_logind_allows() {
        let ms = Duration::from_millis;
        // logind's default of 5 s.
        assert_eq!(grace(Some(ms(5000))), ms(1000));
        assert_eq!(grace(None), ms(1000));
        // Clamped to a quarter of a second and a second and a half.
        assert_eq!(grace(Some(ms(1000))), ms(250));
        assert_eq!(grace(Some(ms(60_000))), ms(1500));
        // A tiny maximum still leaves logind room.
        assert_eq!(grace(Some(ms(100))), ms(50));
        assert_eq!(grace(Some(Duration::ZERO)), Duration::ZERO);
    }

    #[test]
    fn grace_is_always_well_below_the_maximum() {
        for max in [0_u64, 50, 100, 500, 1000, 5000, 30_000, 600_000] {
            let max = Duration::from_millis(max);
            assert!(grace(Some(max)) <= max / 2, "{max:?}");
        }
    }

    #[test]
    fn each_command_channel_is_an_action() {
        assert_eq!(Action::of("session.poweroff"), Some(Action::PowerOff));
        assert_eq!(Action::of("session.reboot"), Some(Action::Reboot));
        assert_eq!(Action::of("session.suspend"), Some(Action::Suspend));
        assert_eq!(Action::of("session.hibernate"), Some(Action::Hibernate));
        assert_eq!(Action::of("session.logout"), Some(Action::Logout));
        assert_eq!(Action::of("session.sleep"), None);
    }

    #[test]
    fn replies_carry_the_logind_error() {
        assert_eq!(
            reply(&Ok(())),
            SessionActionReply {
                ok: true,
                error: None
            }
        );
        let denied = reply(&Err("x: y".to_owned()));
        assert!(!denied.ok);
        assert_eq!(denied.error.as_deref(), Some("x: y"));
    }

    #[test]
    fn errors_read_as_name_and_message() {
        let name = "org.freedesktop.DBus.Error.AccessDenied";
        assert_eq!(
            join_error(name, Some("not allowed")),
            format!("{name}: not allowed")
        );
        assert_eq!(join_error(name, Some("")), name);
        assert_eq!(join_error(name, None), name);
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
}
