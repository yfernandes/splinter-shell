//! Polkit authentication agent: asks the user for a password when a program wants an authorization.
//!
//! Spec: `docs/services.md`. Four parts: the D-Bus object and the registration ([`agent`]), polkit's
//! helper program ([`helper`]), the state machine ([`reducer`]), and this file, which connects them to
//! the bus.
//!
//! # A request
//!
//! 1. polkitd calls `BeginAuthentication`. The service publishes `polkit.request`. `identities[0]` is
//!    whose password will be asked: the current user if they may approve, otherwise the first user
//!    polkit names, which can be root.
//! 2. When no other request is running, the service starts polkit's helper. Its questions arrive on
//!    `polkit.prompt` and want a `polkit.respond`; `polkit.info` and `polkit.error` are only to be
//!    shown.
//! 3. The request ends in exactly one `polkit.completed`, and polkitd's call returns: without an error
//!    after a success, with `Cancelled` if somebody gave up, and with `Failed` for a wrong password
//!    or a broken helper.
//!
//! `ok: true` means that the helper wrote its success line, never an exit code or a closed connection.
//! It is for showing only: the helper runs as root and reports to polkitd itself, and polkitd
//! decides by that report. A request is one attempt. After a wrong password the program has to
//! ask again.
//!
//! An empty answer to a hidden prompt is refused and the prompt stays open, as in [`crate::auth`]: PAM
//! would count it as a wrong password.
//!
//! # When the shell is the agent
//!
//! Only while somebody subscribes to a `polkit.*` channel. An agent without a dialog would be worse than
//! none: polkitd would send it every request of the session and wait for ever. So a shell without a
//! dialog leaves the place to another agent. (`ctl sub 'polkit.*'` counts as a subscriber, too.)
//!
//! polkitd takes one agent per session. If there is another, that is logged once and the shell tries
//! again when polkitd reports a change. See [`agent::follow`].
//!
//! # A page that reloads
//!
//! `polkit.request` is not cached, so a reloaded page would know nothing of an open dialog. When the
//! channels are watched again after nobody did, the service publishes every open `polkit.request` again,
//! and the open `polkit.prompt`. **A page must take a `request_id` it already knows as the same request.**
//! If nobody comes back within ten seconds, all requests are cancelled.
//!
//! The service doesn't notice a page that reloads while another one stays subscribed. For
//! that, and for a dialog nobody looks at, a request in which nothing happens for five minutes is
//! cancelled. polkitd itself has no time limit; it cancels when the program that asked goes away.
//!
//! # Ending early
//!
//! Whoever ends a request, `polkit.completed` comes at once and the helper is dealt with afterwards.
//! If it was given an answer, it gets up to ten seconds to finish, so that a wrong password
//! counts for `pam_faillock` even if the request is cancelled right after. Otherwise it is
//! ended at once. What PAM records then depends on how it was started: see [`helper`]. **With the
//! socket, a cancelled dialog can count as a failed attempt.**
//!
//! # Secrets
//!
//! The answer is a password, with the same copies and the same limits as in [`crate::auth`]. The cookie, which
//! is the `request_id`, is no password, but whoever knows it can answer the request, so it isn't
//! logged either.
//!
//! # Testing without touching an account
//!
//! `/etc/pam.d/polkit-1` checks the user's real password and counts failures. The paths of the real
//! helper and the system bus don't exist in this crate's tests. They bring their own bus,
//! authority and helper, and without those nothing is started.

mod agent;
mod helper;
pub mod reducer;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use splinter_ipc::schema::polkit::{
    PolkitCancelArgs, PolkitCompleted, PolkitMessage, PolkitPrompt, PolkitRequest,
    PolkitRespondArgs, PolkitRespondReply,
};
use splinter_ipc::schema::shell::OkReply;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};
use zbus::Connection;
use zbus_polkit::policykit1::Error;
use zbus_polkit::policykit1::agent::OBJECT_PATH;

use crate::auth::proto::Secret;
use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use agent::{Agent, Answer, Authority, Call, Early, Incoming, Registration};
use helper::{Launcher, Line, Lost, answer_error};
use reducer::{ArriveError, Effect, Input, MAX_REQUESTS, Reducer, RequestId};

const REQUEST: &str = "polkit.request";
const PROMPT: &str = "polkit.prompt";
const INFO: &str = "polkit.info";
const ERROR: &str = "polkit.error";
const COMPLETED: &str = "polkit.completed";
const RESPOND: &str = "polkit.respond";
const CANCEL: &str = "polkit.cancel";

