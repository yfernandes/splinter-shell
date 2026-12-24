//! Pure polkit request state machine: no I/O, no async, no D-Bus.
//!
//! Port of `zig-shell/src/services/auth/polkit_reducer.zig`. The zig reducer only modelled one
//! request; the queue (one session at a time), duplicate cookies and the failure paths lived in
//! the service glue, untested. They are here so they can be tested, and W3-12 only has to
//! carry out the returned [`Effect`]s.
//!
//! Phases of one request:
//!
//! ```text
//! Pending --start--> Active --prompt--> Prompting --respond--> Active
//!    \________________\_______________________\__ end (any of: completed, failed, cancelled)
//! ```
//!
//! Rules:
//!
//! - Requests start one at a time, in arrival order. Whenever a request ends, in any way, the
//!   next queued one starts.
//! - Every request produces exactly one `Completed` effect, and nothing is emitted for it after
//!   that: its entry is removed, so later input for the same id is an unknown id and is ignored.
//! - `ok` is `true` only for [`Input::SessionCompleted`] with `gained: true`. Cancelling, a
//!   failed start and a helper that went away all complete with `ok: false`.
//! - A response is accepted only for the prompt currently waiting. It is accepted once: the
//!   request goes back to `Active` and a second answer to the same prompt is refused.
//! - The reducer never sees the secret. [`Reducer::respond`] only says "accept, forward it"
//!   ([`Effect::ForwardResponse`]); the caller moves the response straight to the session.
//! - Failure when the helper reports it did not authenticate: zig publishes `completed` with
//!   `ok: false` and starts the next request. There is no new attempt inside the same request
//!   (the helper itself asks for another password with a new prompt if polkit wants one). Same here.
//!
//! The request id is the polkit cookie, which authorises answering the request, so [`RequestId`]
//! never prints it.

use std::fmt;

/// Zig kept at most 8 requests; a flood of requests is not something to queue forever.
pub const MAX_REQUESTS: usize = 8;

/// The polkit cookie of a request. `Debug` is redacted on purpose; there is no `Display`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RequestId(String);

impl RequestId {
    pub fn new(cookie: impl Into<String>) -> Self {
        Self(cookie.into())
    }

    /// The raw cookie, for the wire payloads only. Never log it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RequestId(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// In the queue, no session yet.
    Pending,
    /// Session running, waiting for the first prompt or the end.
    Active,
    /// The session asked for input and waits for the user.
    Prompting { prompt_id: u32 },
}

/// Something that happened to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The session asked the user a question.
    Prompt { id: RequestId, prompt_id: u32 },
    /// The session finished by itself. `gained` is polkit's own verdict.
    SessionCompleted { id: RequestId, gained: bool },
    /// The session could not start, or the helper went away without a verdict.
    SessionFailed(RequestId),
    /// The user dismissed the dialog (`polkit.cancel`).
    UserCancelled(RequestId),
    /// polkit called `CancelAuthentication`.
    DaemonCancelled(RequestId),
}

/// What the caller has to do. Effects come in the order they must be carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Publish `polkit.request` (also for requests that wait in the queue, like zig).
    PublishRequest(RequestId),
    /// Start the authentication session for this request.
    StartSession(RequestId),
    /// Publish `polkit.prompt`.
    PublishPrompt { id: RequestId, prompt_id: u32 },
    /// Hand the user's response to the session. Wipe it afterwards.
    ForwardResponse(RequestId),
    /// Tear down the running session of a request that was cancelled.
    CancelSession(RequestId),
    /// Publish `polkit.completed`. The last effect of this request.
    Completed { id: RequestId, ok: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArriveError {
    /// That cookie is already queued or running. The second call is refused.
    Duplicate,
    /// [`MAX_REQUESTS`] requests are already waiting.
    QueueFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RespondError {
    UnknownRequest,
    /// The request exists but no prompt is waiting (not started, or already answered).
    NotPrompting,
    WrongPrompt,
}

impl RespondError {
    /// Text for `PolkitRespondReply.error`. Never contains the id or the response.
    pub fn message(self) -> &'static str {
        match self {
            Self::UnknownRequest => "unknown request",
            Self::NotPrompting => "not waiting for a response",
            Self::WrongPrompt => "wrong prompt_id",
        }
    }
}

struct Entry {
    id: RequestId,
    phase: Phase,
}

#[derive(Default)]
pub struct Reducer {
    // Arrival order. At most one entry is not `Pending`.
    entries: Vec<Entry>,
}

impl fmt::Debug for Reducer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reducer")
            .field("requests", &self.entries.len())
            .finish()
    }
}

