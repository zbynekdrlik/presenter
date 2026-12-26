//! The log gate of a read that others poll (`.claude/rules/log-flood-backoff.md`):
//! a broken thing is said on the 1st failure and every power of two, then once
//! when it works again.

use std::sync::atomic::{AtomicU32, Ordering};

/// Consecutive failures of one read.
pub(crate) struct FailureStreak(AtomicU32);

impl FailureStreak {
    pub(crate) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// Count one more failure: `Some(streak)` when this one is to be said
    /// (the 1st and every power of two, ~log2(N)+1 lines for N).
    pub(crate) fn failed(&self) -> Option<u32> {
        let streak = self.0.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        streak.is_power_of_two().then_some(streak)
    }

    /// A good read: `Some(failures)` when it ends a streak.
    pub(crate) fn recovered(&self) -> Option<u32> {
        let failed = self.0.swap(0, Ordering::Relaxed);
        (failed > 0).then_some(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failing_read_is_said_on_the_first_failure_and_every_power_of_two() {
        let streak = FailureStreak::new();
        assert_eq!(streak.recovered(), None, "no streak, nothing to end");
        let said: Vec<u32> = (0..17).filter_map(|_| streak.failed()).collect();
        assert_eq!(said, vec![1, 2, 4, 8, 16]);
        assert_eq!(streak.recovered(), Some(17));
        assert_eq!(streak.recovered(), None, "said once");
        assert_eq!(streak.failed(), Some(1), "a new streak starts over");
    }
}
