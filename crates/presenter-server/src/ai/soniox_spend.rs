//! Soniox's prices, read once an hour out of its log (#1187): a hall writes its
//! requests into the ledger of the paid calls, the development adds up its month.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Datelike, Days, Local, TimeDelta, Utc};
use presenter_ai::{Charged, SonioxLog};
use presenter_kit::{every, FailureStreak};
use presenter_persistence::{AiCall, Repository};
use presenter_study::SpeechConfig;

/// The log reaches 91 days back.
const REACH: TimeDelta = TimeDelta::days(90);
/// Read again each time: a request may come into the log after its end.
const AGAIN: TimeDelta = TimeDelta::hours(2);

pub(crate) struct SonioxSpend {
    log: SonioxLog,
    kept: Kept,
    failures: FailureStreak,
}

enum Kept {
    Ledger {
        repository: Repository,
        /// Up to here the log was read since the start.
        read_to: Mutex<Option<DateTime<Utc>>>,
    },
    /// The development's month. Its database is SNV's at every deploy, so what
    /// it writes there is gone with the next one.
    Month(Mutex<Option<f64>>),
}

impl SonioxSpend {
    /// `None` without a key. The talks are asked at the address of the log.
    pub(crate) fn new(
        soniox: &SpeechConfig,
        repository: Repository,
        is_development: bool,
    ) -> anyhow::Result<Option<Arc<Self>>> {
        let Some(account) = soniox.account.clone() else {
            return Ok(None);
        };
        let kept = if is_development {
            Kept::Month(Mutex::default())
        } else {
            let read_to = Mutex::default();
            Kept::Ledger {
                repository,
                read_to,
            }
        };
        Ok(Some(Arc::new(Self {
            log: SonioxLog::at(&soniox.api_url, account)?,
            kept,
            failures: FailureStreak::new(),
        })))
    }

    pub(crate) fn follow(self: &Arc<Self>) {
        every(self, Duration::from_secs(3600), |spend| async move {
            spend.look().await;
        });
    }

    /// The development's month in USD; `None` before the log was read and at a
    /// hall.
    pub(crate) fn month_usd(&self) -> Option<f64> {
        match &self.kept {
            Kept::Month(usd) => *usd.lock().unwrap_or_else(PoisonError::into_inner),
            Kept::Ledger { .. } => None,
        }
    }

    pub(crate) async fn look(&self) {
        match self.read(Utc::now()).await {
            Ok(requests) => {
                let failures = self.failures.recovered();
                tracing::info!(requests, failures, "Soniox's usage log read");
            }
            Err(err) => {
                if let Some(failures) = self.failures.failed() {
                    tracing::warn!(?err, failures, "Soniox's usage log not read");
                }
            }
        }
    }

    /// Gives how many requests it found that were not known.
    async fn read(&self, now: DateTime<Utc>) -> anyhow::Result<u64> {
        let oldest = now - REACH;
        match &self.kept {
            Kept::Month(usd) => {
                let charged = self.log.charged(month_start(now), now).await?;
                let sum = charged.iter().filter_map(|of| of.cost_usd).sum();
                *usd.lock().unwrap_or_else(PoisonError::into_inner) = Some(sum);
                Ok(charged.len() as u64)
            }
            Kept::Ledger {
                repository,
                read_to,
            } => {
                let last = *read_to.lock().unwrap_or_else(PoisonError::into_inner);
                let last = match last {
                    Some(last) => last,
                    None => newest(repository).await?.unwrap_or(oldest),
                };
                let from = (last - AGAIN).max(oldest);
                let calls: Vec<_> = (self.log.charged(from, now).await?.into_iter())
                    .map(call)
                    .collect();
                let new = repository.add_ai_calls(&calls).await?;
                *read_to.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
                Ok(new)
            }
        }
    }
}

async fn newest(repository: &Repository) -> anyhow::Result<Option<DateTime<Utc>>> {
    let at = repository.newest_logged_ai_call().await?;
    Ok(at.and_then(|at| at.parse().ok()))
}

/// The first of this month here, as the ledger counts its months.
fn month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    let here = now.with_timezone(&Local);
    let days = Days::new(u64::from(here.day0()));
    let first = here.date_naive() - days;
    let midnight = first.and_time(chrono::NaiveTime::MIN);
    (midnight.and_local_timezone(Local).earliest()).map_or(now, |start| start.to_utc())
}

fn call(of: Charged) -> AiCall {
    AiCall {
        at: of.ended.with_timezone(&Local).to_rfc3339(),
        purpose: of.purpose,
        model: of.model,
        prompt_tokens: None,
        completion_tokens: None,
        cost_usd: of.cost_usd,
        provider_id: Some(of.id),
    }
}

#[cfg(test)]
pub(crate) mod tests;
