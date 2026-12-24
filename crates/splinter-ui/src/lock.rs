//! The session lock: `session.lock`, `session.unlock` and `session.state` over
//! `ext_session_lock_v1`, with one lock surface per output (`docs/services.md` → Session lock).
//!
//! # What unlocks
//!
//! One thing: [`App::authenticated`], called with the start time of a conversation that PAM
//! accepted, after the compositor confirmed this lock. The binary calls it from the private channel
//! of `auth::service_reporting`, never because of anything on the bus. [`Rule`] decides, purely, and
//! what it accepts is acted on in the same call. Nothing is kept for later, so `session.unlock` has
//! nothing to check while the session is locked and is always refused.
//!
//! # What must not unlock
//!
//! Everything else, above all the end of this process. The compositor keeps the session locked when
//! the client goes away, as long as it never sent `unlock_and_destroy`. SCTK's `SessionLock` sends
//! only `destroy` when it drops. On a confirmed lock that is a protocol error, and what follows is
//! up to the compositor. So [`Held`] never drops it: every way out of the process, orderly or by
//! panic, looks like a crash to the compositor. Only [`Held::unlock`] and [`Held::destroy`] end the
//! object, and [`Rule`] says which one is due.
//!
//! # Surfaces
//!
//! A lock surface is a [`ShellSurface`] like the others, with its page, crash handling and input.
//! What the protocol forbids or what would leave an output without one is refused: hiding it,
//! `shell.surface.*` commands, and a page that closes itself, which counts as a crash.
//!
//! They are created one roundtrip after the lock was asked for. A refusal comes at once, and Hyprland
//! doesn't create the surfaces of a lock it has refused. The first request on one of those would be a
//! protocol error, which ends the shell.

use std::mem::ManuallyDrop;
use std::time::Instant;

use serde_json::json;
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{
        Connection, QueueHandle,
        globals::GlobalList,
        protocol::{
            wl_callback::{self, WlCallback},
            wl_output::WlOutput,
        },
    },
    session_lock::{
        SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
        SessionLockSurfaceConfigure,
    },
};
use splinter_ipc::broker::{Broker, RequestId};
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::session_lock::{
    SessionLockArgs, SessionLockReply, SessionLockState as State,
};

use crate::app::App;
use crate::popup::Role;
use crate::surface::{ShellSurface, SurfaceSpec};
use crate::wayland::{Queue, register_queued};

const STATE: &str = "session.state";

/// Where the lock is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Unlocked,
    /// Asked for. The compositor hasn't answered.
    Asked,
    /// The compositor confirmed it at `since`.
    Locked {
        since: Instant,
    },
}

/// What `session.lock` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Ask the compositor.
    Lock,
    /// Another command did. Its answer is this one's too.
    Wait,
    /// We hold it.
    Done,
}

/// How the lock object has to be ended after `finished`. The other request would be a protocol
/// error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// It never locked: `destroy`.
    Refused,
    /// It had locked: `unlock_and_destroy`. The compositor has already let go of the object, so
    /// this unlocks nothing that it hadn't.
    Over,
}

/// Decides when the session may unlock. Pure.
#[derive(Debug)]
struct Rule(Phase);

impl Rule {
    fn is_locked(&self) -> bool {
        matches!(self.0, Phase::Locked { .. })
    }

    /// `session.lock`.
    fn ask(&mut self) -> Ask {
        match self.0 {
            Phase::Unlocked => {
                self.0 = Phase::Asked;
                Ask::Lock
            }
            Phase::Asked => Ask::Wait,
            Phase::Locked { .. } => Ask::Done,
        }
    }

    /// The compositor's `locked` event.
    fn confirmed(&mut self, now: Instant) {
        if self.0 == Phase::Asked {
            self.0 = Phase::Locked { since: now };
        }
    }