/// Helpers that may exist at once, including those that finish after their request ended.
const MAX_HELPERS: usize = 2 * MAX_REQUESTS;

/// How long helpers get to finish with an answer when the service stops. Services have a second in
/// all.
const STOP_GRACE: Duration = Duration::from_millis(700);

/// Settings that only tests change.
#[derive(Debug, Clone)]
struct Options {
    launcher: Launcher,
    /// Without one, tests don't connect at all.
    #[cfg(test)]
    bus: Option<String>,
    /// How long nothing may happen in a running request.
    idle: Duration,
    /// How long a helper may go on after its request ended, if it was given an answer.
    linger: Duration,
    /// How long open requests wait for a page to come back.
    reload: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            launcher: Launcher::default(),
            #[cfg(test)]
            bus: None,
            idle: Duration::from_secs(5 * 60),
            // Longer than the delay after a wrong password, usually two or three seconds.
            linger: Duration::from_secs(10),
            reload: Duration::from_secs(10),
        }
    }
}

impl Options {
    #[cfg(not(test))]
    async fn connect(&self) -> zbus::Result<Connection> {
        Connection::system().await
    }

    #[cfg(test)]
    async fn connect(&self) -> zbus::Result<Connection> {
        let none = || zbus::Error::Failure("tests must bring their own bus".into());
        let address = self.bus.as_deref().ok_or_else(none)?;
        zbus::connection::Builder::address(address).build().await
    }
}

/// Declares the service: five ephemeral channels and two commands.
pub fn service() -> Service {
    declare(Options::default())
}

fn declare(options: Options) -> Service {
    Service::new("polkit", move |ctx, commands| {
        run(ctx, commands, options.clone())
    })
    .ephemeral(REQUEST)
    .ephemeral(PROMPT)
    .ephemeral(INFO)
    .ephemeral(ERROR)
    .ephemeral(COMPLETED)
    .command(RESPOND)
    .command(CANCEL)
    // Only a lost system bus ends the run; a missing polkitd is handled inside.
    .restart(Backoff::default())
}

/// Why a request ends other than by the helper's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    ByUser,
    ByAuthority,
    AuthorityGone,
    Unwatched,
    TimedOut,
    HelperLost,
    Stopping,
}

impl End {
    fn input(self, id: RequestId) -> Input {
        match self {
            Self::ByUser | Self::TimedOut | Self::Unwatched => Input::UserCancelled(id),
            Self::ByAuthority | Self::AuthorityGone | Self::Stopping => Input::DaemonCancelled(id),
            Self::HelperLost => Input::SessionFailed(id),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::ByUser => "cancelled by the user",
            Self::ByAuthority => "cancelled by polkit",
            Self::AuthorityGone => "polkitd went away",
            Self::Unwatched => "nobody shows the request",
            Self::TimedOut => "timed out",
            Self::HelperLost => "polkit's helper failed",
            Self::Stopping => "the shell is stopping",
        }
    }

    /// polkitd tells the program that asked whether the dialog was dismissed or failed.
    fn error(self) -> Error {
        match self {
            Self::HelperLost => Error::Failed(self.as_str().into()),
            _ => Error::Cancelled(self.as_str().into()),
        }
    }
}

/// An unfinished request.
struct Open {
    id: RequestId,
    payload: PolkitRequest,
    user: String,
    answer: Answer,
}

/// The one request whose helper runs.
struct Running {
    /// Different for every helper. A cookie may come back after its request ended, and what the
    /// old helper still says must not reach the new request.
    generation: u64,
    id: RequestId,
    /// To the task that owns the helper. Dropping it tells the task that the request is over.
    answers: UnboundedSender<Secret>,
    prompt: Option<PolkitPrompt>,
}

/// A helper to start.
struct Start {
    generation: u64,
    user: String,
    cookie: String,
    answers: UnboundedReceiver<Secret>,
}

struct State {
    ctx: ServiceCtx,
    options: Options,
    authority: Authority,
    registration: RefCell<Option<Registration>>,
    reducer: RefCell<Reducer>,
    /// In the order they arrived.
    open: RefCell<Vec<Open>>,
    running: RefCell<Option<Running>>,
    generations: Cell<u64>,
    prompts: Cell<u32>,
    /// To the service's loop, which owns the tasks.
    starts: UnboundedSender<Start>,
    early: RefCell<Early>,
}

