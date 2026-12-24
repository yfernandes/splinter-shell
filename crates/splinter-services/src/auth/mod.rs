//! PAM conversations: asks PAM whether the person at the screen is the current user.
//!
//! Spec: `docs/services.md`. Three parts: the frames between the service and its helper process
//! ([`proto`]), the conversation state machine ([`reducer`]) and the helper itself ([`child`]). This
//! file starts the helpers and connects them to the bus.
//!
//! # A conversation
//!
//! `auth.begin` starts a helper and answers with a `conversation_id`. What PAM says arrives on
//! `auth.prompt`. The styles `echo_off` and `echo_on` want an `auth.respond`; `error_msg` and
//! `text_info` are only to be shown, and the service acknowledges them to the helper itself. Every
//! conversation that began ends in exactly one `auth.result`, whatever happens to the helper. Its
//! `ok` is true only after the helper said so in a frame, never because of an exit code. If the
//! helper can't be started, `auth.begin` says so and there is no conversation.
//!
//! PAM would count an empty answer as a failed attempt, and three of those lock the account for
//! a while. So `auth.respond` refuses an empty or missing answer to an `echo_off` prompt, and the
//! prompt stays open. This rules out a module that uses a hidden prompt as "press Enter to go on":
//! such a conversation can only be cancelled. `echo_on` prompts take empty answers.
//!
//! # Who is authenticated, and how
//!
//! Always the user the shell runs as, with the PAM service [`child::SERVICE`]. `auth.begin` has
//! arguments for both. Anything but these two is refused before a helper is started: a caller who
//! could pick the service could pick a weaker one.
//!
//! # Ending early
//!
//! `auth.cancel` publishes the result at once and then deals with the helper. While PAM waits for an
//! answer, it is killed, and `pam_faillock` records nothing. If any answer was sent before, the
//! helper gets up to ten seconds to finish without us, and further questions fail: its
//! verdict is ignored, but a wrong password still counts. Otherwise cancelling after each guess, or at
//! the next question, would get around the limit. The same goes for conversations that time out or are
//! replaced, and, for a shorter time, when the service stops.
//!
//! PAM sleeps after a wrong password. That happens in the helper, so only the result is late.
//!
//! A page that reloads forgets its conversation, and commands don't say which client sent them. So
//! two things keep a forgotten one from holding its slot, neither of them polling:
//!
//! - A conversation in which nothing happens for five minutes ends with `timed out`.
//!   The timer exists only while there is a conversation. A lock screen should therefore begin when the
//!   user starts typing, not when it appears.
//! - When every slot is taken, a new conversation replaces the one that has waited longest for an
//!   answer.
//!
//! Whoever can use the bus can thereby end other conversations. They can do so with
//! `auth.cancel` anyway, and it never makes a result succeed.
//!
//! # For the session lock
//!
//! `auth.result` is for showing. The lock shouldn't decide by it, but by the [`Authenticated`] that
//! [`service_reporting`] sends straight to the main thread: it never passes through the broker, and
//! only this module can make one. Clients can't publish `auth.result` today either, but that is a
//! property of the whole bus and could get lost.
//!
//! The lock must act on an [`Authenticated`] the moment it arrives or drop it. It must never keep one for
//! a later `session.unlock`: that would turn an old success into a key. It takes only a value that
//! [`began`](Authenticated::began) after it locked, and uses it once.
//!
//! # If the service fails
//!
//! A panic in one conversation ends that one with a result. If the whole service fails, it starts
//! again without its conversations, and those get no `auth.result`. A page must therefore treat the reply
//! `unknown conversation` as the end of its conversation, and begin again.
//!
//! # Secrets
//!
//! The answer is a password. It arrives as JSON, and these copies are wiped after use: the socket's
//! read buffer, the envelope's payload, the command's arguments, the decoded arguments, the frame to
//! the helper and everything in the helper, whose memory also goes with the process. Not wiped,
//! because out of reach: strings in QuickJS and in the page's DOM, the JSON text `__busSend` gets,
//! serde's scratch space for text with escapes, buffers that a line longer than the read buffer
//! outgrows, the payload of an envelope that serde rejects after reading it (an unknown extra field),
//! and the kernel's socket buffers. All of these are in the daemon's own memory, which a program of the
//! same user could only read as a debugger. Nothing logs a payload; `auth.respond` is a command, and
//! commands are never sent to subscribers.

