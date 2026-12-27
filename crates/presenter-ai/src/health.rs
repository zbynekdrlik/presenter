//! The AI's state for `/healthz`, which every open page and the deploy ask
//! all the time: it must answer at once and must not ask the provider for each
//! of them.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Health {
    pub connected: bool,
    pub error: Option<String>,
    pub model: String,
}

impl Health {
    /// Nobody has asked the provider yet.
    pub fn unknown() -> Self {
        Self::down("AI status not yet available")
    }

    fn down(error: &str) -> Self {
        Self {
            connected: false,
            error: Some(error.to_string()),
            model: String::new(),
        }
    }
}

/// The last known state. An old one is still answered, while a new one is
/// looked for beside the request, one look at a time.
pub struct HealthCache {
    fresh_for: Duration,
    known: Mutex<Option<(Health, Instant)>>,
    looking: AtomicBool,
}

impl Default for HealthCache {
    fn default() -> Self {
        Self::fresh_for(Duration::from_secs(30))
    }
}

impl HealthCache {
    fn fresh_for(fresh_for: Duration) -> Self {
        Self {
            fresh_for,
            known: Mutex::default(),
            looking: AtomicBool::new(false),
        }
    }

    /// `look` finds the state out; its `None` = could not be found out.
    pub async fn read<Fut>(self: &Arc<Self>, look: impl FnOnce() -> Fut) -> Health
    where
        Fut: Future<Output = Option<Health>> + Send + 'static,
    {
        let known = self.known().clone();
        if let Some((health, at)) = &known {
            if at.elapsed() < self.fresh_for {
                return health.clone();
            }
        }
        if self.looking.swap(true, Ordering::AcqRel) {
            return known.map_or_else(Health::unknown, |(health, _)| health);
        }
        let look = Look(Arc::clone(self)).run(look());
        match known {
            Some((health, _)) => {
                tokio::spawn(look);
                health
            }
            None => look.await,
        }
    }

    fn known(&self) -> MutexGuard<'_, Option<(Health, Instant)>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The one look; the next may start when it is dropped, however it ends.
struct Look(Arc<HealthCache>);

impl Look {
    /// A failed look counts as a look too, or every request would start one
    /// while the provider is down.
    async fn run(self, found: impl Future<Output = Option<Health>>) -> Health {
        let found = found.await;
        let mut known = self.0.known();
        let before = known.take().map(|(health, _)| health);
        let health = found
            .or(before)
            .unwrap_or_else(|| Health::down("AI status check failed"));
        *known = Some((health.clone(), Instant::now()));
        health
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        self.0.looking.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Counts the looks; each finds the next of `finds`, the last one again.
    struct Finder {
        cache: Arc<HealthCache>,
        looks: Arc<AtomicUsize>,
        finds: Vec<Option<&'static str>>,
    }

    impl Finder {
        fn new(fresh_ms: u64, finds: &[Option<&'static str>]) -> Self {
            Self {
                cache: Arc::new(HealthCache::fresh_for(Duration::from_millis(fresh_ms))),
                looks: Arc::default(),
                finds: finds.to_vec(),
            }
        }

        /// The model it answers with, or the error.
        async fn read(&self) -> String {
            let (looks, finds) = (Arc::clone(&self.looks), self.finds.clone());
            let health = self
                .cache
                .read(|| async move {
                    let look = looks.fetch_add(1, Ordering::SeqCst);
                    let model = finds[look.min(finds.len() - 1)]?;
                    Some(Health {
                        connected: true,
                        error: None,
                        model: model.to_string(),
                    })
                })
                .await;
            health.error.unwrap_or(health.model)
        }

        fn looks(&self) -> usize {
            self.looks.load(Ordering::SeqCst)
        }
    }

    async fn pass(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    #[tokio::test]
    async fn a_fresh_state_is_not_looked_for_again() {
        let finder = Finder::new(60_000, &[Some("a"), Some("b")]);
        assert_eq!(finder.read().await, "a");
        assert_eq!(finder.read().await, "a");
        assert_eq!(finder.looks(), 1);
    }

    #[tokio::test]
    async fn an_old_state_is_answered_and_a_new_one_looked_for() {
        let finder = Finder::new(20, &[Some("a"), Some("b")]);
        assert_eq!(finder.read().await, "a");
        pass(40).await;
        assert_eq!(finder.read().await, "a", "at once, the old one");
        pass(10).await;
        assert_eq!(finder.read().await, "b");
    }

    #[tokio::test]
    async fn a_failed_look_keeps_the_state_and_waits_its_time() {
        let finder = Finder::new(100, &[Some("a"), None]);
        assert_eq!(finder.read().await, "a");
        pass(130).await;
        assert_eq!(finder.read().await, "a");
        pass(20).await;
        assert_eq!(finder.looks(), 2, "the failing one ran");
        for _ in 0..4 {
            assert_eq!(finder.read().await, "a");
            pass(5).await;
        }
        assert_eq!(finder.looks(), 2, "and the next waits its time");
    }

    #[tokio::test]
    async fn a_failed_first_look_is_answered_as_a_failure() {
        let finder = Finder::new(60_000, &[None]);
        assert_eq!(finder.read().await, "AI status check failed");
        assert_eq!(finder.read().await, "AI status check failed");
        assert_eq!(finder.looks(), 1);
    }

    #[tokio::test]
    async fn one_look_at_a_time_and_a_dropped_one_lets_the_next_go() {
        let cache = Arc::new(HealthCache::default());
        let first = tokio::spawn({
            let cache = Arc::clone(&cache);
            async move { cache.read(std::future::pending).await }
        });
        pass(10).await;
        let meanwhile = cache.read(|| async { None }).await;
        assert_eq!(meanwhile, Health::unknown());
        first.abort();
        assert!(first.await.is_err());
        let after = cache.read(|| async { None }).await;
        assert_eq!(after, Health::down("AI status check failed"));
    }

    #[test]
    fn the_error_is_always_in_the_json() {
        let health = Health {
            connected: true,
            error: None,
            model: "m".into(),
        };
        assert_eq!(
            serde_json::to_value(health).unwrap(),
            serde_json::json!({"connected": true, "error": null, "model": "m"})
        );
    }
}
