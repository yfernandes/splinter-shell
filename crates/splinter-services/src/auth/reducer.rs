//! Pure state machine for PAM conversations. No I/O: the service that forks the helper, owns
//! the pipes and talks to the bus feeds events in and acts on what comes out.
//!
//! Two layers. [`reduce`] is the plain phase machine ported from zig. [`Conversation`] and
//! [`Conversations`] wrap it with the guarantees the lock screen relies on, because a session
//! is unlocked on the strength of one `auth.result`:
//!
//! - **One result per conversation, and nothing after it.** Every ending goes through one
//!   place; once a conversation is done, every event is ignored and yields no output.
//! - **`ok: true` has one source:** a success frame from the helper, received while no prompt
//!   waits for an answer. An exit, an EOF, a cancel, a protocol error or a missing result is
//!   always `ok: false`.
//! - **An answer must match the prompt asked.** A response for another `prompt_id`, for a
//!   prompt already answered or while none is open is refused and changes nothing.
//! - **Conversation ids are never reused in the life of the process,** so a result can be tied
//!   to the lock that started it.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use splinter_ipc::schema::auth::{AuthPrompt, AuthResult};

use super::proto::{ChildFrame, PromptFrame, ResultFrame};

/// Conversations that may run at the same time (zig: `MAX_CONVERSATIONS`).
pub const MAX_CONVERSATIONS: usize = 4;

/// Where a conversation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Created, not begun.
    Idle,
    /// Started; the helper has not asked anything open.
    WaitingPrompt,
    /// The helper asked and waits for the answer.
    WaitingResponse,
    /// Over. Final.
    Done,
}

/// The state [`reduce`] works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationState {
    /// Conversation id, as published on `auth.prompt` and `auth.result`.
    pub id: String,
    /// Where it is.
    pub phase: Phase,
    /// One past the highest prompt id seen.
    pub next_prompt_id: u32,
    /// The prompt that waits for an answer.
    pub pending_prompt_id: Option<u32>,
}

impl ConversationState {
    /// A conversation in [`Phase::Idle`].
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            phase: Phase::Idle,
            next_prompt_id: 0,
            pending_prompt_id: None,
        }
    }
}

/// Something that happened to a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The helper was started.
    Begun,
    /// The helper asked a prompt with this id.
    PromptReceived(u32),
    /// The answer was sent to the helper.
    ResponseSent,
    /// The helper reported a result (`true` is success).
    ResultReceived(bool),
    /// The user or the shell cancelled.
    Cancelled,
    /// The helper is gone without a result.
    ChildCrashed,
}

/// Applies an event and returns the new phase. Events that make no sense in the current phase
/// are ignored.
pub fn reduce(state: &mut ConversationState, event: Event) -> Phase {
    match state.phase {
        Phase::Idle => {
            if event == Event::Begun {
                state.phase = Phase::WaitingPrompt;
                state.next_prompt_id = 0;
                state.pending_prompt_id = None;
            }
        }
        Phase::WaitingPrompt => match event {
            Event::PromptReceived(id) => {
                state.pending_prompt_id = Some(id);
                state.next_prompt_id = id.saturating_add(1);
                state.phase = Phase::WaitingResponse;
            }
            Event::ResultReceived(_) | Event::Cancelled | Event::ChildCrashed => {
                state.phase = Phase::Done;
            }
            _ => {}
        },
        Phase::WaitingResponse => match event {
            Event::ResponseSent => {
                state.pending_prompt_id = None;
                state.phase = Phase::WaitingPrompt;
            }
            Event::ResultReceived(_) | Event::Cancelled | Event::ChildCrashed => {
                state.phase = Phase::Done;
            }
            _ => {}
        },
        Phase::Done => {}
    }
    state.phase
}

/// What a conversation wants published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// For `auth.prompt`.
    Prompt(AuthPrompt),
    /// For `auth.result`. The last output a conversation gives.
    Result(AuthResult),
}

/// Why an answer was not accepted. The text goes into the `auth.respond` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RespondError {
    /// No conversation with this id (never started, or already over).
    UnknownConversation,
    /// The conversation has no open prompt, or it was already answered.
    NotWaiting,
    /// A prompt is open, but with another id.
    WrongPrompt,
}

impl RespondError {
    /// Text for the reply.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownConversation => "unknown conversation",
            Self::NotWaiting => "not waiting for a response",
            Self::WrongPrompt => "wrong prompt_id",
        }
    }
}

