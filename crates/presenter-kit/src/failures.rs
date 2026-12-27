//! How a thing that keeps failing is tried again and logged. A device that is
//! off for a night once wrote 163,943 identical lines (#484).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// The pause after the `failures`-th failure in a row: `first`, twice as long
/// each time, never more than `longest`. Nothing failed: no pause.
pub fn retry_pause(first: Duration, failures: u32, longest: Duration) -> Duration {
    let Some(doublings) = failures.checked_sub(1) else {
        return Duration::ZERO;
    };
    let factor = 2_u32.saturating_pow(doublings);
    first.saturating_mul(factor).min(longest)
}

/// Whether the `count`-th repeat of the same thing is logged: the 1st and every
/// power of two, so N repeats are about log2(N) lines.
pub fn worth_a_line(count: impl Into<u64>) -> bool {
    count.into().is_power_of_two()
}

/// The failures in a row of one read that others poll: said when they are
/// [`worth_a_line`], and once more when the read works again.
#[derive(Debug, Default)]
pub struct FailureStreak(AtomicU32);

impl FailureStreak {
    pub const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// Count one more failure: `Some(how many)` when this one is to be said.
    pub fn failed(&self) -> Option<u32> {
        let streak = self.0.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        worth_a_line(streak).then_some(streak)
    }

    /// A good read: `Some(failures)` when it ends a streak.
    pub fn recovered(&self) -> Option<u32> {
        let failed = self.0.swap(0, Ordering::Relaxed);
        (failed > 0).then_some(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_doubles_up_to_the_longest() {
        let (first, longest) = (Duration::from_millis(500), Duration::from_secs(60));
        let pause = |failures| retry_pause(first, failures, longest).as_millis();
        assert_eq!(pause(0), 0, "nothing failed");
        let pauses: Vec<u128> = (1..=9).map(pause).collect();
        assert_eq!(
            pauses,
            [500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000]
        );
        assert_eq!(pause(33), 60_000);
        assert_eq!(pause(u32::MAX), 60_000);
    }

    #[test]
    fn a_long_streak_is_a_few_lines() {
        let said: Vec<u32> = (0..=17).filter(|count| worth_a_line(*count)).collect();
        assert_eq!(said, [1, 2, 4, 8, 16]);
        let lines = (0..100_000_u32).filter(|count| worth_a_line(*count));
        assert_eq!(lines.count(), 17);
    }

    #[test]
    fn a_failing_read_is_said_and_its_end_is_said_once() {
        let streak = FailureStreak::new();
        assert_eq!(streak.recovered(), None, "no streak, nothing to end");
        let said: Vec<u32> = (0..17).filter_map(|_| streak.failed()).collect();
        assert_eq!(said, [1, 2, 4, 8, 16]);
        assert_eq!(streak.recovered(), Some(17));
        assert_eq!(streak.recovered(), None);
        assert_eq!(streak.failed(), Some(1), "a new streak starts over");
    }
}