pub mod child;
pub mod proto;
pub mod reducer;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use calloop::channel::Sender;
use splinter_ipc::schema::auth::{
    AuthBeginArgs, AuthBeginReply, AuthCancelArgs, AuthPromptStyle, AuthRespondArgs,
    AuthRespondReply,
};
use splinter_ipc::schema::shell::OkReply;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use child::{Helper, Launcher, Lost};
use proto::{ChildFrame, MAX_RESPONSE_TEXT, ResponseFrame, Secret};
use reducer::{BeginError, Conversations, MAX_CONVERSATIONS, Output};

const PROMPT: &str = "auth.prompt";
const RESULT: &str = "auth.result";
const BEGIN: &str = "auth.begin";
const RESPOND: &str = "auth.respond";
const CANCEL: &str = "auth.cancel";

/// Helpers that may exist at once, including those that finish after their conversation ended.
const MAX_HELPERS: usize = 2 * MAX_CONVERSATIONS;

/// How long helpers get to finish with an answer when the service stops. Services have a second in
/// all.
const STOP_GRACE: Duration = Duration::from_millis(700);

/// PAM accepted the current user. Proof for the session lock; see the [module docs](self).
#[derive(Debug)]
pub struct Authenticated {
    conversation_id: String,
    began: std::time::Instant,
}

impl Authenticated {
    /// The conversation that succeeded.
    pub fn conversation_id(&self) -> &str {
        &self.conversation_id
    }

    /// When it began.
    pub fn began(&self) -> std::time::Instant {
        self.began
    }
}

/// Settings that only tests change.
#[derive(Debug, Clone)]
struct Options {
    launcher: Launcher,
    /// How long nothing may happen in a conversation.
    idle: Duration,
    /// How long a helper may go on after its conversation ended, if it was given an answer.
    linger: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            launcher: Launcher::default(),
            // Fingerprint readers and the like wait for the user without a prompt.
            idle: Duration::from_secs(5 * 60),
            // Longer than the delay after a wrong password, usually two or three seconds.
            linger: Duration::from_secs(10),
        }
    }
}

/// Declares the service: two ephemeral channels and three commands.
pub fn service() -> Service {
    declare(Options::default(), None)
}

/// [`service`], which also sends every success to `lock`. It is sent before `auth.result`.
pub fn service_reporting(lock: Sender<Authenticated>) -> Service {
    declare(Options::default(), Some(lock))
}

fn declare(options: Options, lock: Option<Sender<Authenticated>>) -> Service {
    Service::new("auth", move |ctx, commands| {
        run(ctx, commands, options.clone(), lock.clone())
    })
    .ephemeral(PROMPT)
    .ephemeral(RESULT)
    .command(BEGIN)
    .command(RESPOND)
    .command(CANCEL)
    .restart(Backoff::default())
}

/// What the command loop keeps about a conversation.
struct Running {
    began: std::time::Instant,
    /// To the task that owns the helper. Dropping it tells the task that the conversation is over.
    answers: UnboundedSender<ResponseFrame>,
    /// The open prompt's style, and since when it has been open.
    waiting: Option<(Instant, AuthPromptStyle)>,
}

struct State {
    ctx: ServiceCtx,
    options: Options,
    lock: Option<Sender<Authenticated>>,
    conversations: RefCell<Conversations>,
    running: RefCell<HashMap<String, Running>>,
}

impl State {
    /// Publishes what the state machine gave. A result also ends the conversation's entry.
    fn publish(&self, output: Option<Output>) {
        match output {
            None => {}
            Some(Output::Prompt(prompt)) => {
                if let Some(running) = self.running.borrow_mut().get_mut(&prompt.conversation_id) {
                    running.waiting = Some((Instant::now(), prompt.style));
                }
                self.ctx.publish(PROMPT, &prompt);
            }
            Some(Output::Result(result)) => {
                let id = &result.conversation_id;
                let running = self.running.borrow_mut().remove(id);
                tracing::info!("conversation {id} ended, ok: {}", result.ok);
                if result.ok
                    && let Some(running) = running
                    && let Some(lock) = &self.lock
                {
                    // Fails only when the main loop is gone.
                    let _ = lock.send(Authenticated {
                        conversation_id: id.clone(),
                        began: running.began,
                    });
                }
                self.ctx.publish(RESULT, &result);
            }
        }
    }

    /// If every slot is taken, ends the conversation that has waited longest for an answer.
    fn make_room(&self) {
        if self.conversations.borrow().len() < MAX_CONVERSATIONS {
            return;
        }
        let oldest = {
            let running = self.running.borrow();
            let waiting = running
                .iter()
                .filter_map(|(id, running)| Some((running.waiting?.0, id)));
            waiting.min().map(|(_, id)| id.clone())
        };
        if let Some(id) = oldest {
            let output = self.conversations.borrow_mut().on_replaced(&id);
            self.publish(output);
        }
    }

