//! Pure greetd login state machine: no socket, no secrets.
//!
//! The socket service feeds it two kinds of input and carries out what it answers:
//!
//! * [`Command`]s from the greeter (`greetd.authenticate`, `.respond`, `.start`, `.cancel`),
//!   answered with a [`GreetdReply`] and a list of [`Effect`]s (requests to send to greetd).
//! * [`Event`]s from greetd (a reply to one of our requests, or the socket closing).
//!
//! Phases follow the zig reducer, with `session_start_sent` and `cancelled` being the `start` and
//! `cancel` commands:
//!
//! ```text
//! idle       -> creating    authenticate
//! creating   -> prompting   auth_message (visible or secret)
//! creating   -> ready       success
//! prompting  -> responding  respond
//! responding -> prompting   auth_message (visible or secret)
//! responding -> ready       success
//! ready      -> done        start
//! any        -> idle        error reply, socket closed, cancel (not from done)
//! ```
//!
//! # The response is a secret
//!
//! [`Command::Respond`] has no payload and [`Effect::ForwardResponse`] has none either. The
//! reducer only says "accept it and forward it": the socket service keeps the response in W3-08's
//! wiping secret type, sends it, and wipes it. The password therefore cannot end up in this
//! reducer's state, its effects, their `Debug` output, or `greetd.state`.
//!
//! What does go into [`GreetdState`] is the username and greetd's own text (prompt or error
//! description); both are things greetd or the greeter already show on screen.
//!
//! # Replies that arrive late
//!
//! greetd answers requests in order, one reply each. After a cancel, the reply to a request that
//! was still in flight (and the reply to the cancel itself) can arrive after a new login has
//! begun, and a stale `success` must never be taken for the new login's. The reducer counts the
//! replies it is owed and drops the ones that belong to a cancelled conversation.
//!
//! # Info and error messages
//!
//! greetd needs an answer to every auth message, even to `info` and `error` ones: they are
//! answered with an empty response (`PostAuthMessageResponse { response: None }`) or the
//! conversation stalls. The zig reducer treated them as prompts, so a greeter had to know to
//! answer them. Here the reducer answers them itself ([`Effect::SendEmptyResponse`]), publishes
//! the text, and stays in `responding` until greetd's next message.

use splinter_ipc::schema::greetd::{GreetdPhase, GreetdReply, GreetdState};

/// What kind of message greetd sent, as greetd names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    /// A question whose answer may be shown while typing.
    Visible,
    /// A question whose answer must be hidden (a password).
    Secret,
    /// Information only; needs an empty answer to continue.
    Info,
    /// An error message from a PAM module; needs an empty answer to continue.
    Error,
}

impl MessageKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Secret => "secret",
            Self::Info => "info",
            Self::Error => "error",
        }
    }

    /// Whether the greeter has to answer it. The others are answered by the reducer.
    fn wants_answer(self) -> bool {
        matches!(self, Self::Visible | Self::Secret)
    }
}

/// What kind of failure greetd reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Authentication failed (wrong password, locked account).
    AuthError,
    /// Anything else.
    Error,
}

impl ErrorKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::AuthError => "auth_error",
            Self::Error => "error",
        }
    }
}

/// A greetd reply to one of our requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The request worked. Only this moves the conversation to `ready`.
    Success,
    /// greetd asks something or tells something.
    AuthMessage { kind: MessageKind, text: String },
    /// The request failed; greetd has dropped the session.
    Error {
        kind: ErrorKind,
        description: String,
    },
}

/// Something that happened on the greetd socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A reply from greetd.
    Reply(Reply),
    /// The connection to greetd ended.
    SocketClosed,
}

/// A command from the greeter. The response of `greetd.respond` is not part of it, see the module docs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `greetd.authenticate`.
    Authenticate { username: String },
    /// `greetd.respond`.
    Respond,
    /// `greetd.start`.
    Start { cmd: Vec<String>, env: Vec<String> },
    /// `greetd.cancel`.
    Cancel,
}

