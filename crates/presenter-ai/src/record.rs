//! What is remembered of the calls: how the last one ended, for the status,
//! and what each one cost, for the book.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::call::Usage;
use crate::redact::without_credentials;

/// Target of the one line every answered call leaves: `grep` it for the
/// spending.
pub(crate) const SPEND_LOG: &str = "presenter::ai::spend";

/// A failure nobody repeated is forgotten: an outage that passed must not keep
/// the AI "down" until somebody asks it something.
pub(crate) const FAILURE_COUNTS_FOR: Duration = Duration::from_secs(15 * 60);

/// A provider's error page can be long.
const TOLD_CHARS: usize = 200;

/// An answered call as the provider charged it.
#[derive(Debug, Clone, PartialEq)]
pub struct Paid {
    pub purpose: String,
    pub model: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub cost_usd: Option<f64>,
}

/// Where the paid calls are written down.
// `#[async_trait]` marks the method `#[must_use]`, and the boxed future it
// returns is already must-use.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait SpendBook: Send + Sync {
    async fn keep(&self, paid: Paid) -> anyhow::Result<()>;
}

/// One per server.
#[derive(Default)]
pub struct CallRecord {
    book: Option<Arc<dyn SpendBook>>,
    last_failure: Mutex<Option<(Instant, String)>>,
}

impl CallRecord {
    pub fn kept_in(book: Arc<dyn SpendBook>) -> Self {
        Self {
            book: Some(book),
            last_failure: Mutex::default(),
        }
    }

    pub(crate) fn failed(&self, error: &str) {
        let told = without_credentials(error)
            .chars()
            .take(TOLD_CHARS)
            .collect();
        *self.last_failure() = Some((Instant::now(), told));
    }

    pub(crate) fn answered(&self) {
        *self.last_failure() = None;
    }

    /// The last call's failure while it still counts (younger than `within`).
    pub(crate) fn failure(&self, within: Duration) -> Option<String> {
        let last = self.last_failure();
        let (at, told) = last.as_ref()?;
        (at.elapsed() < within).then(|| told.clone())
    }

    /// A row that cannot be written never fails the answer that was paid for.
    pub(crate) async fn charge(
        &self,
        purpose: String,
        model: &str,
        usage: Option<&Usage>,
        (took, finish): (Duration, Option<&str>),
    ) {
        let paid = Paid {
            purpose,
            model: model.to_string(),
            prompt_tokens: usage.and_then(|usage| usage.prompt_tokens),
            completion_tokens: usage.and_then(|usage| usage.completion_tokens),
            cost_usd: usage.and_then(|usage| usage.cost),
        };
        tracing::info!(
            target: SPEND_LOG,
            purpose = %paid.purpose,
            model,
            prompt_tokens = paid.prompt_tokens,
            completion_tokens = paid.completion_tokens,
            cost_usd = paid.cost_usd,
            ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
            finish,
            "AI call answered"
        );
        let Some(book) = &self.book else {
            return;
        };
        let purpose = paid.purpose.clone();
        if let Err(err) = book.keep(paid).await {
            tracing::warn!(target: SPEND_LOG, ?err, purpose, "AI call not stored");
        }
    }

    fn last_failure(&self) -> MutexGuard<'_, Option<(Instant, String)>> {
        self.last_failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFUSED: &str = "AI API returned 403 Forbidden: Workspace daily budget exceeded";

    #[test]
    fn the_last_failure_counts_until_an_answer_or_its_time() {
        let record = CallRecord::default();
        assert_eq!(record.failure(FAILURE_COUNTS_FOR), None);
        record.failed(REFUSED);
        assert_eq!(record.failure(FAILURE_COUNTS_FOR).as_deref(), Some(REFUSED));
        assert_eq!(record.failure(Duration::ZERO), None, "too old");
        record.answered();
        assert_eq!(record.failure(FAILURE_COUNTS_FOR), None);
    }

    #[test]
    fn a_failure_is_told_short_and_without_a_key() {
        let record = CallRecord::default();
        record.failed("AI API returned 401: invalid key sk-or-v1-FAKEnotARealKey");
        let told = record.failure(FAILURE_COUNTS_FOR).unwrap();
        assert!(!told.contains("sk-or-v1-"), "{told}");
        record.failed(&"ž".repeat(1000));
        let told = record.failure(FAILURE_COUNTS_FOR).unwrap();
        assert_eq!(told.chars().count(), TOLD_CHARS);
    }
}
