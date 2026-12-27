//! `GET /ai/spend` (#1137): what the AI cost, by month and purpose, here and
//! at the other hall, and what the development's own key cost this month.
//! `?own=1` = this server alone; it is what the servers ask each other.

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, Local, Months};
use presenter_api::assistant::{PurposeSpend, SiteSpend, Spend};
use presenter_persistence::AiSpend;
use serde::Deserialize;
use std::time::Duration;

use super::AppError;
use crate::place_story::peer::fetch_json;
use crate::state::AppState;

/// Months shown, this one included.
const MONTHS: u32 = 6;
const ASK_TIMEOUT: Duration = Duration::from_secs(4);
/// The site name of the development server. Its database is SNV's at every
/// deploy, so its rows are not its own and only its key's sum is told.
const DEVELOPMENT: &str = "DEV";

/// Which server this is and where the development one answers.
#[derive(Debug, Clone, Default)]
pub(super) struct SpendConfig {
    site: Option<String>,
    development_url: Option<String>,
}

impl SpendConfig {
    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name| lookup(name).filter(|value| !value.trim().is_empty());
        Self {
            site: set("PRESENTER_SITE"),
            development_url: set("PRESENTER_AI_SPEND_DEV_URL"),
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct SpendQuery {
    own: Option<String>,
}

pub(super) async fn read_spend(
    State(state): State<AppState>,
    Query(query): Query<SpendQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let config = SpendConfig::from_lookup(|name| std::env::var(name).ok());
    let answer = if query.own.is_some() {
        serde_json::to_value(own_spend(&state, &config).await?)
    } else {
        serde_json::to_value(overview(&state, &config).await?)
    };
    Ok(Json(answer.map_err(anyhow::Error::from)?))
}

async fn overview(state: &AppState, config: &SpendConfig) -> anyhow::Result<Spend> {
    let peer = state.sync_peer_url();
    let (here, other, development) = tokio::join!(
        own_spend(state, config),
        ask(state, peer.as_deref()),
        ask(state, config.development_url.as_deref()),
    );
    Ok(Spend {
        here: here?,
        other,
        development,
    })
}

async fn ask(state: &AppState, base: Option<&str>) -> Option<SiteSpend> {
    fetch_json(state.study_http(), base?, "/ai/spend?own=1", ASK_TIMEOUT).await
}

async fn own_spend(state: &AppState, config: &SpendConfig) -> anyhow::Result<SiteSpend> {
    let site = config.site.clone();
    if site.as_deref() == Some(DEVELOPMENT) {
        return Ok(SiteSpend {
            site,
            rows: Vec::new(),
            key_month_usd: key_month_usd(state).await,
        });
    }
    let today = Local::now().date_naive();
    let oldest = today
        .checked_sub_months(Months::new(MONTHS - 1))
        .unwrap_or(today);
    let since = format!("{:04}-{:02}", oldest.year(), oldest.month());
    let rows = state.repository().ai_spend(&since).await?;
    Ok(SiteSpend {
        site,
        rows: rows.into_iter().map(purpose).collect(),
        key_month_usd: None,
    })
}

fn purpose(row: AiSpend) -> PurposeSpend {
    PurposeSpend {
        month: row.month,
        purpose: row.purpose,
        calls: row.calls,
        usd: row.usd,
    }
}

/// OpenRouter's own sum for this server's key; `None` for any other backend.
async fn key_month_usd(state: &AppState) -> Option<f64> {
    let settings = super::ai::resolve_effective_settings(state).await.ok()?;
    let key = settings.api_key.filter(|key| !key.is_empty())?;
    let url = format!("{}/key", settings.api_url.trim_end_matches('/'));
    let request = state.study_http().get(url).bearer_auth(key);
    let response = match request.timeout(ASK_TIMEOUT).send().await {
        Ok(response) if response.status().is_success() => response,
        Ok(response) => {
            tracing::info!(target: "presenter::ai::spend", status = response.status().as_u16(), "the key's sum refused");
            return None;
        }
        Err(err) => {
            tracing::warn!(target: "presenter::ai::spend", error = %err.without_url(), "the key's sum not read");
            return None;
        }
    };
    let body: serde_json::Value = response.json().await.ok()?;
    body.pointer("/data/usage_monthly")?.as_f64()
}

#[cfg(test)]
mod tests;