    /// The compositor's `finished` event.
    fn finished(&mut self) -> Option<End> {
        match std::mem::replace(&mut self.0, Phase::Unlocked) {
            Phase::Unlocked => None,
            Phase::Asked => Some(End::Refused),
            Phase::Locked { .. } => Some(End::Over),
        }
    }

    /// PAM accepted the user in a conversation that began at `began`. After `Ok` the caller unlocks
    /// at once. The rule has then forgotten the lock, so the same proof can't open the next one.
    fn authenticated(&mut self, began: Instant) -> Result<(), &'static str> {
        match self.0 {
            Phase::Unlocked => Err("the session isn't locked"),
            Phase::Asked => Err("the compositor hasn't confirmed the lock yet"),
            Phase::Locked { since } if began <= since => {
                Err("the conversation began before the session was locked")
            }
            Phase::Locked { .. } => {
                self.0 = Phase::Unlocked;
                Ok(())
            }
        }
    }

    /// `session.unlock`. Never unlocks: a success has unlocked before anyone can ask. It is fine
    /// when there is nothing to unlock, so a page may send it after its `auth.result`.
    fn unlock(&self) -> Result<(), &'static str> {
        match self.0 {
            Phase::Unlocked => Ok(()),
            Phase::Asked | Phase::Locked { .. } => Err("not authenticated"),
        }
    }
}

/// The outputs in `present` that have no surface in `covered` yet. No output is left out, not even
/// one without a name.
fn uncovered<K: PartialEq>(present: Vec<K>, covered: &[&K]) -> Vec<K> {
    let mut missing = present;
    missing.retain(|output| !covered.contains(&output));
    missing
}

/// The lock object. Dropping this sends nothing; see the [module docs](self).
struct Held {
    object: ManuallyDrop<SessionLock>,
    /// Which lock of this process it is.
    number: u32,
    /// The compositor had the chance to refuse it, so it can have surfaces.
    settled: bool,
    /// As declared when it locked. A reload meanwhile applies to the next lock.
    spec: SurfaceSpec,
}

impl Held {
    /// `unlock_and_destroy`.
    fn unlock(self) {
        self.object.unlock();
        // Its drop sends `destroy`, which goes nowhere now that the object is gone.
        drop(ManuallyDrop::into_inner(self.object));
    }

    /// `destroy`, for a lock that never was.
    fn destroy(self) {
        drop(ManuallyDrop::into_inner(self.object));
    }
}

#[derive(Debug, Clone, Copy)]
enum Command {
    Lock,
    Unlock,
}

/// The lock's state in the [`App`].
pub(crate) struct Lock {
    manager: SessionLockState,
    /// The `kind = "lock"` surface of the config, for the next lock.
    declared: Option<SurfaceSpec>,
    rule: Rule,
    held: Option<Held>,
    queue: Queue<Command>,
    /// `session.lock` requests that the compositor's answer will answer.
    waiting: Vec<RequestId>,
    /// Those it has answered. They go out after the state.
    answered: Vec<(RequestId, Result<(), String>)>,
    /// What `session.state` last said.
    published: Option<State>,
    /// `unlock_and_destroy` was sent on this connection.
    unlocked: bool,
    /// Locks asked for so far.
    asked: u32,
}

/// The data of the `wl_display.sync` that follows a lock request: the lock's number.
struct Settled(u32);

impl Dispatch2<WlCallback, App> for Settled {
    fn event(
        &self,
        app: &mut App,
        _: &WlCallback,
        _: wl_callback::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        // Gone if it was refused.
        let held = app.lock.held.as_mut();
        if let Some(held) = held.filter(|held| held.number == self.0) {
            held.settled = true;
            app.sync_lock(None);
        }
    }
}

impl Lock {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Self {
        Self {
            manager: SessionLockState::new(globals, qh),
            declared: None,
            rule: Rule(Phase::Unlocked),
            held: None,
            queue: Queue::default(),
            waiting: Vec::new(),
            answered: Vec::new(),
            published: None,
            unlocked: false,
            asked: 0,
        }
    }

