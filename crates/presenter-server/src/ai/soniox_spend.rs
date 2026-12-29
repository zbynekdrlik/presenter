//! Soniox's prices, read once an hour out of its log (#1187): a hall writes its
//! requests into the ledger of the paid calls, the development adds up its month.
//! Whoever shows the sums asks [`SonioxSpend::is_behind`]: without the log they
//! look whole and are not.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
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
const EVERY: TimeDelta = TimeDelta::hours(1);
/// A log that was not read is asked again after this.
const RETRY: Duration = Duration::from_secs(600);
/// Two readings failed: the sums lack what was paid since.
const BEHIND: TimeDelta = TimeDelta::hours(3);

pub(crate) struct SonioxSpend {
    log: SonioxLog,
    kept: Kept,
    /// Up to here the log was read since the start.
    read_to: Mutex<Option<DateTime<Utc>>>,
    failures: FailureStreak,
}

enum Kept {
    Ledger(Repository),
    /// The development's month in USD. Its database is SNV's at every deploy, so
    /// what it writes there is gone with the next one.
    Month(Mutex<f64>),
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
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
            Kept::Ledger(repository)
        };
        Ok(Some(Arc::new(Self {
            log: SonioxLog::at(&soniox.api_url, account)?,
            kept,
            read_to: Mutex::default(),
            failures: FailureStreak::new(),
        })))
    }

    pub(crate) fn follow(self: &Arc<Self>) {
        every(self, RETRY, |spend| async move {
            if spend.is_older_than(EVERY, Utc::now()) {
                spend.look().await;
            }
        });
    }

    /// The newest prices are missing.
    pub(crate) fn is_behind(&self) -> bool {
        self.is_older_than(BEHIND, Utc::now())
    }

    fn is_older_than(&self, age: TimeDelta, now: DateTime<Utc>) -> bool {
        lock(&self.read_to).is_none_or(|read_to| now - read_to >= age)
    }

    /// The development's month in USD; `None` before the log was read in this
    /// month, and at a hall.
    pub(crate) fn month_usd(&self) -> Option<f64> {
        self.month_usd_at(Utc::now())
    }

    fn month_usd_at(&self, now: DateTime<Utc>) -> Option<f64> {
        let Kept::Month(usd) = &self.kept else {
            return None;
        };
        let read_to = (*lock(&self.read_to))?;
        (read_to >= month_start(now)).then(|| *lock(usd))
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
        match &self.kept {
            Kept::Month(usd) => {
                let (mut from, mut found, mut sum) = (month_start(now), 0, 0.0);
                while from < now {
                    let (charged, read_to) = self.log.charged(from, now).await?;
                    found += charged.len() as u64;
                    sum += charged.iter().filter_map(|of| of.cost_usd).sum::<f64>();
                    from = read_to;
                }
                *lock(usd) = sum;
                *lock(&self.read_to) = Some(now);
                Ok(found)
            }
            Kept::Ledger(repository) => self.write_down(repository, now).await,
        }
    }

    /// Part by part, the oldest first: a refusal loses nothing that was read.
    async fn write_down(&self, repository: &Repository, now: DateTime<Utc>) -> anyhow::Result<u64> {
        let oldest = now - REACH;
        let last = *lock(&self.read_to);
        let last = match last {
            Some(last) => last,
            None => newest(repository).await?.unwrap_or(oldest),
        };
        let mut from = (last - AGAIN).max(oldest);
        let mut new = 0;
        while from < now {
            let (charged, read_to) = self.log.charged(from, now).await?;
            let calls: Vec<_> = charged.into_iter().map(call).collect();
            new += repository.add_ai_calls(&calls).await?;
            *lock(&self.read_to) = Some(read_to);
            from = read_to;
        }
        Ok(new)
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