impl State {
    fn is_idle(&self) -> bool {
        self.open.borrow().is_empty()
    }

    fn arrive(&self, incoming: Incoming) {
        let Incoming {
            payload,
            user,
            answer,
        } = incoming;
        if self.early.borrow_mut().take(&payload.request_id) {
            let _ = answer.send(Err(End::ByAuthority.error()));
            return;
        }
        // The agent gave up its place while the names were looked up.
        if !self.authority.is_known() {
            let _ = answer.send(Err(End::AuthorityGone.error()));
            return;
        }
        let id = RequestId::new(payload.request_id.as_str());
        let arrived = self.reducer.borrow_mut().arrive(id.clone());
        let effects = match arrived {
            Ok(effects) => effects,
            Err(err) => {
                let reason = match err {
                    ArriveError::Duplicate => "this request is already open",
                    ArriveError::QueueFull => "too many requests are open",
                };
                tracing::warn!("a polkit request was refused: {reason}");
                let _ = answer.send(Err(Error::Failed(reason.into())));
                return;
            }
        };
        tracing::info!("polkit request for {:?}", payload.action_id);
        self.open.borrow_mut().push(Open {
            id,
            payload,
            user,
            answer,
        });
        self.carry_out(effects, &Ok(()));
    }

    /// Ends one request. `false` if there is no such request.
    fn end(&self, id: RequestId, why: End) -> bool {
        let effects = self.reducer.borrow_mut().apply(why.input(id));
        let known = !effects.is_empty();
        self.carry_out(effects, &Err(why));
        known
    }

    fn end_all(&self, why: End) {
        // The last first, so that ending one doesn't start the next.
        let ids: Vec<_> = self.open.borrow().iter().map(|o| o.id.clone()).collect();
        for id in ids.into_iter().rev() {
            self.end(id, why);
        }
    }

    /// Carries out what the state machine wants, in its order. `end` says how the request that is
    /// completed ended, if any is.
    fn carry_out(&self, effects: Vec<Effect>, end: &Result<(), End>) {
        for effect in effects {
            match effect {
                Effect::PublishRequest(id) => {
                    if let Some(open) = self.open.borrow().iter().find(|open| open.id == id) {
                        self.ctx.publish(REQUEST, &open.payload);
                    }
                }
                Effect::StartSession(id) => self.start(id),
                Effect::PublishPrompt { id, .. } => {
                    if let Some(running) = &*self.running.borrow()
                        && running.id == id
                        && let Some(prompt) = &running.prompt
                    {
                        self.ctx.publish(PROMPT, prompt);
                    }
                }
                // `respond` has the answer and sends it.
                Effect::ForwardResponse(_) => {}
                Effect::CancelSession(id) => self.forget_helper(&id),
                Effect::Completed { id, ok } => self.complete(&id, ok, end),
            }
        }
    }

    fn start(&self, id: RequestId) {
        let generation = self.generations.get() + 1;
        self.generations.set(generation);
        let open = self.open.borrow();
        let Some(request) = open.iter().find(|open| open.id == id) else {
            return;
        };
        let (answers, receiver) = unbounded_channel();
        // Fails only when the service is ending, and then every request is ended.
        let _ = self.starts.send(Start {
            generation,
            user: request.user.clone(),
            cookie: request.payload.request_id.clone(),
            answers: receiver,
        });
        *self.running.borrow_mut() = Some(Running {
            generation,
            id,
            answers,
            prompt: None,
        });
    }

    /// Lets go of the helper of `id`, if one runs.
    fn forget_helper(&self, id: &RequestId) {
        self.running
            .borrow_mut()
            .take_if(|running| running.id == *id);
    }

    fn complete(&self, id: &RequestId, ok: bool, end: &Result<(), End>) {
        self.forget_helper(id);
        let mut open = self.open.borrow_mut();
        let Some(at) = open.iter().position(|open| open.id == *id) else {
            return;
        };
        let request = open.remove(at);
        let (answer, how) = match end {
            _ if ok => (Ok(()), "authenticated"),
            Ok(()) => {
                let reason = "authentication failed";
                (Err(Error::Failed(reason.into())), reason)
            }
            Err(why) => (Err(why.error()), why.as_str()),
        };
        tracing::info!(
            "polkit request for {:?} ended: {how}",
            request.payload.action_id
        );
        // Fails when polkitd is gone.
        let _ = request.answer.send(answer);
        self.ctx.publish(
            COMPLETED,
            &PolkitCompleted {
                request_id: request.payload.request_id,
                ok,
            },
        );
    }

