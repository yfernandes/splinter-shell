//! The D-Bus side: the object polkitd calls, and the registration with polkitd.
//!
//! The object checks who calls and cuts what it was sent to size, then hands it to the service's loop in
//! [`super`]. `zbus_polkit` has an agent object too. It isn't used because it doesn't show the sender
//! of a call, and that has to be checked here.
//!
//! # Who may call
//!
//! Only the owner of `org.freedesktop.PolicyKit1` that the agent has registered with. The system bus is
//! usually configured to let nobody else through, but if it isn't, anyone could make the shell ask for
//! a password with a text of their choice.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::future::pending;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_lite::StreamExt;
use splinter_ipc::schema::polkit::PolkitRequest;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout};
use zbus::fdo::{self, DBusProxy, NameOwnerChangedStream};
use zbus::message::Header;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Error as BusError, interface};
use zbus_polkit::policykit1::agent::OBJECT_PATH;
use zbus_polkit::policykit1::{AuthorityProxy, Error, Identity, Subject};
use zbus_systemd::login1::SessionProxy;

use super::helper::is_one_word;
use super::{End, State};
use crate::auth::child::user_name;
use crate::ctx::Watched;
use crate::notifications::server::clip;

const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const LOGIND: &str = "org.freedesktop.login1";
/// The session of whoever asks or, for a process outside of any, its user's graphical one. polkitd
/// finds the agent's session by the same rule and refuses to register it for another, so
/// `XDG_SESSION_ID` would be of no use here.
const OWN_SESSION: &str = "/org/freedesktop/login1/session/auto";

/// How long polkitd and logind get to answer.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// As in zig. polkit's own cookies have about a hundred bytes.
const MAX_COOKIE: usize = 512;
const MAX_ACTION: usize = 256;
const MAX_MESSAGE: usize = 4096;
const MAX_ICON: usize = 256;
const MAX_DETAILS: usize = 64;
const MAX_DETAIL_KEY: usize = 256;
const MAX_DETAIL: usize = 1024;
/// Identities that are shown. The one to authenticate is chosen from all.
const MAX_IDENTITIES: usize = 64;

/// Cancellations kept for requests that haven't arrived.
const MAX_EARLY: usize = 16;

pub(super) type Answer = oneshot::Sender<Result<(), Error>>;

/// A checked request.
pub(super) struct Incoming {
    pub payload: PolkitRequest,
    /// Whose password is asked for.
    pub user: String,
    pub answer: Answer,
    /// The polkitd that sent it. A new one may have taken its place since.
    pub sender: OwnedUniqueName,
}

/// What the object passes to the service.
pub(super) enum Call {
    Begin(Incoming),
    Cancel {
        cookie: String,
        sender: OwnedUniqueName,
    },
}

/// The owner of the authority's name, while the agent is registered with it.
#[derive(Clone, Default)]
pub(super) struct Authority(Arc<Mutex<Option<OwnedUniqueName>>>);

impl Authority {
    fn lock(&self) -> MutexGuard<'_, Option<OwnedUniqueName>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, owner: Option<OwnedUniqueName>) {
        *self.lock() = owner;
    }

    /// Whether the agent is registered with `sender`.
    pub fn is(&self, sender: &OwnedUniqueName) -> bool {
        self.lock().as_ref() == Some(sender)
    }

    /// Returns the caller, if it is polkitd.
    fn check(&self, header: &Header<'_>) -> Result<OwnedUniqueName, Error> {
        if let Some(sender) = header.sender() {
            let sender = OwnedUniqueName::from(sender.to_owned());
            if self.is(&sender) {
                return Ok(sender);
            }
        }
        tracing::warn!("polkit: refused a call that didn't come from polkitd");
        Err(Error::NotAuthorized(
            "only the polkit authority may call this".into(),
        ))
    }
}

/// The served object.
pub(super) struct Agent {
    authority: Authority,
    calls: mpsc::UnboundedSender<Call>,
}