    pub fn register(&mut self, broker: &mut Broker) -> Result<(), SchemaError> {
        register_queued(broker, &self.queue, "session.lock", |_: SessionLockArgs| {
            Command::Lock
        })?;
        register_queued(
            broker,
            &self.queue,
            "session.unlock",
            |_: SessionLockArgs| Command::Unlock,
        )?;
        self.publish(broker);
        Ok(())
    }

    /// Whether we hold a lock, or asked for one.
    pub fn is_engaged(&self) -> bool {
        self.held.is_some()
    }

    /// Whether the compositor has to have read everything before the connection closes. It drops
    /// what a client that hung up had still sent, the unlock included.
    pub fn wants_sync(&self) -> bool {
        self.unlocked
    }

    fn publish(&mut self, broker: &mut Broker) -> bool {
        let state = State {
            locked: self.rule.is_locked(),
        };
        if self.published == Some(state) {
            return false;
        }
        if let Err(err) = broker.publish(STATE, json!(state)) {
            tracing::warn!("publishing {STATE}: {err}");
        }
        self.published = Some(state);
        true
    }

    fn answer(&mut self, result: &Result<(), String>) {
        let waiting = self.waiting.drain(..);
        self.answered
            .extend(waiting.map(|request| (request, result.clone())));
    }
}

fn reply(result: Result<(), String>) -> serde_json::Value {
    json!(SessionLockReply {
        ok: result.is_ok(),
        error: result.err(),
    })
}

impl App {
    /// The name of the surface with `kind = "lock"`, or `None` without one, in which case
    /// `session.lock` is refused. Applies to the next lock: a session that is locked stays locked with
    /// the surface it has.
    pub fn set_lock_surface(&mut self, name: Option<String>) {
        self.lock.declared = name.map(SurfaceSpec::lock);
    }

    /// PAM accepted the user the shell runs as, in a conversation that began at `began`. Unlocks the
    /// session, now or not at all: see the [module docs](self).
    ///
    /// Only for a value that came straight from the auth service, in the moment it arrives. This is the
    /// one way to unlock.
    pub fn authenticated(&mut self, began: Instant) {
        if let Err(why) = self.lock.rule.authenticated(began) {
            tracing::info!("an authentication doesn't unlock anything: {why}");
            return;
        }
        let Some(held) = self.lock.held.take() else {
            return;
        };
        held.unlock();
        self.lock.unlocked = true;
        self.remove_lock_surfaces();
        if let Err(err) = self.conn.flush() {
            tracing::warn!("sending the unlock: {err}");
        }
        tracing::info!("session unlocked");
    }

    /// Ask the compositor. [`Settled`] gives it a surface for every output if it hasn't refused by
    /// then: it waits for their first frames before it confirms.
    fn engage(&mut self) -> Result<(), String> {
        let spec = self.lock.declared.clone().ok_or(
            "the shell declares no lock surface (`kind = \"lock\"`), so nothing could unlock the \
             session",
        )?;
        let object = self.lock.manager.lock(&self.qh).map_err(|err| {
            tracing::warn!("ext_session_lock_v1: {err}");
            "the compositor doesn't support ext-session-lock-v1".to_owned()
        })?;
        tracing::info!("locking the session");
        self.lock.asked = self.lock.asked.wrapping_add(1);
        self.lock.held = Some(Held {
            object: ManuallyDrop::new(object),
            number: self.lock.asked,
            settled: false,
            spec,
        });
        self.conn.display().sync(&self.qh, Settled(self.lock.asked));
        Ok(())
    }