    /// For a page that has just subscribed.
    fn show_again(&self) {
        for open in &*self.open.borrow() {
            self.ctx.publish(REQUEST, &open.payload);
        }
        if let Some(Running {
            prompt: Some(prompt),
            ..
        }) = &*self.running.borrow()
        {
            self.ctx.publish(PROMPT, prompt);
        }
    }

    /// The running request, if `generation` is its helper's.
    fn request_of(&self, generation: u64) -> Option<RequestId> {
        let running = self.running.borrow();
        let running = running.as_ref()?;
        (running.generation == generation).then(|| running.id.clone())
    }

    /// Takes a line of a helper.
    fn on_line(&self, generation: u64, line: Line) {
        let Some(id) = self.request_of(generation) else {
            return;
        };
        let note = |message| PolkitMessage {
            request_id: id.as_str().to_owned(),
            message,
        };
        match line {
            Line::Info(text) => self.ctx.publish(INFO, &note(text)),
            Line::Error(text) => self.ctx.publish(ERROR, &note(text)),
            Line::Prompt { echo, text } => {
                let prompt_id = self.next_prompt(&id, echo, text);
                let input = Input::Prompt { id, prompt_id };
                let effects = self.reducer.borrow_mut().apply(input);
                self.carry_out(effects, &Ok(()));
            }
            Line::Verdict(gained) => {
                let input = Input::SessionCompleted { id, gained };
                let effects = self.reducer.borrow_mut().apply(input);
                self.carry_out(effects, &Ok(()));
            }
        }
    }

    /// Notes the question of the running request and numbers it. The numbers are different for
    /// every prompt of the service, so that a late answer never fits a question of another request with
    /// the same cookie.
    fn next_prompt(&self, id: &RequestId, echo: bool, message: String) -> u32 {
        let prompt_id = self.prompts.get();
        self.prompts.set(prompt_id.wrapping_add(1));
        if let Some(running) = &mut *self.running.borrow_mut() {
            running.prompt = Some(PolkitPrompt {
                request_id: id.as_str().to_owned(),
                prompt_id,
                echo,
                message,
            });
        }
        prompt_id
    }

    /// Ends the request of a helper that is gone or takes too long. Does nothing if it is over.
    fn on_lost(&self, generation: u64, why: End) {
        if let Some(id) = self.request_of(generation) {
            self.end(id, why);
        }
    }

    /// Passes an answer on, if it is for the open prompt.
    fn respond(&self, mut args: PolkitRespondArgs) -> Result<(), &'static str> {
        // Taken out of `args`, not copied, and wiped by `Secret` from here on.
        let text = args.response.take().unwrap_or_default();
        let text = Secret::from_string(text).map_err(|err| err.as_str())?;
        // Checked here because the state machine takes an answer only once.
        if let Some(reason) = answer_error(&text) {
            return Err(reason);
        }
        let id = RequestId::new(args.request_id.as_str());
        let hidden = self.running.borrow().as_ref().is_some_and(|running| {
            let prompt = running.prompt.as_ref();
            running.id == id && prompt.is_some_and(|prompt| !prompt.echo)
        });
        if hidden && text.is_empty() {
            return Err("empty response");
        }
        let accepted = self.reducer.borrow_mut().respond(&id, args.prompt_id);
        accepted.map_err(|err| err.message())?;
        if let Some(running) = &mut *self.running.borrow_mut() {
            running.prompt = None;
            // If the task is gone, it has reported the end of the request.
            let _ = running.answers.send(text);
        }
        Ok(())
    }
}