impl Agent {
    pub fn new(authority: Authority, calls: mpsc::UnboundedSender<Call>) -> Self {
        Self { authority, calls }
    }

    fn pass_on(&self, call: Call) -> Result<(), Error> {
        self.calls.send(call).map_err(|_| stopped())
    }
}

fn stopped() -> Error {
    Error::Failed("the agent is not running".into())
}

#[interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    /// Returns when the request is over.
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self,
        #[zbus(header)] header: Header<'_>,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<Identity<'_>>,
    ) -> Result<(), Error> {
        let sender = self.authority.check(&header)?;
        // Goes to the helper as a line of its own.
        if cookie.len() > MAX_COOKIE || !is_one_word(&cookie) {
            return Err(Error::Failed("the cookie is malformed".into()));
        }
        // SAFETY: always succeeds.
        let uids = in_order(&identities, unsafe { libc::getuid() });
        let others = other_identities(&identities);
        // NSS can go over the network.
        let named = tokio::task::spawn_blocking(move || name_identities(&uids, others)).await;
        let (user, identities) = named
            .ok()
            .flatten()
            .ok_or_else(|| Error::Failed("no user that could be authenticated".into()))?;
        let payload = PolkitRequest {
            request_id: cookie,
            action_id: clip(action_id, MAX_ACTION),
            message: clip(message, MAX_MESSAGE),
            icon_name: Some(clip(icon_name, MAX_ICON)).filter(|name| !name.is_empty()),
            identities,
            details: details
                .into_iter()
                .take(MAX_DETAILS)
                .map(|(key, value)| (clip(key, MAX_DETAIL_KEY), clip(value, MAX_DETAIL)))
                .collect(),
        };
        let (answer, answered) = oneshot::channel();
        self.pass_on(Call::Begin(Incoming {
            payload,
            user,
            answer,
            sender,
        }))?;
        answered.await.unwrap_or_else(|_| Err(stopped()))
    }

    fn cancel_authentication(
        &self,
        #[zbus(header)] header: Header<'_>,
        cookie: String,
    ) -> Result<(), Error> {
        let sender = self.authority.check(&header)?;
        if cookie.len() > MAX_COOKIE {
            return Err(Error::Failed("the cookie is malformed".into()));
        }
        self.pass_on(Call::Cancel { cookie, sender })
    }
}

