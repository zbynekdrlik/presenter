//! What repeats by the clock.

use std::future::Future;
use std::time::Duration;

use tokio::time::{interval_at, Instant, Interval, MissedTickBehavior};

/// The first tick at once, the next ones `every` after. A tick that came late
/// moves the next ones: work that took long is not followed by a burst.
pub(crate) fn ticker(every: Duration) -> Interval {
    ticker_after(Duration::ZERO, every)
}

/// The first tick after `first`.
pub(crate) fn ticker_after(first: Duration, every: Duration) -> Interval {
    let mut ticker = interval_at(Instant::now() + first, every);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker
}

/// `work` on `state` now and then every `period`, as long as the server runs.
/// The next one starts only after the last one ended.
pub(crate) fn every<S, W>(state: &S, period: Duration, work: fn(S) -> W)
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