async fn run(ctx: ServiceCtx, mut commands: Commands, options: Options) -> ServiceResult {
    let conn = options.connect().await?;
    let watched = ctx.follow_watched();
    let authority = Authority::default();
    let (to_calls, mut calls) = unbounded_channel();
    let (to_starts, mut starts) = unbounded_channel();
    conn.object_server()
        .at(OBJECT_PATH, Agent::new(authority.clone(), to_calls))
        .await?;
    let state = Rc::new(State {
        ctx,
        options,
        authority,
        registration: RefCell::default(),
        reducer: RefCell::default(),
        open: RefCell::default(),
        running: RefCell::default(),
        generations: Cell::default(),
        prompts: Cell::default(),
        starts: to_starts,
        early: RefCell::default(),
    });
    // One task per helper. They end with this function, and that ends the helpers.
    let mut helpers = JoinSet::new();
    let mut generations = HashMap::new();
    let result = {
        let mut follower = pin!(agent::follow(&conn, &state, watched));
        loop {
            tokio::select! {
                Err(err) = &mut follower => break Err(err.into()),
                command = commands.recv() => match command {
                    Some(command) if command.channel() == RESPOND => respond(&state, command),
                    Some(command) => cancel(&state, command),
                    None => break Ok(()),
                },
                Some(call) = calls.recv() => match call {
                    Call::Begin(incoming) => state.arrive(incoming),
                    Call::Cancel(cookie) => {
                        if !state.end(RequestId::new(cookie.as_str()), End::ByAuthority) {
                            state.early.borrow_mut().keep(cookie);
                        }
                    }
                },
                Some(start) = starts.recv() => {
                    let generation = start.generation;
                    if helpers.len() >= MAX_HELPERS {
                        tracing::warn!("too many polkit helpers are still running");
                        state.on_lost(generation, End::HelperLost);
                    } else {
                        let task = helpers.spawn_local(attend(Rc::clone(&state), start));
                        generations.insert(task.id(), generation);
                    }
                }
                Some(done) = helpers.join_next_with_id(), if !helpers.is_empty() => {
                    let task = match done {
                        Ok((task, ())) => task,
                        Err(err) => {
                            tracing::error!("a polkit request's task failed: {err}");
                            err.id()
                        }
                    };
                    if let Some(generation) = generations.remove(&task) {
                        // Finds a request only if the task failed.
                        state.on_lost(generation, End::HelperLost);
                    }
                }
            }
        }
    };
    state.end_all(End::Stopping);
    // The helpers that were given an answer get to record it.
    let _ = timeout(STOP_GRACE, async {
        tokio::join!(agent::unregister(&conn, &state), async {
            while helpers.join_next().await.is_some() {}
        })
    })
    .await;
    result
}

fn respond(state: &State, command: Command) {
    let result = match command.args::<PolkitRespondArgs>() {
        Ok(args) => state.respond(args),
        Err(err) => return state.ctx.fail(command, err),
    };
    state.ctx.reply(
        command,
        &PolkitRespondReply {
            ok: result.is_ok(),
            error: result.err().map(str::to_owned),
        },
    );
}

/// `ok` is false when there is no such request, as in zig.
fn cancel(state: &State, command: Command) {
    let id = match command.args::<PolkitCancelArgs>() {
        Ok(args) => RequestId::new(args.request_id),
        Err(err) => return state.ctx.fail(command, err),
    };
    let ok = state.end(id, End::ByUser);
    state.ctx.reply(command, &OkReply { ok });
}

/// Owns one helper from its start to its end.
async fn attend(state: Rc<State>, start: Start) {
    let Start {
        generation,
        user,
        cookie,
        mut answers,
    } = start;
    // Cancelled before its turn came. Starting the helper could count as an attempt.
    if answers.is_closed() {
        return;
    }
    let mut helper = match state.options.launcher.start(&user, &cookie).await {
        Ok(helper) => helper,
        Err(err) => {
            tracing::warn!("polkit's helper could not be started: {err}");
            return state.on_lost(generation, End::HelperLost);
        }
    };
    // Whether PAM was given an answer, or is done.
    let mut engaged = false;
    let mut deadline = Instant::now() + state.options.idle;
    loop {
        tokio::select! {
            // An answer that was accepted goes out even if the request ended right after.
            biased;
            answer = answers.recv() => match answer {
                Some(answer) => {
                    engaged = true;
                    if helper.answer(answer).await.is_err() {
                        state.on_lost(generation, End::HelperLost);
                    }
                }
                None => break,
            },
            line = helper.line() => match line {
                Ok(line) => {
                    engaged |= matches!(line, Line::Verdict(_));
                    state.on_line(generation, line);
                }
                Err(lost) => {
                    if lost == Lost::Garbage {
                        tracing::warn!("polkit's helper sent something unexpected");
                    }
                    state.on_lost(generation, End::HelperLost);
                }
            },
            () = sleep_until(deadline) => state.on_lost(generation, End::TimedOut),
        }
        deadline = Instant::now() + state.options.idle;
    }
    if engaged {
        // Runs out only for a module that hangs.
        let _ = timeout(state.options.linger, helper.hang_up()).await;
    }
    helper.kill().await;
}