    /// While locking or locked, give every output a lock surface, leaving out `gone`, an output
    /// being removed.
    pub(crate) fn sync_lock(&mut self, gone: Option<&WlOutput>) {
        let Some(held) = self.lock.held.as_ref().filter(|held| held.settled) else {
            return;
        };
        let present = self
            .output_state
            .outputs()
            // Announced, but not described yet: `new_output` follows.
            .filter(|output| Some(output) != gone && self.output_state.info(output).is_some())
            .collect();
        let covered: Vec<_> = self
            .surfaces
            .iter()
            .filter(|shown| shown.role().is_lock())
            .filter_map(|shown| shown.output.as_ref())
            .collect();
        let created: Vec<_> = uncovered(present, &covered)
            .into_iter()
            .map(|output| {
                let name = self.output_state.info(&output).and_then(|info| info.name);
                let surface = self.compositor.create_surface(&self.qh);
                let role = held.object.create_lock_surface(surface, &output, &self.qh);
                let spec = held.spec.clone();
                ShellSurface::with_role(self, spec, Some(output), name, Role::Lock(role))
            })
            .collect();
        self.surfaces.extend(created);
    }

    fn remove_lock_surfaces(&mut self) {
        while let Some(index) = self.surfaces.iter().position(|s| s.role().is_lock()) {
            self.remove_surface(index);
        }
    }

    /// Run the queued commands, publish the state and answer. Returns whether it did anything.
    pub(crate) fn run_lock(&mut self, broker: &mut Broker) -> bool {
        let mut ran = false;
        loop {
            let next = self.lock.queue.borrow_mut().pop_front();
            let Some((request, command)) = next else {
                break;
            };
            ran = true;
            let result = match command {
                Command::Unlock => self.lock.rule.unlock().map_err(str::to_owned),
                Command::Lock => match self.lock.rule.ask() {
                    Ask::Done => Ok(()),
                    Ask::Wait => {
                        self.lock.waiting.push(request);
                        continue;
                    }
                    Ask::Lock => match self.engage() {
                        Ok(()) => {
                            self.lock.waiting.push(request);
                            continue;
                        }
                        Err(err) => {
                            // Nothing was asked of the compositor.
                            self.lock.rule.finished();
                            Err(err)
                        }
                    },
                },
            };
            if let Err(why) = &result {
                tracing::warn!("session.{command:?} refused: {why}");
            }
            self.lock.answered.push((request, result));
        }
        // Whoever asked knows the new state before the answer.
        let published = self.lock.publish(broker);
        for (request, result) in self.lock.answered.drain(..) {
            ran = true;
            broker.complete(request, Ok(reply(result)));
        }
        ran | published
    }
}

