//! The clock of the computer: which day it is and what repeats.

use std::future::Future;
use std::time::Duration;

use tokio::time::{interval_at, Instant, Interval, MissedTickBehavior};

/// Today where the server stands.
pub fn local_today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// The first tick at once, the next ones `every` after. A tick that came late
/// moves the next ones: work that took long is not followed by a burst.
pub fn ticker(every: Duration) -> Interval {
    ticker_after(Duration::ZERO, every)
}

/// The first tick after `first`.
pub fn ticker_after(first: Duration, every: Duration) -> Interval {
    let mut ticker = interval_at(Instant::now() + first, every);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker
}

/// `work` on `state` now and then every `period`, as long as the server runs.
/// The next one starts only after the last one ended.
pub fn every<S, W>(state: &S, period: Duration, work: fn(S) -> W)
where
    S: Clone + Send + Sync + 'static,
    W: Future<Output = ()> + Send + 'static,
{
    let state = state.clone();
    tokio::spawn(async move {
        let mut ticker = ticker(period);
        loop {
            ticker.tick().await;
            work(state.clone()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test(start_paused = true)]
    async fn a_late_tick_is_not_followed_by_a_burst() {
        let start = tokio::time::Instant::now();
        let mut tick = ticker(Duration::from_secs(1));
        tick.tick().await;
        assert_eq!(start.elapsed(), Duration::ZERO, "the first one at once");
        tokio::time::sleep(Duration::from_millis(3_500)).await;
        tick.tick().await;
        assert_eq!(start.elapsed().as_millis(), 3_500);
        tick.tick().await;
        assert_eq!(start.elapsed().as_millis(), 4_500);

        let start = tokio::time::Instant::now();
        let mut later = ticker_after(Duration::from_secs(9), Duration::from_secs(1));
        later.tick().await;
        assert_eq!(start.elapsed().as_secs(), 9);
    }

    #[tokio::test(start_paused = true)]
    async fn work_repeats_and_never_overlaps() {
        let runs = Arc::new(AtomicUsize::new(0));
        every(&runs, Duration::from_secs(10), |runs| async move {
            runs.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(15)).await;
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1, "at once");
        tokio::time::sleep(Duration::from_secs(13)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1, "the first one still runs");
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }
}
