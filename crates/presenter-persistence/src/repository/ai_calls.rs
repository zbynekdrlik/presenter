//! What each paid call was for and what it cost (#1137).

use super::Repository;
use anyhow::Context;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, TransactionTrait};
use tracing::instrument;

/// One answered call.
#[derive(Debug, Clone, PartialEq)]
pub struct AiCall {
    /// Local time with its offset (RFC 3339): its first seven characters are
    /// the month the call counts to.
    pub at: String,
    pub purpose: String,
    pub model: String,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    /// `None` when the provider named no price.
    pub cost_usd: Option<f64>,
    /// The call's name in the provider's own log, when it was read from there.
    pub provider_id: Option<String>,
}

/// The calls of one purpose in one month.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct AiSpend {
    /// `YYYY-MM`.
    pub month: String,
    pub purpose: String,
    pub calls: i64,
    pub usd: f64,
}

impl Repository {
    /// A call of a provider's log that is here already is left out. Gives how many
    /// were new.
    #[instrument(skip_all)]
    pub async fn add_ai_calls(&self, calls: &[AiCall]) -> anyhow::Result<u64> {
        let txn = self.db.begin().await?;
        let mut new = 0;
        for call in calls {
            let row = Statement::from_sql_and_values(
                self.db.get_database_backend(),
                "INSERT OR IGNORE INTO ai_calls \
                 (at, purpose, model, prompt_tokens, completion_tokens, cost_usd, provider_id) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                [
                    call.at.clone().into(),
                    call.purpose.clone().into(),
                    call.model.clone().into(),
                    call.prompt_tokens.into(),
                    call.completion_tokens.into(),
                    call.cost_usd.into(),
                    call.provider_id.clone().into(),
                ],
            );
            new += (txn.execute(row).await.context("ai calls: add")?).rows_affected();
        }
        txn.commit().await?;
        Ok(new)
    }

    /// When the newest call ended that was read from a provider's log.
    #[instrument(skip_all)]
    pub async fn newest_logged_ai_call(&self) -> anyhow::Result<Option<String>> {
        let row = (self.db)
            .query_one(Statement::from_string(
                self.db.get_database_backend(),
                "SELECT MAX(at) AS at FROM ai_calls WHERE provider_id IS NOT NULL",
            ))
            .await
            .context("ai calls: newest")?;
        Ok(row.map(|row| row.try_get("", "at")).transpose()?.flatten())
    }

    /// The spending of the months from `since` (`YYYY-MM`), the newest month
    /// and the dearest purpose first.
    #[instrument(skip_all)]
    pub async fn ai_spend(&self, since: &str) -> anyhow::Result<Vec<AiSpend>> {
        AiSpend::find_by_statement(Statement::from_sql_and_values(
            self.db.get_database_backend(),
            "SELECT substr(at, 1, 7) AS month, purpose, COUNT(*) AS calls, \
             CAST(TOTAL(cost_usd) AS REAL) AS usd \
             FROM ai_calls WHERE at >= ? GROUP BY 1, 2 ORDER BY month DESC, usd DESC, purpose",
            [since.into()],
        ))
        .all(&self.db)
        .await
        .context("ai calls: read")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(at: &str, purpose: &str, cost_usd: Option<f64>) -> AiCall {
        AiCall {
            at: at.into(),
            purpose: purpose.into(),
            model: "m".into(),
            prompt_tokens: Some(1),
            completion_tokens: None,
            cost_usd,
            provider_id: None,
        }
    }

    #[tokio::test]
    async fn a_call_of_a_providers_log_is_kept_once() {
        let repository = Repository::connect_in_memory().await.expect("repository");
        assert_eq!(repository.newest_logged_ai_call().await.unwrap(), None);
        let mut ours = call("2026-12-03T10:00:00+01:00", "chat", Some(0.5));
        repository.add_ai_calls(&[ours.clone()]).await.expect("add");
        assert_eq!(repository.newest_logged_ai_call().await.unwrap(), None);
        ours.provider_id = Some("one".into());
        ours.at = "2026-12-01T10:00:00+01:00".into();
        let other = AiCall {
            at: "2026-12-02T10:00:00+01:00".into(),
            provider_id: Some("two".into()),
            ..ours.clone()
        };
        let read = [ours.clone(), other.clone()];
        assert_eq!(repository.add_ai_calls(&read[..1]).await.unwrap(), 1);
        assert_eq!(repository.add_ai_calls(&read).await.unwrap(), 1);
        assert_eq!(repository.add_ai_calls(&read).await.unwrap(), 0);
        let newest = repository.newest_logged_ai_call().await.unwrap();
        assert_eq!(newest.as_deref(), Some("2026-12-02T10:00:00+01:00"));
        let spend = repository.ai_spend("2026-12").await.expect("read");
        assert_eq!((spend[0].calls, spend[0].usd), (3, 1.5));
    }

    #[tokio::test]
    async fn calls_are_summed_by_month_and_purpose() {
        let repository = Repository::connect_in_memory().await.expect("repository");
        let calls = [
            ("2026-09-30T23:59:59+02:00", "chat", Some(9.0)),
            ("2026-11-30T23:59:59+01:00", "chat", Some(0.5)),
            ("2026-12-01T00:00:00+01:00", "chat", Some(0.25)),
            ("2026-12-02T08:00:00+01:00", "chat", None),
            ("2026-12-02T09:00:00+01:00", "talk_summary", Some(1.5)),
        ]
        .map(|(at, purpose, cost_usd)| call(at, purpose, cost_usd));
        assert_eq!(repository.add_ai_calls(&calls).await.expect("add"), 5);
        let spend = repository.ai_spend("2026-10").await.expect("read");
        let rows: Vec<_> = (spend.iter())
            .map(|row| (row.month.as_str(), row.purpose.as_str(), row.calls, row.usd))
            .collect();
        assert_eq!(
            rows,
            [
                ("2026-12", "talk_summary", 1, 1.5),
                ("2026-12", "chat", 2, 0.25),
                ("2026-11", "chat", 1, 0.5),
            ]
        );
    }
}