impl fmt::Display for RespondError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for RespondError {}

/// Why a conversation could not be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeginError {
    /// [`MAX_CONVERSATIONS`] are running.
    TooMany,
    /// The id counter is used up. Not reachable in practice.
    IdsExhausted,
}

impl BeginError {
    /// Text for the reply.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooMany => "too many conversations",
            Self::IdsExhausted => "no conversation ids left",
        }
    }
}

impl fmt::Display for BeginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for BeginError {}

const REASON_CANCELLED: &str = "cancelled";
const REASON_EXPIRED: &str = "timed out";
const REASON_REPLACED: &str = "replaced by a newer conversation";
const REASON_NO_RESULT: &str = "authentication helper exited without a result";
const REASON_PROTOCOL: &str = "protocol error";

/// One PAM conversation.
#[derive(Debug)]
pub struct Conversation {
    state: ConversationState,
}

impl Conversation {
    /// A started conversation waiting for the helper's first prompt.
    pub fn new(id: impl Into<String>) -> Self {
        let mut state = ConversationState::new(id);
        reduce(&mut state, Event::Begun);
        Self { state }
    }

    /// The conversation id.
    pub fn id(&self) -> &str {
        &self.state.id
    }

    /// Where it is.
    pub fn phase(&self) -> Phase {
        self.state.phase
    }

    /// Whether it has ended. The caller then reaps the helper and drops the conversation.
    pub fn is_done(&self) -> bool {
        self.state.phase == Phase::Done
    }

    /// The prompt that waits for an answer.
    pub fn pending_prompt_id(&self) -> Option<u32> {
        self.state.pending_prompt_id
    }

    /// The only way a conversation ends: gives the result once, then nothing.
    fn finish(&mut self, ok: bool, reason: Option<String>) -> Option<Output> {
        if self.is_done() {
            return None;
        }
        reduce(&mut self.state, Event::ResultReceived(ok));
        Some(Output::Result(AuthResult {
            conversation_id: self.state.id.clone(),
            ok,
            reason,
        }))
    }

    /// A frame from the helper.
    ///
    /// A prompt while another is still open, or a success while a prompt waits for its answer,
    /// is not something a well-behaved helper does: the conversation fails instead of trusting
    /// it.
    pub fn on_frame(&mut self, frame: ChildFrame) -> Option<Output> {
        match (frame, self.state.phase) {
            (_, Phase::Done | Phase::Idle) => None,
            (ChildFrame::Prompt(PromptFrame { style, id, message }), Phase::WaitingPrompt) => {
                reduce(&mut self.state, Event::PromptReceived(id));
                Some(Output::Prompt(AuthPrompt {
                    conversation_id: self.state.id.clone(),
                    prompt_id: id,
                    style,
                    message,
                }))
            }
            (ChildFrame::Prompt(_), Phase::WaitingResponse) => self.on_protocol_error(),
            (ChildFrame::Result(ResultFrame { ok, message, .. }), phase) => {
                if ok && phase == Phase::WaitingResponse {
                    return self.on_protocol_error();
                }
                self.finish(ok, message)
            }
        }
    }

    /// An answer is about to be written to the helper for `prompt_id`. Accepts it once.
    ///
    /// The prompt is closed as soon as this returns `Ok`, before the write: if the write then
    /// fails the stream is out of step anyway, and the caller ends the conversation with
    /// [`on_child_gone`](Self::on_child_gone).
    pub fn on_response(&mut self, prompt_id: u32) -> Result<(), RespondError> {
        let Some(pending) = self.state.pending_prompt_id else {
            return Err(RespondError::NotWaiting);
        };
        if self.state.phase != Phase::WaitingResponse {
            return Err(RespondError::NotWaiting);
        }
        if pending != prompt_id {
            return Err(RespondError::WrongPrompt);
        }
        reduce(&mut self.state, Event::ResponseSent);
        Ok(())
    }

    /// The user or the shell cancelled.
    pub fn on_cancel(&mut self) -> Option<Output> {
        self.finish(false, Some(REASON_CANCELLED.into()))
    }

    /// Nothing happened for too long.
    pub fn on_expired(&mut self) -> Option<Output> {
        self.finish(false, Some(REASON_EXPIRED.into()))
    }