impl SessionLockHandler for App {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        self.lock.rule.confirmed(Instant::now());
        self.lock.answer(&Ok(()));
        tracing::info!("the compositor confirmed the session lock");
    }

    /// Before `locked` this is a refusal, for example because another client holds the lock.
    /// After it, the compositor has ended the lock by means of its own.
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        let end = self.lock.rule.finished();
        let (Some(end), Some(held)) = (end, self.lock.held.take()) else {
            return;
        };
        match end {
            End::Refused => {
                held.destroy();
                let why = "the compositor refused to lock the session; another client may hold the \
                           lock";
                tracing::warn!("{why}");
                self.lock.answer(&Err(why.to_owned()));
            }
            End::Over => {
                held.unlock();
                self.lock.unlocked = true;
                tracing::warn!("the compositor ended the session lock");
            }
        }
        self.remove_lock_surfaces();
    }

    /// SCTK has acknowledged it. The size is exact: the next frame has to have it.
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _serial: u32,
    ) {
        self.configure_surface(surface.wl_surface(), configure.new_size);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn unlocked() -> Rule {
        Rule(Phase::Unlocked)
    }

    /// A rule the compositor confirmed at the returned time.
    fn locked() -> (Rule, Instant) {
        let mut rule = unlocked();
        assert_eq!(rule.ask(), Ask::Lock);
        let since = Instant::now();
        rule.confirmed(since);
        assert!(rule.is_locked());
        (rule, since)
    }

    #[test]
    fn only_a_conversation_begun_after_the_lock_unlocks() {
        let (mut rule, since) = locked();
        assert!(rule.authenticated(since - SECOND).is_err());
        assert!(rule.authenticated(since).is_err());
        assert!(rule.is_locked());
        assert_eq!(rule.authenticated(since + SECOND), Ok(()));
        assert!(!rule.is_locked());
    }

    #[test]
    fn a_proof_works_once() {
        let (mut rule, since) = locked();
        let began = since + SECOND;
        assert_eq!(rule.authenticated(began), Ok(()));
        assert!(rule.authenticated(began).is_err());
        // Nor does it open the next lock.
        assert_eq!(rule.ask(), Ask::Lock);
        assert!(rule.authenticated(began).is_err());
        rule.confirmed(began + SECOND);
        assert!(rule.authenticated(began).is_err());
        assert!(rule.is_locked());
    }

    #[test]
    fn a_success_without_a_lock_is_not_kept() {
        let mut rule = unlocked();
        let began = Instant::now();
        assert!(rule.authenticated(began).is_err());
        rule.ask();
        assert!(rule.authenticated(began).is_err());
        rule.confirmed(began + SECOND);
        assert!(rule.is_locked());
        assert_eq!(rule.unlock(), Err("not authenticated"));
    }

    #[test]
    fn the_unlock_command_never_unlocks() {
        let (mut rule, since) = locked();
        assert_eq!(rule.unlock(), Err("not authenticated"));
        // A failed attempt changes nothing about that.
        assert!(rule.authenticated(since - SECOND).is_err());
        assert_eq!(rule.unlock(), Err("not authenticated"));
        assert!(rule.is_locked());

        let mut asked = unlocked();
        asked.ask();
        assert_eq!(asked.unlock(), Err("not authenticated"));
        assert_eq!(unlocked().unlock(), Ok(()));
    }

    #[test]
    fn locked_means_confirmed() {
        let mut rule = unlocked();
        rule.ask();
        assert!(!rule.is_locked());
        assert_eq!(rule.ask(), Ask::Wait);
        rule.confirmed(Instant::now());
        assert!(rule.is_locked());
        assert_eq!(rule.ask(), Ask::Done);
        // An event for a lock that is gone.
        let mut rule = unlocked();
        rule.confirmed(Instant::now());
        assert!(!rule.is_locked());
    }

    #[test]
    fn finished_ends_the_object_as_the_protocol_wants() {
        let mut rule = unlocked();
        assert_eq!(rule.finished(), None);
        rule.ask();
        assert_eq!(rule.finished(), Some(End::Refused));
        let (mut rule, _) = locked();
        assert_eq!(rule.finished(), Some(End::Over));
        assert!(!rule.is_locked());
        assert_eq!(rule.ask(), Ask::Lock);
    }

    #[test]
    fn a_second_confirmation_keeps_the_first_time() {
        let (mut rule, since) = locked();
        rule.confirmed(since + 5 * SECOND);
        assert_eq!(rule.authenticated(since + SECOND), Ok(()));
    }

    #[test]
    fn every_output_is_covered_once() {
        assert_eq!(uncovered(vec!["DP-1", "eDP-1"], &[]), ["DP-1", "eDP-1"]);
        // Plugged in while locked.
        assert_eq!(uncovered(vec!["DP-1", "eDP-1"], &[&"eDP-1"]), ["DP-1"]);
        assert!(uncovered(vec!["eDP-1"], &[&"eDP-1"]).is_empty());
        // Unplugged: its surface goes elsewhere, and nothing is made for it.
        assert!(uncovered(vec!["eDP-1"], &[&"eDP-1", &"DP-1"]).is_empty());
        assert!(uncovered(Vec::<&str>::new(), &[]).is_empty());
    }

    #[test]
    fn replies_match_the_schema() {
        for result in [Ok(()), Err("not authenticated".to_owned())] {
            let ok = result.is_ok();
            let reply: SessionLockReply = serde_json::from_value(reply(result)).unwrap();
            assert_eq!((reply.ok, reply.error.is_none()), (ok, ok));
        }
    }
}