/// A request for the socket service to send to greetd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// `CreateSession`.
    CreateSession { username: String },
    /// `PostAuthMessageResponse` with the response the greeter sent along with the command. The
    /// reducer never sees it: the service forwards it from its wiping secret and wipes it.
    ForwardResponse,
    /// `PostAuthMessageResponse` with no response, to continue past an info or error message.
    SendEmptyResponse,
    /// `StartSession`.
    StartSession { cmd: Vec<String>, env: Vec<String> },
    /// `CancelSession`.
    CancelSession,
}

/// The answer to a [`Command`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// What to reply to the greeter. `ok` means "sent to greetd", as in the schema.
    pub reply: GreetdReply,
    /// Requests to send, in order. Empty when the command was refused.
    pub effects: Vec<Effect>,
}

/// The login state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GreetdReducer {
    state: GreetdState,
    /// Requests sent whose reply has not arrived.
    owed: u32,
    /// How many of the next owed replies belong to a cancelled conversation and are dropped.
    stale: u32,
}

impl Default for GreetdReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl GreetdReducer {
    /// Starts idle.
    pub fn new() -> Self {
        Self {
            state: GreetdState {
                phase: GreetdPhase::Idle,
                username: None,
                message: None,
                message_type: None,
                error_type: None,
            },
            owed: 0,
            stale: 0,
        }
    }

    /// What `greetd.state` should hold now. Compare with the previous one to know whether to publish.
    pub fn snapshot(&self) -> GreetdState {
        self.state.clone()
    }

    /// The current phase.
    pub fn phase(&self) -> GreetdPhase {
        self.state.phase
    }

    /// Handles a command: refuses it with a reason, or accepts it and says what to send.
    pub fn command(&mut self, command: Command) -> Outcome {
        use GreetdPhase::*;
        let phase = self.state.phase;
        match command {
            Command::Authenticate { username } => {
                if phase != Idle {
                    return refuse(if phase == Done {
                        "the session was already started"
                    } else {
                        "a login is already in progress"
                    });
                }
                if username.is_empty() {
                    return refuse("the username is empty");
                }
                self.state = GreetdState {
                    phase: Creating,
                    username: Some(username.clone()),
                    message: None,
                    message_type: None,
                    error_type: None,
                };
                self.owed += 1;
                accept(Effect::CreateSession { username })
            }
            Command::Respond => {
                if phase != Prompting {
                    return refuse("greetd is not waiting for an answer");
                }
                self.state.phase = Responding;
                self.owed += 1;
                accept(Effect::ForwardResponse)
            }
            Command::Start { cmd, env } => {
                if phase != Ready {
                    return refuse("the login has not succeeded yet");
                }
                if cmd.is_empty() {
                    return refuse("the command to start is empty");
                }
                self.state.phase = Done;
                self.state.message = None;
                self.state.message_type = None;
                self.owed += 1;
                accept(Effect::StartSession { cmd, env })
            }
            Command::Cancel => {
                if matches!(phase, Idle | Done) {
                    return refuse(if phase == Idle {
                        "no login is in progress"
                    } else {
                        "the session was already started"
                    });
                }
                // Whatever is still in flight, and the cancel itself, will be answered later.
                self.stale = self.owed + 1;
                self.owed += 1;
                self.reset();
                accept(Effect::CancelSession)
            }
        }
    }