    /// It had to make room for a new conversation.
    pub fn on_replaced(&mut self) -> Option<Output> {
        self.finish(false, Some(REASON_REPLACED.into()))
    }

    /// The helper exited or closed its pipe. If no result came first this is a failure, whatever
    /// the exit code was.
    pub fn on_child_gone(&mut self) -> Option<Output> {
        self.finish(false, Some(REASON_NO_RESULT.into()))
    }

    /// The helper's bytes were refused by the codec, or it broke the protocol.
    pub fn on_protocol_error(&mut self) -> Option<Output> {
        self.finish(false, Some(REASON_PROTOCOL.into()))
    }
}

static NEXT_CONVERSATION: AtomicU64 = AtomicU64::new(1);

/// A fresh conversation id. The counter is process-wide and only goes up, so no id is given
/// out twice, not even by two [`Conversations`] or after a conversation was dropped.
fn next_conversation_id() -> Option<String> {
    NEXT_CONVERSATION
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()
        .map(|n| format!("auth-{n}"))
}

/// The conversations that are running. A conversation that ends is removed in the same call
/// that produced its result, so every later event for it is an unknown conversation.
#[derive(Debug, Default)]
pub struct Conversations {
    active: HashMap<String, Conversation>,
}

impl Conversations {
    /// No conversations.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number running.
    pub fn len(&self) -> usize {
        self.active.len()
    }

    /// Whether none is running.
    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    /// Whether this conversation is running.
    pub fn contains(&self, id: &str) -> bool {
        self.active.contains_key(id)
    }

    /// Starts a conversation and returns its id.
    pub fn begin(&mut self) -> Result<String, BeginError> {
        if self.active.len() >= MAX_CONVERSATIONS {
            return Err(BeginError::TooMany);
        }
        let id = next_conversation_id().ok_or(BeginError::IdsExhausted)?;
        self.active
            .insert(id.clone(), Conversation::new(id.clone()));
        Ok(id)
    }

    /// Removes the conversation once it has ended.
    fn settle(&mut self, id: &str, out: Option<Output>) -> Option<Output> {
        if matches!(out, Some(Output::Result(_))) {
            self.active.remove(id);
        }
        out
    }

    /// A frame from the helper of `id`. `None` both for a conversation that is not running and
    /// for a frame that produces nothing; the caller tells them apart with [`contains`].
    ///
    /// [`contains`]: Self::contains
    pub fn on_frame(&mut self, id: &str, frame: ChildFrame) -> Option<Output> {
        let out = self.active.get_mut(id)?.on_frame(frame);
        self.settle(id, out)
    }

    /// An answer is about to be written for `prompt_id` of `id`; see
    /// [`Conversation::on_response`].
    pub fn on_response(&mut self, id: &str, prompt_id: u32) -> Result<(), RespondError> {
        self.active
            .get_mut(id)
            .ok_or(RespondError::UnknownConversation)?
            .on_response(prompt_id)
    }

    /// Cancels `id`. `None` when it is not running.
    pub fn on_cancel(&mut self, id: &str) -> Option<Output> {
        let out = self.active.get_mut(id)?.on_cancel();
        self.settle(id, out)
    }

    /// `id` was idle for too long. `None` when it is not running.
    pub fn on_expired(&mut self, id: &str) -> Option<Output> {
        let out = self.active.get_mut(id)?.on_expired();
        self.settle(id, out)
    }

    /// `id` makes room for a new conversation. `None` when it is not running.
    pub fn on_replaced(&mut self, id: &str) -> Option<Output> {
        let out = self.active.get_mut(id)?.on_replaced();
        self.settle(id, out)
    }

    /// The helper of `id` exited or closed its pipe. `None` when it is not running.
    pub fn on_child_gone(&mut self, id: &str) -> Option<Output> {
        let out = self.active.get_mut(id)?.on_child_gone();
        self.settle(id, out)
    }

