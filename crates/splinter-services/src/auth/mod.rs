//! PAM conversations for the lock screen.
//!
//! Spec: `docs/services.md`. This module holds the pure half: the frame codec between the
//! service and its PAM helper process ([`proto`]) and the conversation state machine
//! ([`reducer`]). The service that forks the helper and talks to the bus builds on them.

pub mod proto;
pub mod reducer;
