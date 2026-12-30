//! Whether the AI works.

use std::sync::LazyLock;
use std::time::Duration;

use anyhow::Context;
use reqwest::{Client, Method};
use serde::Deserialize;

use crate::health::Health;
use crate::record::{FAILURE_COUNTS_FOR, SPEND_LOG};
use crate::Ai;

/// For what costs nothing and is asked again and again: the list of models
/// (every open page of the operator, each 5 s), the key's sum.
static FREE_READS: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap_or_default()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub connected: bool,
    pub error: Option<String>,
    /// The AI answers and has our model: `error` is of a call a while ago.
    pub last_call_failed: bool,
    /// `false` only when the provider's list came and does not have our model.
    pub model_valid: bool,
}

#[derive(Deserialize)]
struct Models {
    data: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
}

impl Ai {
    /// The provider answers, serves our model, and did not refuse the last
    /// call: with an empty account it still lists its models (#764).
    pub async fn status(&self) -> Status {
        let served = self.models().await;
        verdict(
            served,
            self.model(),
            self.record.failure(FAILURE_COUNTS_FOR),
        )
    }

    /// The same for `/healthz`.
    pub async fn health(&self) -> Health {
        let status = self.status().await;
        Health {
            connected: status.connected,
            error: status.error,
            model: self.model().to_string(),
        }
    }

    /// Not logged when it fails: the operator's pages ask all the time.
    async fn models(&self) -> anyhow::Result<Vec<String>> {
        self.provider.check_key()?;
        let request = self.provider.request(&FREE_READS, Method::GET, "models");
        let response = request.send().await.context("AI neodpovedá")?;
        let status = response.status();
        anyhow::ensure!(status.is_success(), "AI odpovedala chybou {status}");
        let models: Models = response
            .json()
            .await
            .context("odpoveď AI sa nedá prečítať")?;
        Ok(models.data.into_iter().map(|model| model.id).collect())
    }

    /// OpenRouter's own sum for this key since the first of the month; `None`
    /// without a key and for any other provider.
    pub async fn key_month_usd(&self) -> Option<f64> {
        self.provider.key.as_ref()?;
        let request = self.provider.request(&FREE_READS, Method::GET, "key");
        let response = match request.send().await {
            Ok(response) if response.status().is_success() => response,
            Ok(response) => {
                let status = response.status().as_u16();
                tracing::info!(target: SPEND_LOG, status, "the key's sum refused");
                return None;
            }
            Err(err) => {
                tracing::warn!(target: SPEND_LOG, error = %err.without_url(), "the key's sum not read");
                return None;
            }
        };
        let body: serde_json::Value = response.json().await.ok()?;
        body.pointer("/data/usage_monthly")?.as_f64()
    }
}

fn verdict(
    served: anyhow::Result<Vec<String>>,
    model: &str,
    last_failure: Option<String>,
) -> Status {
    let works = Status {
        connected: true,
        error: None,
        last_call_failed: false,
        model_valid: true,
    };
    let broken = |error| Status {
        connected: false,
        error: Some(error),
        ..works.clone()
    };
    match served {
        Err(err) => broken(format!("{err:#}")),
        Ok(served) if !served.iter().any(|id| id == model) => Status {
            model_valid: false,
            ..broken(format!("poskytovateľ AI nemá model „{model}“ z nastavení"))
        },
        Ok(_) => match last_failure {
            Some(told) => Status {
                last_call_failed: true,
                ..broken(format!("posledné AI volanie zlyhalo: {told}"))
            },
            None => works.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(
        served: anyhow::Result<Vec<String>>,
        last_failure: Option<&str>,
    ) -> (bool, Option<String>, bool, bool) {
        let now = verdict(served, "m", last_failure.map(str::to_string));
        let Status {
            connected,
            error,
            last_call_failed,
            model_valid,
        } = now;
        (connected, error, last_call_failed, model_valid)
    }

    #[test]
    fn it_works_when_our_model_is_served_and_the_last_call_was_answered() {
        let served = || Ok(vec!["a".to_string(), "m".to_string()]);
        assert_eq!(told(served(), None), (true, None, false, true));
        let refused = "AI odpovedala chybou 403: budget exceeded";
        let error = format!("posledné AI volanie zlyhalo: {refused}");
        assert_eq!(
            told(served(), Some(refused)),
            (false, Some(error), true, true)
        );
    }

    #[test]
    fn what_is_wrong_now_is_told_before_an_old_failure() {
        let error = "poskytovateľ AI nemá model „m“ z nastavení";
        let other = Ok(vec!["a".to_string()]);
        assert_eq!(
            told(other, Some("old")),
            (false, Some(error.to_string()), false, false)
        );
        // With its cause.
        let unreachable = anyhow::anyhow!("connection refused").context("AI neodpovedá");
        let error = "AI neodpovedá: connection refused";
        assert_eq!(
            told(Err(unreachable), Some("old")),
            (false, Some(error.to_string()), false, true)
        );
    }
}
