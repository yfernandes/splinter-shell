//! When the event loop next has something to do: JS timers, retries of failing hooks, and
//! frame callbacks.

use std::time::Duration;

/// How long a failing hook waits before its first retry. Doubles with each failure.
const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(30);

/// Holds back one of a page's hooks while it fails. A hook that throws may have asked to be
/// called again at once, or have left its old request in place, which would keep the loop awake.
#[derive(Default)]
pub(crate) struct Backoff {
    failures: u32,
    not_before: Duration,
}

impl Backoff {
    /// Record a call that ended at `now`.
    pub fn ran(&mut self, now: Duration, failed: bool) {
        if !failed {
            *self = Self::default();
            return;
        }
        let retry = FIRST_RETRY * 2u32.pow(self.failures.min(10));
        self.failures = self.failures.saturating_add(1);
        self.not_before = now + retry.min(LAST_RETRY);
    }

    /// When to make a call that JS wants at `wake`.
    pub fn due(&self, wake: Duration) -> Duration {
        wake.max(self.not_before)
    }

    pub fn allows(&self, now: Duration) -> bool {
        now >= self.not_before
    }

    /// When to try again, if the last call failed.
    pub fn retry_at(&self) -> Option<Duration> {
        (self.failures > 0).then_some(self.not_before)
    }
}

/// Whether the surface has asked for a frame callback that hasn't arrived. The request takes
/// effect with the next commit, so every one must be followed by a commit.
#[derive(Default)]
pub(crate) struct FrameCallback {
    pending: bool,
}

impl FrameCallback {
    pub fn is_pending(&self) -> bool {
        self.pending
    }

    /// Whether to ask the compositor for one. Never asks for a second: each would go on
    /// asking for its own successor, and an animation would run its frames twice.
    #[must_use]
    pub fn request(&mut self) -> bool {
        !std::mem::replace(&mut self.pending, true)
    }

    pub fn arrived(&mut self) {
        self.pending = false;
    }
}

/// The time from `now` to the earliest deadline. `None` means sleep until something happens.
pub(crate) fn loop_timeout(
    deadlines: impl IntoIterator<Item = Duration>,
    now: Duration,
) -> Option<Duration> {
    Some(deadlines.into_iter().min()?.saturating_sub(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn the_loop_sleeps_until_the_earliest_deadline() {
        assert_eq!(loop_timeout([], ms(5)), None);
        assert_eq!(loop_timeout([ms(30), ms(20)], ms(5)), Some(ms(15)));
        assert_eq!(loop_timeout([ms(3)], ms(5)), Some(Duration::ZERO));
    }

    #[test]
    fn a_failing_hook_is_retried_less_and_less_often() {
        let mut backoff = Backoff::default();
        let mut now = ms(10);
        let mut waits = Vec::new();
        for _ in 0..12 {
            backoff.ran(now, true);
            // Whatever deadline it asked for.
            let due = backoff.due(now);
            assert_eq!(backoff.retry_at(), Some(due));
            assert!(!backoff.allows(now));
            waits.push(due - now);
            now = due;
        }
        assert_eq!(waits[..3], [ms(100), ms(200), ms(400)]);
        assert_eq!(waits[11], LAST_RETRY);
    }

    #[test]
    fn a_working_hook_is_never_held_back() {
        let mut backoff = Backoff::default();
        backoff.ran(ms(10), false);
        assert_eq!(backoff.due(ms(10)), ms(10));

        backoff.ran(ms(10), true);
        backoff.ran(ms(110), false);
        assert_eq!(backoff.due(ms(111)), ms(111));
        assert!(backoff.allows(ms(110)));
        assert_eq!(backoff.retry_at(), None);
    }

    /// A resize paints at once, in the middle of an animation.
    #[test]
    fn painting_early_does_not_ask_for_a_second_callback() {
        let mut callback = FrameCallback::default();
        assert!(callback.request());
        assert!(!callback.request(), "painted by a configure");
        callback.arrived();
        assert!(callback.request());
    }
}
