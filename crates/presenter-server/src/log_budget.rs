//! A budget for INFO lines that outside events trigger (OSC notes, AbleSet
//! song changes; #1010): enough for every real service, bounded when a stuck
//! sender repeats itself.

use std::time::Duration;

use tokio::time::Instant;

const WINDOW: Duration = Duration::from_secs(10);
const LINES_PER_WINDOW: u32 = 20;

#[derive(Debug, Default)]
pub(crate) struct LogBudget {
    window_start: Option<Instant>,
    used: u32,
    suppressed: u64,
}

impl LogBudget {
    /// `Some(lines suppressed since the last one)` = log this line, `None` =
    /// the budget of this window is used up.
    pub(crate) fn allow(&mut self, now: Instant) -> Option<u64> {
        let in_window = self
            .window_start
            .is_some_and(|start| now.duration_since(start) < WINDOW);
        if !in_window {
            self.window_start = Some(now);
            self.used = 0;
        }
        if self.used >= LINES_PER_WINDOW {
            self.suppressed = self.suppressed.saturating_add(1);
            return None;
        }
        self.used += 1;
        Some(std::mem::take(&mut self.suppressed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_window_has_a_fixed_number_of_lines_and_counts_the_rest() {
        let mut budget = LogBudget::default();
        for line in 0..LINES_PER_WINDOW {
            assert_eq!(budget.allow(Instant::now()), Some(0), "line {line}");
        }
        for _ in 0..7 {
            assert_eq!(budget.allow(Instant::now()), None);
        }
        tokio::time::advance(WINDOW).await;
        assert_eq!(budget.allow(Instant::now()), Some(7));
        assert_eq!(budget.allow(Instant::now()), Some(0));
    }
}