impl Reducer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn phase(&self, id: &RequestId) -> Option<Phase> {
        self.entries.iter().find(|e| &e.id == id).map(|e| e.phase)
    }

    /// Whether the session of this request is running, so its `info` and `error` messages
    /// are worth publishing. They carry no state, so they do not go through [`Input`].
    pub fn is_running(&self, id: &RequestId) -> bool {
        matches!(
            self.phase(id),
            Some(Phase::Active | Phase::Prompting { .. })
        )
    }

    /// A request arrived from polkit.
    pub fn arrive(&mut self, id: RequestId) -> Result<Vec<Effect>, ArriveError> {
        if self.phase(&id).is_some() {
            return Err(ArriveError::Duplicate);
        }
        if self.entries.len() >= MAX_REQUESTS {
            return Err(ArriveError::QueueFull);
        }
        self.entries.push(Entry {
            id: id.clone(),
            phase: Phase::Pending,
        });
        let mut effects = vec![Effect::PublishRequest(id)];
        self.start_next(&mut effects);
        Ok(effects)
    }

    /// The user answered a prompt. Only checks and moves the phase; the response itself
    /// never enters the reducer. On success, forward it to the session.
    pub fn respond(&mut self, id: &RequestId, prompt_id: u32) -> Result<Vec<Effect>, RespondError> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| &e.id == id)
            .ok_or(RespondError::UnknownRequest)?;
        match entry.phase {
            Phase::Prompting { prompt_id: waiting } if waiting == prompt_id => {
                entry.phase = Phase::Active;
                Ok(vec![Effect::ForwardResponse(id.clone())])
            }
            Phase::Prompting { .. } => Err(RespondError::WrongPrompt),
            Phase::Pending | Phase::Active => Err(RespondError::NotPrompting),
        }
    }

    /// Apply any input other than an arrival or a response. Input for an unknown or already ended request is ignored.
    pub fn apply(&mut self, input: Input) -> Vec<Effect> {
        let mut effects = Vec::new();
        match input {
            Input::Prompt { id, prompt_id } => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id)
                    && matches!(entry.phase, Phase::Active | Phase::Prompting { .. })
                {
                    entry.phase = Phase::Prompting { prompt_id };
                    effects.push(Effect::PublishPrompt { id, prompt_id });
                }
            }
            Input::SessionCompleted { id, gained } => {
                // Only a running session can have a verdict; a queued request has no session,
                // so a stray "success" for it must not be believed.
                if self.is_running(&id) {
                    self.end(&id, gained, false, &mut effects);
                }
            }
            Input::SessionFailed(id) => {
                // Also covers a start that failed: the request was marked running just before.
                if self.phase(&id).is_some() {
                    let running = self.is_running(&id);
                    self.end(&id, false, running, &mut effects);
                }
            }
            Input::UserCancelled(id) | Input::DaemonCancelled(id) => {
                if let Some(phase) = self.phase(&id) {
                    let running = phase != Phase::Pending;
                    self.end(&id, false, running, &mut effects);
                }
            }
        }
        effects
    }

    // Removes the request, emits its single `Completed`, then starts the next one.
    fn end(&mut self, id: &RequestId, ok: bool, cancel_session: bool, effects: &mut Vec<Effect>) {
        self.entries.retain(|e| &e.id != id);
        if cancel_session {
            effects.push(Effect::CancelSession(id.clone()));
        }
        effects.push(Effect::Completed { id: id.clone(), ok });
        self.start_next(effects);
    }

    fn start_next(&mut self, effects: &mut Vec<Effect>) {
        if self.entries.iter().any(|e| e.phase != Phase::Pending) {
            return;
        }
        if let Some(entry) = self.entries.first_mut() {
            entry.phase = Phase::Active;
            effects.push(Effect::StartSession(entry.id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> RequestId {
        RequestId::new(s)
    }

    fn start(r: &mut Reducer, s: &str) -> Vec<Effect> {
        r.arrive(id(s)).unwrap()
    }

    fn prompt(r: &mut Reducer, s: &str, p: u32) -> Vec<Effect> {
        r.apply(Input::Prompt {
            id: id(s),
            prompt_id: p,
        })
    }

    fn done(s: &str, ok: bool) -> Effect {
        Effect::Completed { id: id(s), ok }
    }

    fn completed_count(effects: &[Effect], s: &str) -> usize {
        effects
            .iter()
            .filter(|e| matches!(e, Effect::Completed { id: i, .. } if i == &id(s)))
            .count()
    }

    // Ports of the nine zig tests.

    #[test]
    fn pending_to_active_when_session_starts() {
        let mut r = Reducer::new();
        assert_eq!(
            start(&mut r, "c1"),
            vec![
                Effect::PublishRequest(id("c1")),
                Effect::StartSession(id("c1"))
            ]
        );
        assert_eq!(r.phase(&id("c1")), Some(Phase::Active));
    }

    #[test]
    fn active_to_prompting_records_prompt_id() {
        let mut r = Reducer::new();
        start(&mut r, "c2");
        let fx = prompt(&mut r, "c2", 7);
        assert_eq!(
            fx,
            vec![Effect::PublishPrompt {
                id: id("c2"),
                prompt_id: 7
            }]
        );
        assert_eq!(r.phase(&id("c2")), Some(Phase::Prompting { prompt_id: 7 }));
    }

    #[test]
    fn response_returns_to_active_and_clears_prompt() {
        let mut r = Reducer::new();
        start(&mut r, "c3");
        prompt(&mut r, "c3", 0);
        assert_eq!(
            r.respond(&id("c3"), 0),
            Ok(vec![Effect::ForwardResponse(id("c3"))])
        );
        assert_eq!(r.phase(&id("c3")), Some(Phase::Active));
    }

    #[test]
    fn active_completed_is_done() {
        let mut r = Reducer::new();
        start(&mut r, "c4");
        let fx = r.apply(Input::SessionCompleted {
            id: id("c4"),
            gained: true,
        });
        assert_eq!(fx, vec![done("c4", true)]);
        assert!(r.is_empty());
    }

    #[test]
    fn prompting_completed_is_done() {
        let mut r = Reducer::new();
        start(&mut r, "c5");
        prompt(&mut r, "c5", 0);
        let fx = r.apply(Input::SessionCompleted {
            id: id("c5"),
            gained: false,
        });
        assert_eq!(fx, vec![done("c5", false)]);
        assert!(r.is_empty());
    }

    #[test]
    fn pending_cancelled_is_done_without_touching_a_session() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        start(&mut r, "c6");
        let fx = r.apply(Input::UserCancelled(id("c6")));
        assert_eq!(fx, vec![done("c6", false)]);
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn prompting_cancelled_is_done_and_stops_the_session() {
        let mut r = Reducer::new();
        start(&mut r, "c7");
        prompt(&mut r, "c7", 0);
        let fx = r.apply(Input::UserCancelled(id("c7")));
        assert_eq!(fx, vec![Effect::CancelSession(id("c7")), done("c7", false)]);
        assert!(r.is_empty());
    }

    #[test]
    fn done_ignores_further_input() {
        let mut r = Reducer::new();
        start(&mut r, "c8");
        r.apply(Input::SessionCompleted {
            id: id("c8"),
            gained: true,
        });
        for input in [
            Input::SessionCompleted {
                id: id("c8"),
                gained: true,
            },
            Input::SessionFailed(id("c8")),
            Input::UserCancelled(id("c8")),
            Input::DaemonCancelled(id("c8")),
            Input::Prompt {
                id: id("c8"),
                prompt_id: 1,
            },
        ] {
            assert_eq!(r.apply(input), vec![]);
        }
        assert_eq!(r.respond(&id("c8"), 1), Err(RespondError::UnknownRequest));
    }

    #[test]
    fn multi_prompt_sequence() {
        let mut r = Reducer::new();
        start(&mut r, "c9");
        prompt(&mut r, "c9", 0);
        r.respond(&id("c9"), 0).unwrap();
        prompt(&mut r, "c9", 1);
        assert_eq!(r.phase(&id("c9")), Some(Phase::Prompting { prompt_id: 1 }));
        r.respond(&id("c9"), 1).unwrap();
        assert_eq!(r.phase(&id("c9")), Some(Phase::Active));
    }

    // Queue behaviour, which zig had only in the untested service.

    #[test]
    fn queued_requests_start_one_at_a_time() {
        let mut r = Reducer::new();
        assert!(start(&mut r, "a").contains(&Effect::StartSession(id("a"))));
        for s in ["b", "c"] {
            // Announced, but no session while another request runs.
            assert_eq!(start(&mut r, s), vec![Effect::PublishRequest(id(s))]);
            assert_eq!(r.phase(&id(s)), Some(Phase::Pending));
        }
        let fx = r.apply(Input::SessionCompleted {
            id: id("a"),
            gained: true,
        });
        assert_eq!(fx, vec![done("a", true), Effect::StartSession(id("b"))]);
        assert_eq!(r.phase(&id("c")), Some(Phase::Pending));
        let fx = r.apply(Input::SessionCompleted {
            id: id("b"),
            gained: false,
        });
        assert_eq!(fx, vec![done("b", false), Effect::StartSession(id("c"))]);
    }

    #[test]
    fn next_starts_after_every_kind_of_end() {
        let ends = [
            Input::SessionCompleted {
                id: id("a"),
                gained: true,
            },
            Input::SessionCompleted {
                id: id("a"),
                gained: false,
            },
            Input::SessionFailed(id("a")),
            Input::UserCancelled(id("a")),
            Input::DaemonCancelled(id("a")),
        ];
        for end in ends {
            let mut r = Reducer::new();
            start(&mut r, "a");
            start(&mut r, "b");
            let fx = r.apply(end.clone());
            assert_eq!(completed_count(&fx, "a"), 1, "{end:?}");
            assert_eq!(fx.last(), Some(&Effect::StartSession(id("b"))), "{end:?}");
            assert_eq!(r.phase(&id("b")), Some(Phase::Active));
        }
    }

    #[test]
    fn cancelling_the_active_request_stops_its_session_first() {
        for end in [
            Input::UserCancelled(id("a")),
            Input::DaemonCancelled(id("a")),
        ] {
            let mut r = Reducer::new();
            start(&mut r, "a");
            start(&mut r, "b");
            let fx = r.apply(end);
            assert_eq!(
                fx,
                vec![
                    Effect::CancelSession(id("a")),
                    done("a", false),
                    Effect::StartSession(id("b"))
                ]
            );
        }
    }

    #[test]
    fn cancelling_a_queued_request_keeps_the_active_one_running() {
        for end in [
            Input::UserCancelled(id("b")),
            Input::DaemonCancelled(id("b")),
        ] {
            let mut r = Reducer::new();
            start(&mut r, "a");
            start(&mut r, "b");
            start(&mut r, "c");
            assert_eq!(r.apply(end), vec![done("b", false)]);
            assert_eq!(r.phase(&id("a")), Some(Phase::Active));
            // c is next in line, behind a.
            let fx = r.apply(Input::SessionCompleted {
                id: id("a"),
                gained: true,
            });
            assert_eq!(fx, vec![done("a", true), Effect::StartSession(id("c"))]);
        }
    }

    #[test]
    fn duplicate_cookie_is_refused_and_changes_nothing() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        start(&mut r, "b");
        prompt(&mut r, "a", 3);
        assert_eq!(r.arrive(id("a")), Err(ArriveError::Duplicate));
        assert_eq!(r.arrive(id("b")), Err(ArriveError::Duplicate));
        assert_eq!(r.len(), 2);
        assert_eq!(r.phase(&id("a")), Some(Phase::Prompting { prompt_id: 3 }));
        assert_eq!(r.phase(&id("b")), Some(Phase::Pending));
    }

    #[test]
    fn a_cookie_can_be_used_again_after_its_request_ended() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        r.apply(Input::UserCancelled(id("a")));
        assert!(start(&mut r, "a").contains(&Effect::StartSession(id("a"))));
    }

    #[test]
    fn the_queue_is_bounded() {
        let mut r = Reducer::new();
        for i in 0..MAX_REQUESTS {
            start(&mut r, &format!("c{i}"));
        }
        assert_eq!(r.arrive(id("extra")), Err(ArriveError::QueueFull));
        assert_eq!(r.len(), MAX_REQUESTS);
    }

    #[test]
    fn unknown_request_input_is_ignored() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        for input in [
            Input::SessionCompleted {
                id: id("zz"),
                gained: true,
            },
            Input::SessionFailed(id("zz")),
            Input::UserCancelled(id("zz")),
            Input::DaemonCancelled(id("zz")),
            Input::Prompt {
                id: id("zz"),
                prompt_id: 0,
            },
        ] {
            assert_eq!(r.apply(input), vec![]);
        }
        assert_eq!(r.phase(&id("a")), Some(Phase::Active));
    }

    #[test]
    fn success_is_believed_only_for_a_running_session() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        start(&mut r, "b");
        // b has no session yet, so a verdict for it is bogus.
        assert_eq!(
            r.apply(Input::SessionCompleted {
                id: id("b"),
                gained: true
            }),
            vec![]
        );
        assert_eq!(r.phase(&id("b")), Some(Phase::Pending));
        assert_eq!(
            r.apply(Input::Prompt {
                id: id("b"),
                prompt_id: 0
            }),
            vec![]
        );
        assert_eq!(r.phase(&id("b")), Some(Phase::Pending));
    }

    #[test]
    fn ok_is_never_true_unless_the_session_said_so() {
        let ends = [
            Input::SessionFailed(id("a")),
            Input::UserCancelled(id("a")),
            Input::DaemonCancelled(id("a")),
            Input::SessionCompleted {
                id: id("a"),
                gained: false,
            },
        ];
        for end in ends {
            let mut r = Reducer::new();
            start(&mut r, "a");
            prompt(&mut r, "a", 0);
            let fx = r.apply(end);
            assert!(fx.contains(&done("a", false)));
            assert!(
                !fx.iter()
                    .any(|e| matches!(e, Effect::Completed { ok: true, .. }))
            );
        }
    }

    #[test]
    fn helper_failure_completes_with_ok_false_and_moves_on() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        start(&mut r, "b");
        prompt(&mut r, "a", 0);
        let fx = r.apply(Input::SessionFailed(id("a")));
        assert_eq!(
            fx,
            vec![
                Effect::CancelSession(id("a")),
                done("a", false),
                Effect::StartSession(id("b"))
            ]
        );
    }

    #[test]
    fn response_for_wrong_or_answered_prompt_is_refused() {
        let mut r = Reducer::new();
        start(&mut r, "a");
        start(&mut r, "b");
        assert_eq!(r.respond(&id("a"), 0), Err(RespondError::NotPrompting));
        assert_eq!(r.respond(&id("b"), 0), Err(RespondError::NotPrompting));
        assert_eq!(r.respond(&id("zz"), 0), Err(RespondError::UnknownRequest));
        prompt(&mut r, "a", 4);
        assert_eq!(r.respond(&id("a"), 5), Err(RespondError::WrongPrompt));
        // A refused answer leaves the prompt waiting.
        assert_eq!(r.phase(&id("a")), Some(Phase::Prompting { prompt_id: 4 }));
        assert!(r.respond(&id("a"), 4).is_ok());
        // The same prompt cannot be answered twice.
        assert_eq!(r.respond(&id("a"), 4), Err(RespondError::NotPrompting));
        // A new prompt with the same number is a new question.
        prompt(&mut r, "a", 4);
        assert!(r.respond(&id("a"), 4).is_ok());
    }

    #[test]
    fn debug_output_never_shows_the_cookie() {
        let mut r = Reducer::new();
        let fx = r.arrive(id("secret-cookie")).unwrap();
        let shown = format!(
            "{fx:?} {fx:#?} {r:?} {:?} {:?} {:?}",
            id("secret-cookie"),
            Input::UserCancelled(id("secret-cookie")),
            RespondError::WrongPrompt
        );
        assert!(!shown.contains("secret-cookie"), "{shown}");
        assert!(!RespondError::WrongPrompt.message().contains("secret"));
    }
}