    /// The codec refused the helper's bytes for `id`. `None` when it is not running.
    pub fn on_protocol_error(&mut self, id: &str) -> Option<Output> {
        let out = self.active.get_mut(id)?.on_protocol_error();
        self.settle(id, out)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use splinter_ipc::schema::auth::AuthPromptStyle;

    use super::*;

    fn state(id: &str) -> ConversationState {
        ConversationState::new(id)
    }

    // --- The 9 tests ported from reducer.zig, in file order. ---

    #[test]
    fn zig_idle_begun_waiting_prompt() {
        let mut s = state("test-1");
        assert_eq!(s.phase, Phase::Idle);
        assert_eq!(reduce(&mut s, Event::Begun), Phase::WaitingPrompt);
    }

    #[test]
    fn zig_prompt_received_waiting_response() {
        let mut s = state("test-2");
        reduce(&mut s, Event::Begun);
        assert_eq!(
            reduce(&mut s, Event::PromptReceived(0)),
            Phase::WaitingResponse
        );
        assert_eq!(s.pending_prompt_id, Some(0));
    }

    #[test]
    fn zig_response_sent_back_to_waiting_prompt() {
        let mut s = state("test-3");
        reduce(&mut s, Event::Begun);
        reduce(&mut s, Event::PromptReceived(0));
        assert_eq!(reduce(&mut s, Event::ResponseSent), Phase::WaitingPrompt);
        assert_eq!(s.pending_prompt_id, None);
    }

    #[test]
    fn zig_result_received_from_waiting_prompt_done() {
        let mut s = state("test-4");
        reduce(&mut s, Event::Begun);
        assert_eq!(reduce(&mut s, Event::ResultReceived(true)), Phase::Done);
    }

    #[test]
    fn zig_result_received_from_waiting_response_done() {
        let mut s = state("test-5");
        reduce(&mut s, Event::Begun);
        reduce(&mut s, Event::PromptReceived(0));
        assert_eq!(reduce(&mut s, Event::ResultReceived(false)), Phase::Done);
    }

    #[test]
    fn zig_child_crash_is_treated_as_done() {
        let mut s = state("test-6");
        reduce(&mut s, Event::Begun);
        assert_eq!(reduce(&mut s, Event::ChildCrashed), Phase::Done);
    }

    #[test]
    fn zig_done_state_ignores_further_events() {
        let mut s = state("test-7");
        reduce(&mut s, Event::Begun);
        reduce(&mut s, Event::ResultReceived(true));
        assert_eq!(reduce(&mut s, Event::Begun), Phase::Done);
    }

    #[test]
    fn zig_cancel_from_waiting_response_done() {
        let mut s = state("test-8");
        reduce(&mut s, Event::Begun);
        reduce(&mut s, Event::PromptReceived(0));
        assert_eq!(reduce(&mut s, Event::Cancelled), Phase::Done);
    }

    #[test]
    fn zig_multi_prompt_sequence_increments_next_prompt_id() {
        let mut s = state("test-9");
        reduce(&mut s, Event::Begun);
        reduce(&mut s, Event::PromptReceived(0));
        reduce(&mut s, Event::ResponseSent);
        reduce(&mut s, Event::PromptReceived(1));
        reduce(&mut s, Event::ResponseSent);
        assert_eq!(s.next_prompt_id, 2);
    }

    // --- Beyond zig. ---

    fn prompt(id: u32) -> ChildFrame {
        ChildFrame::Prompt(PromptFrame {
            style: AuthPromptStyle::EchoOff,
            id,
            message: "Password:".into(),
        })
    }

    fn result(ok: bool) -> ChildFrame {
        ChildFrame::Result(ResultFrame {
            ok,
            pam_status: if ok { 0 } else { 7 },
            message: None,
        })
    }

    fn as_result(out: Option<Output>) -> AuthResult {
        match out {
            Some(Output::Result(r)) => r,
            other => panic!("expected a result, got {other:?}"),
        }
    }

    fn ready_for_answer() -> Conversation {
        let mut c = Conversation::new("c");
        assert!(matches!(c.on_frame(prompt(0)), Some(Output::Prompt(_))));
        c
    }

    #[test]
    fn prompt_frame_becomes_an_auth_prompt() {
        let mut c = Conversation::new("c1");
        let Some(Output::Prompt(p)) = c.on_frame(prompt(3)) else {
            panic!("no prompt");
        };
        assert_eq!(p.conversation_id, "c1");
        assert_eq!(p.prompt_id, 3);
        assert_eq!(p.style, AuthPromptStyle::EchoOff);
        assert_eq!(p.message, "Password:");
        assert_eq!(c.pending_prompt_id(), Some(3));
    }

    #[test]
    fn exactly_one_result_and_nothing_after_it() {
        let mut c = ready_for_answer();
        assert!(c.on_response(0).is_ok());
        let r = as_result(c.on_frame(result(true)));
        assert!(r.ok);
        assert_eq!(r.conversation_id, "c");
        assert!(c.is_done());

        // Everything afterwards is silent, whatever it is and in whatever order.
        assert_eq!(c.on_frame(result(false)), None);
        assert_eq!(c.on_frame(result(true)), None);
        assert_eq!(c.on_frame(prompt(1)), None);
        assert_eq!(c.on_cancel(), None);
        assert_eq!(c.on_child_gone(), None);
        assert_eq!(c.on_protocol_error(), None);
        assert_eq!(c.on_response(0), Err(RespondError::NotWaiting));
        assert_eq!(c.phase(), Phase::Done);
    }

    #[test]
    fn a_failure_cannot_be_overturned_by_a_later_success() {
        let mut c = Conversation::new("c");
        assert!(!as_result(c.on_frame(result(false))).ok);
        assert_eq!(c.on_frame(result(true)), None);
    }

    #[test]
    fn every_ending_gives_exactly_one_result() {
        type End = fn(&mut Conversation) -> Option<Output>;
        let endings: [(&str, End); 5] = [
            ("success", |c| c.on_frame(result(true))),
            ("failure", |c| c.on_frame(result(false))),
            ("cancel", |c| c.on_cancel()),
            ("child gone", |c| c.on_child_gone()),
            ("protocol", |c| c.on_protocol_error()),
        ];
        for (name, first) in endings {
            for (_, second) in endings {
                let mut c = Conversation::new("c");
                assert!(matches!(first(&mut c), Some(Output::Result(_))), "{name}");
                assert_eq!(second(&mut c), None, "{name} then another ending");
            }
        }
    }

    #[test]
    fn response_for_the_wrong_prompt_is_refused_and_changes_nothing() {
        let mut c = Conversation::new("c");
        c.on_frame(prompt(4));
        assert_eq!(c.on_response(3), Err(RespondError::WrongPrompt));
        assert_eq!(c.on_response(5), Err(RespondError::WrongPrompt));
        assert_eq!(c.pending_prompt_id(), Some(4));
        assert_eq!(c.phase(), Phase::WaitingResponse);
        assert!(c.on_response(4).is_ok());
    }

    #[test]
    fn a_prompt_can_be_answered_only_once() {
        let mut c = ready_for_answer();
        assert!(c.on_response(0).is_ok());
        assert_eq!(c.on_response(0), Err(RespondError::NotWaiting));
        // A later prompt does not make the old id valid again.
        c.on_frame(prompt(1));
        assert_eq!(c.on_response(0), Err(RespondError::WrongPrompt));
        assert!(c.on_response(1).is_ok());
    }

    #[test]
    fn response_with_no_prompt_open_is_refused() {
        let mut c = Conversation::new("c");
        assert_eq!(c.on_response(0), Err(RespondError::NotWaiting));
        assert_eq!(c.phase(), Phase::WaitingPrompt);
    }

    #[test]
    fn child_exit_or_eof_without_a_result_is_a_failure() {
        for answered in [false, true] {
            let mut c = ready_for_answer();
            if answered {
                c.on_response(0).unwrap();
            }
            let r = as_result(c.on_child_gone());
            assert!(!r.ok);
            assert!(r.reason.is_some());
            assert!(c.is_done());
        }
        // Before any prompt, too.
        let mut c = Conversation::new("c");
        assert!(!as_result(c.on_child_gone()).ok);
    }

    #[test]
    fn success_only_comes_from_a_success_frame() {
        // Nothing but the frame yields ok: true, in any phase.
        let mut c = Conversation::new("c");
        assert!(!as_result(c.on_cancel()).ok);
        let mut c = Conversation::new("c");
        assert!(!as_result(c.on_child_gone()).ok);
        let mut c = Conversation::new("c");
        assert!(!as_result(c.on_protocol_error()).ok);
        let mut c = Conversation::new("c");
        assert!(!as_result(c.on_frame(result(false))).ok);
        let mut c = Conversation::new("c");
        assert!(as_result(c.on_frame(result(true))).ok);
        // Prompts alone never end it.
        let mut c = Conversation::new("c");
        assert!(matches!(c.on_frame(prompt(0)), Some(Output::Prompt(_))));
        assert!(!c.is_done());
    }

    #[test]
    fn success_while_a_prompt_waits_is_a_failure() {
        let mut c = ready_for_answer();
        let r = as_result(c.on_frame(result(true)));
        assert!(!r.ok);
        assert_eq!(r.reason.as_deref(), Some(REASON_PROTOCOL));
        // A failure in the same place is reported as the helper said it.
        let mut c = ready_for_answer();
        let r = as_result(c.on_frame(ChildFrame::Result(ResultFrame {
            ok: false,
            pam_status: 7,
            message: Some("Authentication failure".into()),
        })));
        assert!(!r.ok);
        assert_eq!(r.reason.as_deref(), Some("Authentication failure"));
    }

    #[test]
    fn a_second_prompt_before_the_answer_is_a_protocol_error() {
        let mut c = ready_for_answer();
        let r = as_result(c.on_frame(prompt(1)));
        assert!(!r.ok);
        assert!(c.is_done());
    }

    #[test]
    fn cancel_reports_a_failure() {
        let mut c = ready_for_answer();
        let r = as_result(c.on_cancel());
        assert!(!r.ok);
        assert_eq!(r.reason.as_deref(), Some(REASON_CANCELLED));
    }

    #[test]
    fn conversations_run_side_by_side_without_crosstalk() {
        let mut all = Conversations::new();
        let a = all.begin().unwrap();
        let b = all.begin().unwrap();
        assert_ne!(a, b);
        all.on_frame(&a, prompt(0));
        all.on_frame(&b, prompt(0));

        // An answer for one does not touch the other.
        assert!(all.on_response(&a, 0).is_ok());
        assert_eq!(all.on_response(&a, 0), Err(RespondError::NotWaiting));
        assert!(all.on_response(&b, 0).is_ok());

        // One ends; the other goes on.
        let r = as_result(all.on_frame(&a, result(true)));
        assert_eq!(r.conversation_id, a);
        assert!(!all.contains(&a));
        assert!(all.contains(&b));
        assert!(matches!(
            all.on_frame(&b, prompt(1)),
            Some(Output::Prompt(_))
        ));
        let r = as_result(all.on_cancel(&b));
        assert_eq!(r.conversation_id, b);
        assert!(all.is_empty());
    }

    #[test]
    fn events_for_an_ended_or_unknown_conversation_do_nothing() {
        let mut all = Conversations::new();
        let id = all.begin().unwrap();
        as_result(all.on_child_gone(&id));
        assert_eq!(all.on_frame(&id, result(true)), None);
        assert_eq!(all.on_cancel(&id), None);
        assert_eq!(all.on_child_gone(&id), None);
        assert_eq!(all.on_protocol_error(&id), None);
        assert_eq!(
            all.on_response(&id, 0),
            Err(RespondError::UnknownConversation)
        );
        assert_eq!(
            all.on_response("never-started", 0),
            Err(RespondError::UnknownConversation)
        );
    }

    #[test]
    fn the_number_of_conversations_is_capped_and_frees_up() {
        let mut all = Conversations::new();
        let ids: Vec<String> = (0..MAX_CONVERSATIONS)
            .map(|_| all.begin().unwrap())
            .collect();
        assert_eq!(all.begin(), Err(BeginError::TooMany));
        all.on_cancel(&ids[0]);
        assert!(all.begin().is_ok());
    }

    #[test]
    fn conversation_ids_are_never_reused() {
        let mut seen = HashSet::new();
        // Two registries share the one counter, and ending a conversation frees no id.
        let mut one = Conversations::new();
        let mut two = Conversations::new();
        for _ in 0..200 {
            for all in [&mut one, &mut two] {
                let id = all.begin().unwrap();
                assert!(seen.insert(id.clone()), "{id} given out twice");
                all.on_cancel(&id);
            }
        }
        assert_eq!(seen.len(), 400);
    }

    #[test]
    fn conversation_ids_stay_unique_across_threads() {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut all = Conversations::new();
                    (0..100)
                        .map(|_| {
                            let id = all.begin().unwrap();
                            all.on_cancel(&id);
                            id
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut seen = HashSet::new();
        for h in handles {
            for id in h.join().unwrap() {
                assert!(seen.insert(id));
            }
        }
        assert_eq!(seen.len(), 400);
    }

    #[test]
    fn prompt_id_counter_does_not_overflow() {
        let mut s = state("c");
        reduce(&mut s, Event::Begun);
        reduce(&mut s, Event::PromptReceived(u32::MAX));
        assert_eq!(s.next_prompt_id, u32::MAX);
    }
}