    /// Passes an answer on, if it is for the open prompt.
    fn respond(&self, mut args: AuthRespondArgs) -> Result<(), &'static str> {
        // Taken out of `args`, not copied, and wiped by `Secret` from here on.
        let text = args.response.take().map(Secret::from_string).transpose();
        let text = text.map_err(|err| err.as_str())?;
        // Checked here because the state machine takes an answer only once.
        if text.as_ref().is_some_and(|t| t.len() > MAX_RESPONSE_TEXT) {
            return Err("response is too long");
        }
        let id = args.conversation_id.as_str();
        let hidden = {
            let running = self.running.borrow();
            let open = running.get(id).and_then(|running| running.waiting);
            open.is_some_and(|(_, style)| style == AuthPromptStyle::EchoOff)
        };
        if hidden && text.as_ref().is_none_or(Secret::is_empty) {
            return Err("empty response");
        }
        self.conversations
            .borrow_mut()
            .on_response(id, args.prompt_id)
            .map_err(|err| err.as_str())?;
        if let Some(running) = self.running.borrow_mut().get_mut(id) {
            running.waiting = None;
            // If the task is gone, it has reported the end of the conversation.
            let _ = running.answers.send(ResponseFrame {
                id: args.prompt_id,
                text,
            });
        }
        Ok(())
    }
}

async fn run(
    ctx: ServiceCtx,
    mut commands: Commands,
    options: Options,
    lock: Option<Sender<Authenticated>>,
) -> ServiceResult {
    let state = Rc::new(State {
        ctx,
        options,
        lock,
        conversations: RefCell::default(),
        running: RefCell::default(),
    });
    // One task per helper. They end with this function, and that kills the helpers.
    let mut helpers = JoinSet::new();
    let mut ids = HashMap::new();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => match command.channel() {
                    BEGIN => {
                        if let Some((id, helper, answers)) = begin(&state, command, helpers.len()).await {
                            let task = attend(Rc::clone(&state), id.clone(), helper, answers);
                            ids.insert(helpers.spawn_local(task).id(), id);
                        }
                    }
                    RESPOND => respond(&state, command),
                    _ => cancel(&state, command),
                },
                None => break,
            },
            Some(done) = helpers.join_next_with_id(), if !helpers.is_empty() => {
                let task = match done {
                    Ok((task, ())) => task,
                    Err(err) => {
                        tracing::error!("a conversation's task failed: {err}");
                        err.id()
                    }
                };
                if let Some(id) = ids.remove(&task) {
                    // Gives something only if the task failed.
                    let output = state.conversations.borrow_mut().on_child_gone(&id);
                    state.publish(output);
                }
            }
        }
    }
    // Ends every conversation. The helpers that were given an answer get to record it.
    state.running.borrow_mut().clear();
    let _ = timeout(STOP_GRACE, async {
        while helpers.join_next().await.is_some() {}
    })
    .await;
    Ok(())
}

/// Why `args` ask for something other than the current user and the one service.
async fn refusal(args: AuthBeginArgs) -> Option<&'static str> {
    if args
        .service
        .is_some_and(|service| service != child::SERVICE)
    {
        return Some("the PAM service can't be chosen");
    }
    let user = args.user?;
    // Looking up a user can go over the network.
    let current = tokio::task::spawn_blocking(move || child::is_current_user(user.as_ref())).await;
    (!current.unwrap_or(false)).then_some("only the current user can be authenticated")
}

/// Handles `auth.begin`. Returns what the conversation's task needs, once the caller has been told the
/// id, so that the reply comes before the first prompt.
async fn begin(
    state: &State,
    command: Command,
    helpers: usize,
) -> Option<(String, Helper, UnboundedReceiver<ResponseFrame>)> {
    let args = match command.args::<AuthBeginArgs>() {
        Ok(args) => args,
        Err(err) => {
            state.ctx.fail(command, err);
            return None;
        }
    };
    let started = match refusal(args).await {
        Some(reason) => Err(reason.to_owned()),
        None => start(state, helpers),
    };
    let (conversation, reply) = match started {
        Ok(conversation) => {
            let id = Some(conversation.0.clone());
            (Some(conversation), (true, id, None))
        }
        Err(error) => {
            tracing::warn!("no conversation started: {error}");
            (None, (false, None, Some(error)))
        }
    };
    let (ok, conversation_id, error) = reply;
    state.ctx.reply(
        command,
        &AuthBeginReply {
            ok,
            conversation_id,
            error,
        },
    );
    conversation
}