    /// Handles something from greetd. Returns requests to send (only ever the empty response that
    /// continues past an info or error message).
    pub fn event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::SocketClosed => {
                self.socket_closed();
                Vec::new()
            }
            Event::Reply(reply) => self.reply(reply),
        }
    }

    fn socket_closed(&mut self) {
        self.owed = 0;
        self.stale = 0;
        match self.state.phase {
            // Nothing to lose, or the session started and greetd ends the greeter itself.
            GreetdPhase::Idle | GreetdPhase::Done => {}
            _ => {
                self.reset();
                self.state.message = Some("Lost the connection to greetd".into());
                self.state.error_type = Some(ErrorKind::Error.as_str().into());
            }
        }
    }

    fn reply(&mut self, reply: Reply) -> Vec<Effect> {
        use GreetdPhase::*;
        // A reply to a cancelled conversation is dropped whatever it says.
        if self.stale > 0 {
            self.stale -= 1;
            self.owed = self.owed.saturating_sub(1);
            return Vec::new();
        }
        match reply {
            // An error always ends the conversation: greetd cancels the session by itself.
            Reply::Error { kind, description } => {
                self.owed = 0;
                if self.state.phase == Idle {
                    return Vec::new();
                }
                self.state.phase = Idle;
                self.state.message = Some(description);
                self.state.message_type = None;
                self.state.error_type = Some(kind.as_str().into());
                Vec::new()
            }
            // The other replies only count when we asked for one.
            _ if self.owed == 0 => Vec::new(),
            Reply::Success => {
                self.owed -= 1;
                // The reply to `start` changes nothing: `done` was entered when it was sent.
                if matches!(self.state.phase, Creating | Responding) {
                    self.state.phase = Ready;
                    self.state.message = None;
                    self.state.message_type = None;
                    self.state.error_type = None;
                }
                Vec::new()
            }
            Reply::AuthMessage { kind, text } => {
                self.owed -= 1;
                if !matches!(self.state.phase, Creating | Responding) {
                    return Vec::new();
                }
                self.state.message = Some(text);
                self.state.message_type = Some(kind.as_str().into());
                self.state.error_type = None;
                if kind.wants_answer() {
                    self.state.phase = Prompting;
                    Vec::new()
                } else {
                    self.state.phase = Responding;
                    self.owed += 1;
                    vec![Effect::SendEmptyResponse]
                }
            }
        }
    }

    /// Back to idle with no user or message.
    fn reset(&mut self) {
        self.state = Self::new().state;
    }
}

fn accept(effect: Effect) -> Outcome {
    Outcome {
        reply: GreetdReply {
            ok: true,
            error: None,
        },
        effects: vec![effect],
    }
}