/// The users among `identities`, the one to authenticate first: the current user if they may
/// approve, otherwise the first in polkit's order, which can be root.
///
/// The helper authenticates only users. polkitd resolves groups to their members before it asks.
fn in_order(identities: &[Identity<'_>], current: u32) -> Vec<u32> {
    let mut uids: Vec<u32> = identities.iter().filter_map(Identity::uid).collect();
    if let Some(at) = uids.iter().position(|uid| *uid == current) {
        uids[..=at].rotate_right(1);
    }
    uids.truncate(MAX_IDENTITIES);
    uids
}

/// Everything that isn't a user, as polkit writes it. Groups keep their number.
fn other_identities(identities: &[Identity<'_>]) -> Vec<String> {
    let named = identities.iter().filter_map(|identity| {
        if identity.uid().is_some() {
            return None;
        }
        let kind = identity.kind();
        let name = identity.gid().map(|gid| gid.to_string());
        let name = name.or_else(|| identity.netgroup().map(str::to_owned))?;
        Some(clip(format!("{kind}:{name}"), MAX_ACTION))
    });
    named.take(MAX_IDENTITIES).collect()
}

/// The name of the first user, and all identities as polkit writes them. May block. `None` if the
/// first has no name: another one must not silently take their place.
fn name_identities(uids: &[u32], others: Vec<String>) -> Option<(String, Vec<String>)> {
    let name = |uid: u32| user_name(uid).and_then(|name| name.into_string().ok());
    let user = name(*uids.first()?)?;
    let mut all = vec![format!("unix-user:{user}")];
    all.extend(uids[1..].iter().map(|uid| match name(*uid) {
        Some(name) => format!("unix-user:{name}"),
        None => format!("unix-user:{uid}"),
    }));
    all.extend(others);
    all.truncate(MAX_IDENTITIES);
    Some((user, all))
}

/// Cancellations that overtook their request: zbus handles every call in a task of its own, and
/// looking up names takes a moment.
#[derive(Default)]
pub(super) struct Early(VecDeque<String>);

impl Early {
    pub fn keep(&mut self, cookie: String) {
        if self.0.len() == MAX_EARLY {
            self.0.pop_front();
        }
        self.0.push_back(cookie);
    }

    pub fn take(&mut self, cookie: &str) -> bool {
        let at = self.0.iter().position(|early| early == cookie);
        at.is_some_and(|at| self.0.remove(at).is_some())
    }
}

/// A registration that polkitd accepted.
pub(super) struct Registration {
    owner: OwnedUniqueName,
    session: String,
}

/// Keeps the agent registered while somebody watches [`NEEDED`](super::NEEDED). Returns only when
/// the bus connection fails.
///
/// It tries when the first subscriber comes, when polkitd or logind appears, and whenever polkitd sends
/// `Changed`, which it does when an agent goes away. There is no timer for it.
pub(super) async fn follow(
    conn: &Connection,
    state: &State,
    mut watched: Watched,
) -> zbus::Result<Infallible> {
    let dbus = DBusProxy::new(conn).await?;
    let mut owners = dbus
        .receive_name_owner_changed_with_args(&[(0, AUTHORITY)])
        .await?;
    while !watched.catch_up() {
        next_watched(&mut watched).await;
    }
    // polkitd is started on demand on some systems, and that would be with the first request, too
    // late for it. Fails where polkit isn't installed.
    if let Err(err) = dbus.start_service_by_name(AUTHORITY.try_into()?, 0).await {
        tracing::debug!("polkitd could not be started: {err}");
    }
    let mut owner = owner_of(&dbus).await?;
    loop {
        let Some(current) = owner else {
            tracing::info!("polkitd is not running; waiting for it");
            owner = loop {
                tokio::select! {
                    next = next_owner(&mut owners) => break next?,
                    _ = next_watched(&mut watched) => {}
                }
            };
            continue;
        };
        owner = tokio::select! {
            next = next_owner(&mut owners) => next?,
            Err(err) = serve(conn, &current, state, &mut watched) => return Err(err),
        };
        // The old one took the registration and its requests with it.
        state.authority.set(None);
        state.registration.take();
        state.end_all(End::AuthorityGone);
    }
}

/// Registers with this `owner`, and again when it was refused and something changed.
async fn serve(
    conn: &Connection,
    owner: &OwnedUniqueName,
    state: &State,
    watched: &mut Watched,
) -> zbus::Result<Infallible> {
    let authority = authority_of(conn, owner).await?;
    let mut changes = authority.receive_changed().await?;
    let dbus = DBusProxy::new(conn).await?;
    let mut logins = dbus
        .receive_name_owner_changed_with_args(&[(0, LOGIND)])
        .await?;
    // The last refusal, so that each is logged once.
    let mut refused = String::new();
    // When the last subscriber left with a request open.
    let mut leave_at: Option<Instant> = None;
    loop {
        if watched.now() {
            leave_at = None;
            if state.registration.borrow().is_none() {
                match register(conn, owner, &authority, state).await? {
                    Ok(()) => refused.clear(),
                    Err(reason) if reason != refused => {
                        tracing::warn!(
                            "not the polkit agent, trying again when polkit reports a change: {reason}"
                        );
                        refused = reason;
                    }
                    Err(_) => {}
                }
            }
        } else if state.registration.borrow().is_some() && leave_at.is_none() {
            let wait = if state.is_idle() {
                Duration::ZERO
            } else {
                state.options.reload
            };
            leave_at = Some(Instant::now() + wait);
        }
        tokio::select! {
            change = changes.next() => if change.is_none() {
                return Err(BusError::Failure("the bus stopped sending signals".into()));
            },
            // Without logind there is no session to register for.
            login = next_owner(&mut logins) => {
                login?;
            }
            again = next_watched(watched) => if again {
                state.show_again();
            },
            () = at(leave_at) => {
                leave_at = None;
                state.end_all(End::Unwatched);
                unregister(conn, state).await;
            }
        }
    }
}

async fn at(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}

/// Never returns once the service is asked to stop: its loop ends by itself then.
async fn next_watched(watched: &mut Watched) -> bool {
    match watched.changed().await {
        Ok(now) => now,
        Err(_) => pending().await,
    }
}

async fn authority_of(
    conn: &Connection,
    owner: &OwnedUniqueName,
) -> zbus::Result<AuthorityProxy<'static>> {
    AuthorityProxy::builder(conn)
        .destination(owner.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// Tries once. The inner error is a refusal, the outer one a broken connection.
async fn register(
    conn: &Connection,
    owner: &OwnedUniqueName,
    authority: &AuthorityProxy<'_>,
    state: &State,
) -> zbus::Result<Result<(), String>> {
    let session = match timeout(CALL_TIMEOUT, own_session(conn)).await {
        Ok(Ok(session)) => session,
        Ok(Err(err)) => return Ok(Err(format!("no login session found: {err}"))),
        Err(_) => return Ok(Err("logind did not answer in time".to_owned())),
    };
    let subject = Subject::new_for_unix_session(session.as_str());
    let locale = locale(|name| std::env::var(name).ok());
    // Before the call, because a request may come right behind its answer.
    state.authority.set(Some(owner.clone()));
    let call = authority.register_authentication_agent(&subject, &locale, OBJECT_PATH);
    let result = timeout(CALL_TIMEOUT, call).await;
    if let Ok(Ok(())) = result {
        tracing::info!("registered as the polkit agent of session {session}");
        *state.registration.borrow_mut() = Some(Registration {
            owner: owner.clone(),
            session,
        });
        return Ok(Ok(()));
    }
    state.authority.set(None);
    match result {
        Ok(Err(BusError::MethodError(name, message, _))) => {
            let message = message.as_deref().unwrap_or_default();
            Ok(Err(format!("{name}: {message}")))
        }
        Ok(Err(err)) => Err(err),
        _ => {
            // It may still go through.
            *state.registration.borrow_mut() = Some(Registration {
                owner: owner.clone(),
                session,
            });
            unregister(conn, state).await;
            Ok(Err("polkitd did not answer in time".to_owned()))
        }
    }
}

/// Gives the registration back, if there is one. polkitd also drops it when the connection closes.
pub(super) async fn unregister(conn: &Connection, state: &State) {
    let Some(registration) = state.registration.take() else {
        return;
    };
    state.authority.set(None);
    let gone = async {
        let authority = authority_of(conn, &registration.owner).await?;
        let subject = Subject::new_for_unix_session(registration.session.as_str());
        let call = authority.unregister_authentication_agent(&subject, OBJECT_PATH);
        call.await
    };
    match timeout(CALL_TIMEOUT, gone).await {
        Ok(Ok(())) => tracing::info!("no longer the polkit agent"),
        Ok(Err(err)) => tracing::warn!("unregistering the polkit agent: {err}"),
        Err(_) => tracing::warn!("unregistering the polkit agent: polkitd did not answer in time"),
    }
}

async fn own_session(conn: &Connection) -> zbus::Result<String> {
    let session = SessionProxy::builder(conn)
        .destination(LOGIND)
        .path(OWN_SESSION)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    session.id().await
}

/// The language polkitd translates its messages to, found like libpolkit-agent does.
fn locale(var: impl Fn(&str) -> Option<String>) -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| {
            let value = var(name)?;
            (!value.is_empty()).then_some(value)
        });
    set.unwrap_or_else(|| "en_US.UTF-8".to_owned())
}

async fn owner_of(dbus: &DBusProxy<'_>) -> zbus::Result<Option<OwnedUniqueName>> {
    match dbus.get_name_owner(AUTHORITY.try_into()?).await {
        Ok(owner) => Ok(Some(owner)),
        Err(fdo::Error::NameHasNoOwner(_)) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

async fn next_owner(changes: &mut NameOwnerChangedStream) -> zbus::Result<Option<OwnedUniqueName>> {
    let Some(signal) = changes.next().await else {
        return Err(BusError::Failure("the bus stopped sending signals".into()));
    };
    let args = signal.args()?;
    let owner = args.new_owner.as_ref();
    Ok(owner.map(|owner| OwnedUniqueName::from(owner.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(uids: &[u32]) -> Vec<Identity<'static>> {
        uids.iter()
            .map(|uid| Identity::new_for_unix_user(*uid))
            .collect()
    }

    #[test]
    fn the_current_user_is_asked_if_they_may_approve() {
        assert_eq!(in_order(&users(&[0, 1001, 1000]), 1000), [1000, 0, 1001]);
        assert_eq!(in_order(&users(&[1000, 0]), 1000), [1000, 0]);
    }

    #[test]
    fn otherwise_the_first_user_is_asked() {
        assert_eq!(in_order(&users(&[0, 1001]), 1000), [0, 1001]);
        let mut mixed = vec![Identity::new_for_unix_group(10)];
        mixed.extend(users(&[1001, 0]));
        assert_eq!(in_order(&mixed, 1000), [1001, 0]);
        assert!(in_order(&mixed[..1], 1000).is_empty());
    }

    #[test]
    fn a_current_user_far_down_a_long_list_is_still_found() {
        let uids: Vec<u32> = (2000..2100).chain([1000]).collect();
        let order = in_order(&users(&uids), 1000);
        assert_eq!(order[..2], [1000, 2000]);
        assert_eq!(order.len(), MAX_IDENTITIES);
    }

    #[test]
    fn identities_read_as_polkit_writes_them_with_the_asked_one_first() {
        let identities = [
            Identity::new_for_unix_group(10),
            Identity::new_for_unix_netgroup("admins"),
        ];
        let others = other_identities(&identities);
        assert_eq!(others, ["unix-group:10", "unix-netgroup:admins"]);
        let (user, all) = name_identities(&[0, u32::MAX - 7], others).unwrap();
        assert_eq!(user, "root");
        assert_eq!(all[0], "unix-user:root");
        assert_eq!(all[1], format!("unix-user:{}", u32::MAX - 7));
        assert_eq!(all[2..], ["unix-group:10", "unix-netgroup:admins"]);
    }

    #[test]
    fn nobody_steps_in_for_a_user_without_a_name() {
        assert_eq!(name_identities(&[u32::MAX - 7, 0], Vec::new()), None);
        assert_eq!(name_identities(&[], vec!["unix-group:10".into()]), None);
    }

    #[test]
    fn the_locale_is_the_first_that_is_set() {
        let with = |set: &'static [(&str, &str)]| {
            locale(|name| {
                let found = set.iter().find(|(key, _)| *key == name);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        assert_eq!(with(&[("LANG", "a"), ("LC_ALL", "b")]), "b");
        assert_eq!(with(&[("LANG", "a"), ("LC_ALL", "")]), "a");
        assert_eq!(with(&[]), "en_US.UTF-8");
    }

    #[test]
    fn early_cancellations_are_few_and_count_once() {
        let mut early = Early::default();
        for n in 0..=MAX_EARLY {
            early.keep(n.to_string());
        }
        assert!(!early.take("0"));
        assert!(early.take("1"));
        assert!(!early.take("1"));
    }
}