fn start(
    state: &State,
    helpers: usize,
) -> Result<(String, Helper, UnboundedReceiver<ResponseFrame>), String> {
    if helpers >= MAX_HELPERS {
        return Err(BeginError::TooMany.to_string());
    }
    state.make_room();
    if state.conversations.borrow().len() >= MAX_CONVERSATIONS {
        return Err(BeginError::TooMany.to_string());
    }
    let began = std::time::Instant::now();
    let helper = state
        .options
        .launcher
        .spawn()
        .map_err(|err| format!("the PAM helper could not be started: {err}"))?;
    let id = state
        .conversations
        .borrow_mut()
        .begin()
        .map_err(|err| err.to_string())?;
    let (answers, receiver) = unbounded_channel();
    state.running.borrow_mut().insert(
        id.clone(),
        Running {
            began,
            answers,
            waiting: None,
        },
    );
    tracing::info!("conversation {id} started");
    Ok((id, helper, receiver))
}

fn respond(state: &State, command: Command) {
    let result = match command.args::<AuthRespondArgs>() {
        Ok(args) => state.respond(args),
        Err(err) => return state.ctx.fail(command, err),
    };
    state.ctx.reply(
        command,
        &AuthRespondReply {
            ok: result.is_ok(),
            error: result.err().map(str::to_owned),
        },
    );
}

/// `ok` is false when there is no such conversation, as in zig.
fn cancel(state: &State, command: Command) {
    let id = match command.args::<AuthCancelArgs>() {
        Ok(args) => args.conversation_id,
        Err(err) => return state.ctx.fail(command, err),
    };
    let output = state.conversations.borrow_mut().on_cancel(&id);
    let ok = output.is_some();
    state.publish(output);
    state.ctx.reply(command, &OkReply { ok });
}

fn wants_answer(style: AuthPromptStyle) -> bool {
    matches!(style, AuthPromptStyle::EchoOff | AuthPromptStyle::EchoOn)
}

/// Owns one helper from its start to its end.
async fn attend(
    state: Rc<State>,
    id: String,
    mut helper: Helper,
    mut answers: UnboundedReceiver<ResponseFrame>,
) {
    // Whether PAM was given an answer, or is done.
    let mut engaged = false;
    let mut deadline = Instant::now() + state.options.idle;
    loop {
        let output = tokio::select! {
            // An answer that was accepted goes out even if the conversation ended right after.
            biased;
            answer = answers.recv() => match answer {
                Some(frame) => {
                    engaged = true;
                    match helper.answer(frame).await {
                        Ok(()) => None,
                        Err(_) => state.conversations.borrow_mut().on_child_gone(&id),
                    }
                }
                None => break,
            },
            frame = helper.frame() => match frame {
                Ok(frame) => on_frame(&state, &id, &mut helper, frame, &mut engaged).await,
                Err(Lost::Gone) => state.conversations.borrow_mut().on_child_gone(&id),
                Err(Lost::Protocol(err)) => {
                    tracing::warn!("conversation {id}: bad frame from the helper: {err}");
                    state.conversations.borrow_mut().on_protocol_error(&id)
                }
            },
            () = sleep_until(deadline) => state.conversations.borrow_mut().on_expired(&id),
        };
        state.publish(output);
        deadline = Instant::now() + state.options.idle;
    }
    if engaged {
        // Runs out only for a module that hangs.
        helper.hang_up();
        let _ = timeout(state.options.linger, helper.exited()).await;
    }
    helper.kill().await;
}

/// Feeds a frame to the state machine, and acknowledges a message that needs no answer.
async fn on_frame(
    state: &State,
    id: &str,
    helper: &mut Helper,
    frame: ChildFrame,
    engaged: &mut bool,
) -> Option<Output> {
    *engaged |= matches!(frame, ChildFrame::Result(_));
    let output = state.conversations.borrow_mut().on_frame(id, frame);
    let Some(Output::Prompt(prompt)) = &output else {
        return output;
    };
    if wants_answer(prompt.style) {
        return output;
    }
    // Closed at once, so that nobody can answer it and it never counts as waiting.
    state.ctx.publish(PROMPT, prompt);
    let prompt_id = prompt.prompt_id;
    let accepted = state.conversations.borrow_mut().on_response(id, prompt_id);
    let acknowledged = accepted.is_ok() && helper.answer(acknowledgement(prompt_id)).await.is_ok();
    if acknowledged {
        None
    } else {
        state.conversations.borrow_mut().on_child_gone(id)
    }
}

fn acknowledgement(prompt_id: u32) -> ResponseFrame {
    ResponseFrame {
        id: prompt_id,
        text: None,
    }
}