fn refuse(reason: &str) -> Outcome {
    Outcome {
        reply: GreetdReply {
            ok: false,
            error: Some(reason.into()),
        },
        effects: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GreetdPhase::*;

    fn auth() -> Command {
        Command::Authenticate {
            username: "yago".into(),
        }
    }

    fn start() -> Command {
        Command::Start {
            cmd: vec!["sway".into()],
            env: vec![],
        }
    }

    fn prompt() -> Event {
        Event::Reply(Reply::AuthMessage {
            kind: MessageKind::Secret,
            text: "Password:".into(),
        })
    }

    fn info(kind: MessageKind) -> Event {
        Event::Reply(Reply::AuthMessage {
            kind,
            text: "note".into(),
        })
    }

    fn success() -> Event {
        Event::Reply(Reply::Success)
    }

    fn failure() -> Event {
        Event::Reply(Reply::Error {
            kind: ErrorKind::AuthError,
            description: "Authentication failed".into(),
        })
    }

    fn creating() -> GreetdReducer {
        let mut r = GreetdReducer::new();
        assert!(r.command(auth()).reply.ok);
        r
    }

    fn prompting() -> GreetdReducer {
        let mut r = creating();
        r.event(prompt());
        r
    }

    fn responding() -> GreetdReducer {
        let mut r = prompting();
        assert!(r.command(Command::Respond).reply.ok);
        r
    }

    fn ready() -> GreetdReducer {
        let mut r = creating();
        r.event(success());
        r
    }

    fn done() -> GreetdReducer {
        let mut r = ready();
        assert!(r.command(start()).reply.ok);
        r
    }

    fn in_phase(phase: GreetdPhase) -> GreetdReducer {
        match phase {
            Idle => GreetdReducer::new(),
            Creating => creating(),
            Prompting => prompting(),
            Responding => responding(),
            Ready => ready(),
            Done => done(),
        }
    }

    const ALL: [GreetdPhase; 6] = [Idle, Creating, Prompting, Responding, Ready, Done];

    // The 19 tests of the zig reducer, same order. `response_posted`, `session_start_sent` and
    // `cancelled` are the respond, start and cancel commands.

    #[test]
    fn idle_authenticate_creating() {
        let mut r = GreetdReducer::new();
        let out = r.command(auth());
        assert_eq!(r.phase(), Creating);
        assert_eq!(
            out.effects,
            vec![Effect::CreateSession {
                username: "yago".into()
            }]
        );
        assert_eq!(r.snapshot().username.as_deref(), Some("yago"));
    }

    #[test]
    fn creating_auth_message_prompting() {
        let mut r = creating();
        r.event(prompt());
        assert_eq!(r.phase(), Prompting);
        let s = r.snapshot();
        assert_eq!(s.message.as_deref(), Some("Password:"));
        assert_eq!(s.message_type.as_deref(), Some("secret"));
    }

    #[test]
    fn creating_success_ready_no_prompts_needed() {
        let mut r = creating();
        r.event(success());
        assert_eq!(r.phase(), Ready);
    }

    #[test]
    fn creating_error_received_idle() {
        let mut r = creating();
        r.event(failure());
        assert_eq!(r.phase(), Idle);
        let s = r.snapshot();
        assert_eq!(s.message.as_deref(), Some("Authentication failed"));
        assert_eq!(s.error_type.as_deref(), Some("auth_error"));
    }

    #[test]
    fn creating_cancelled_idle() {
        let mut r = creating();
        let out = r.command(Command::Cancel);
        assert!(out.reply.ok);
        assert_eq!(out.effects, vec![Effect::CancelSession]);
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn creating_socket_closed_idle() {
        let mut r = creating();
        r.event(Event::SocketClosed);
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn prompting_response_posted_responding() {
        let mut r = prompting();
        let out = r.command(Command::Respond);
        assert_eq!(r.phase(), Responding);
        assert_eq!(out.effects, vec![Effect::ForwardResponse]);
    }

    #[test]
    fn prompting_cancelled_idle() {
        let mut r = prompting();
        r.command(Command::Cancel);
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn prompting_socket_closed_idle() {
        let mut r = prompting();
        r.event(Event::SocketClosed);
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn responding_auth_message_prompting_another_prompt() {
        let mut r = responding();
        r.event(prompt());
        assert_eq!(r.phase(), Prompting);
    }

    #[test]
    fn responding_success_ready() {
        let mut r = responding();
        r.event(success());
        assert_eq!(r.phase(), Ready);
    }

    #[test]
    fn responding_error_received_idle() {
        let mut r = responding();
        r.event(failure());
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn ready_session_start_sent_done() {
        let mut r = ready();
        let out = r.command(start());
        assert_eq!(r.phase(), Done);
        assert_eq!(
            out.effects,
            vec![Effect::StartSession {
                cmd: vec!["sway".into()],
                env: vec![]
            }]
        );
    }

    #[test]
    fn ready_cancelled_idle() {
        let mut r = ready();
        r.command(Command::Cancel);
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn ready_socket_closed_idle() {
        let mut r = ready();
        r.event(Event::SocketClosed);
        assert_eq!(r.phase(), Idle);
    }

    // Deviation from zig: there `error_received` was also ignored in `done`. greetd answers
    // `start` with an error when the session cannot start, and ignoring it would strand the
    // greeter in `done`; that case is covered by `error_reply_in_every_phase`.
    #[test]
    fn done_ignores_all_events() {
        let mut r = done();
        assert_eq!(r.phase(), Done);
        assert!(!r.command(auth()).reply.ok);
        assert_eq!(r.phase(), Done);
        r.event(prompt());
        assert_eq!(r.phase(), Done);
        assert!(!r.command(Command::Cancel).reply.ok);
        assert_eq!(r.phase(), Done);
        r.event(Event::SocketClosed);
        assert_eq!(r.phase(), Done);
        r.event(success());
        assert_eq!(r.phase(), Done);
    }

    #[test]
    fn multi_prompt_sequence() {
        let mut r = creating();
        r.event(prompt());
        r.command(Command::Respond);
        r.event(prompt());
        r.command(Command::Respond);
        r.event(success());
        assert_eq!(r.phase(), Ready);
    }

    #[test]
    fn retry_after_error_can_authenticate_again() {
        let mut r = responding();
        r.event(failure());
        assert_eq!(r.phase(), Idle);
        assert!(r.command(auth()).reply.ok);
        assert_eq!(r.phase(), Creating);
    }

    #[test]
    fn idle_ignores_non_authenticate_events() {
        let mut r = GreetdReducer::new();
        r.event(prompt());
        assert_eq!(r.phase(), Idle);
        r.event(success());
        assert_eq!(r.phase(), Idle);
        assert!(!r.command(Command::Cancel).reply.ok);
        assert_eq!(r.phase(), Idle);
        r.event(Event::SocketClosed);
        assert_eq!(r.phase(), Idle);
    }

    // Beyond the zig tests.

    #[test]
    fn commands_in_the_wrong_phase_are_refused_with_a_reason() {
        let commands = [
            (auth(), Idle),
            (Command::Respond, Prompting),
            (start(), Ready),
            (Command::Cancel, Creating),
        ];
        for (command, allowed) in commands {
            for phase in ALL {
                let mut r = in_phase(phase);
                let before = r.clone();
                let out = r.command(command.clone());
                let works_here = match command {
                    // Cancel works in every phase with a conversation that is not started.
                    Command::Cancel => !matches!(phase, Idle | Done),
                    _ => phase == allowed,
                };
                if works_here {
                    assert!(out.reply.ok, "{command:?} in {phase:?}");
                    assert_eq!(out.effects.len(), 1);
                } else {
                    assert!(!out.reply.ok, "{command:?} in {phase:?}");
                    assert!(
                        out.reply.error.as_deref().is_some_and(|e| !e.is_empty()),
                        "{command:?} in {phase:?}"
                    );
                    assert!(out.effects.is_empty());
                    assert_eq!(r, before, "a refused command changes nothing");
                }
            }
        }
    }

    #[test]
    fn empty_username_and_empty_start_command_are_refused() {
        let mut r = GreetdReducer::new();
        let out = r.command(Command::Authenticate {
            username: String::new(),
        });
        assert!(!out.reply.ok);
        assert_eq!(r.phase(), Idle);
        let mut r = ready();
        let out = r.command(Command::Start {
            cmd: vec![],
            env: vec![],
        });
        assert!(!out.reply.ok);
        assert_eq!(r.phase(), Ready);
    }

    #[test]
    fn socket_closed_in_every_phase() {
        for phase in ALL {
            let mut r = in_phase(phase);
            r.event(Event::SocketClosed);
            // After `start` greetd ends the greeter itself; keep `done`.
            let want = if phase == Done { Done } else { Idle };
            assert_eq!(r.phase(), want, "{phase:?}");
            if phase != Idle && phase != Done {
                assert!(r.snapshot().message.is_some(), "{phase:?}");
            }
            // And a new login can start (not after done).
            if want == Idle {
                assert!(r.command(auth()).reply.ok, "{phase:?}");
            }
        }
    }

    #[test]
    fn error_reply_in_every_phase() {
        for phase in ALL {
            let mut r = in_phase(phase);
            r.event(failure());
            assert_eq!(r.phase(), Idle, "{phase:?}");
            if phase != Idle {
                let s = r.snapshot();
                assert_eq!(s.message.as_deref(), Some("Authentication failed"));
                assert_eq!(s.error_type.as_deref(), Some("auth_error"));
            }
            assert!(r.command(auth()).reply.ok, "{phase:?}");
        }
    }

    #[test]
    fn cancel_in_every_phase() {
        for phase in [Creating, Prompting, Responding, Ready] {
            let mut r = in_phase(phase);
            let out = r.command(Command::Cancel);
            assert_eq!(out.effects, vec![Effect::CancelSession], "{phase:?}");
            assert_eq!(r.snapshot(), GreetdReducer::new().snapshot(), "{phase:?}");
        }
        for phase in [Idle, Done] {
            let mut r = in_phase(phase);
            assert!(!r.command(Command::Cancel).reply.ok, "{phase:?}");
        }
    }

    #[test]
    fn info_and_error_messages_are_answered_with_an_empty_response() {
        for kind in [MessageKind::Info, MessageKind::Error] {
            let mut r = creating();
            let effects = r.event(info(kind));
            assert_eq!(effects, vec![Effect::SendEmptyResponse], "{kind:?}");
            assert_eq!(r.phase(), Responding);
            let s = r.snapshot();
            assert_eq!(s.message.as_deref(), Some("note"));
            assert_eq!(s.message_type.as_deref(), Some(kind.as_str()));
            // The greeter has nothing to answer, so respond is refused...
            assert!(!r.command(Command::Respond).reply.ok);
            // ...and greetd's next message carries on as usual.
            r.event(prompt());
            assert_eq!(r.phase(), Prompting);
        }
        // Also in the middle of a conversation, and then straight to success.
        let mut r = responding();
        assert_eq!(
            r.event(info(MessageKind::Info)),
            vec![Effect::SendEmptyResponse]
        );
        assert!(r.event(success()).is_empty());
        assert_eq!(r.phase(), Ready);
    }

    #[test]
    fn visible_and_secret_prompts_wait_for_the_greeter() {
        for kind in [MessageKind::Visible, MessageKind::Secret] {
            let mut r = creating();
            let effects = r.event(Event::Reply(Reply::AuthMessage {
                kind,
                text: "Code:".into(),
            }));
            assert!(effects.is_empty());
            assert_eq!(r.phase(), Prompting);
            assert_eq!(r.snapshot().message_type.as_deref(), Some(kind.as_str()));
        }
    }

    #[test]
    fn ready_only_from_an_explicit_success() {
        // A message or an error never reaches ready.
        for event in [prompt(), info(MessageKind::Info), failure()] {
            let mut r = creating();
            r.event(event);
            assert_ne!(r.phase(), Ready);
        }
        // A success nobody asked for does nothing.
        for phase in [Idle, Prompting, Ready] {
            let mut r = in_phase(phase);
            r.event(success());
            assert_eq!(r.phase(), phase);
        }
        // And without a conversation, start is refused.
        for phase in [Idle, Creating, Prompting, Responding] {
            assert!(!in_phase(phase).command(start()).reply.ok, "{phase:?}");
        }
    }

    #[test]
    fn late_replies_after_a_cancel_do_not_leak_into_the_next_login() {
        // Cancel while the create reply is in flight: its success and the cancel's own success
        // both arrive after the next authenticate.
        let mut r = creating();
        r.command(Command::Cancel);
        r.command(auth());
        r.event(success());
        assert_eq!(r.phase(), Creating, "stale success of the first create");
        r.event(success());
        assert_eq!(r.phase(), Creating, "stale success of the cancel");
        r.event(prompt());
        assert_eq!(r.phase(), Prompting, "the new login's own reply");

        // Cancel from prompting: only the cancel reply is owed.
        let mut r = prompting();
        r.command(Command::Cancel);
        r.command(auth());
        r.event(failure());
        assert_eq!(r.phase(), Creating, "stale error of the cancel");
        r.event(success());
        assert_eq!(r.phase(), Ready);
    }

    #[test]
    fn a_failed_start_returns_to_idle() {
        let mut r = done();
        r.event(success());
        assert_eq!(r.phase(), Done, "greetd confirms the start");
        let mut r = done();
        r.event(failure());
        assert_eq!(r.phase(), Idle);
    }

    #[test]
    fn the_response_cannot_reach_state_effects_or_debug_output() {
        // The command and the effect have no field for a response at all, so the only thing to
        // check is that accepting a response yields the bare marker.
        let mut r = prompting();
        let out = r.command(Command::Respond);
        assert_eq!(format!("{:?}", out.effects), "[ForwardResponse]");
        assert_eq!(format!("{:?}", Command::Respond), "Respond");
        let s = r.snapshot();
        assert_eq!(s.message.as_deref(), Some("Password:"));
        assert_eq!(s.username.as_deref(), Some("yago"));
    }
}
