//! What each answered AI call was for and what it cost (#1137).

use super::Repository;
use anyhow::Context;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement};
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
    #[instrument(skip_all)]
    pub async fn add_ai_call(&self, call: &AiCall) -> anyhow::Result<()> {
        self.db
            .execute(Statement::from_sql_and_values(
                self.db.get_database_backend(),
                "INSERT INTO ai_calls \
                 (at, purpose, model, prompt_tokens, completion_tokens, cost_usd) \
                 VALUES (?, ?, ?, ?, ?, ?)",
                [
                    call.at.clone().into(),
                    call.purpose.clone().into(),
                    call.model.clone().into(),
                    call.prompt_tokens.into(),
                    call.completion_tokens.into(),
                    call.cost_usd.into(),
                ],
            ))
            .await
            .context("ai calls: add")?;
        Ok(())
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

    #[tokio::test]
    async fn calls_are_summed_by_month_and_purpose() {
        let repository = Repository::connect_in_memory().await.expect("repository");
        for (at, purpose, cost_usd) in [
            ("2026-09-30T23:59:59+02:00", "chat", Some(9.0)),
            ("2026-11-30T23:59:59+01:00", "chat", Some(0.5)),
            ("2026-12-01T00:00:00+01:00", "chat", Some(0.25)),
            ("2026-12-02T08:00:00+01:00", "chat", None),
            ("2026-12-02T09:00:00+01:00", "talk_summary", Some(1.5)),
        ] {
            let call = AiCall {
                at: at.into(),
                purpose: purpose.into(),
                model: "m".into(),
                prompt_tokens: Some(1),
                completion_tokens: None,
                cost_usd,
            };
            repository.add_ai_call(&call).await.expect("add");
        }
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
