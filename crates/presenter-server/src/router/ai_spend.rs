//! `GET /ai/spend` (#1137): what the AI cost, by month and purpose, here and
//! at the other hall, and what the development's own key cost this month.
//! `?own=1` = this server alone; it is what the servers ask each other.

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, Local, Months};
use presenter_api::assistant::{PurposeSpend, SiteSpend, Spend};
use presenter_kit::Peer;
use presenter_persistence::AiSpend;
use serde::Deserialize;
use std::time::Duration;

use super::AppError;
use crate::ai::config::SpendConfig;
use crate::state::AppState;

/// Months shown, this one included.
const MONTHS: u32 = 6;
const ASK_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Deserialize)]
pub(super) struct SpendQuery {
    own: Option<String>,
}

pub(super) async fn read_spend(
    State(state): State<AppState>,
    Query(query): Query<SpendQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let config = &state.ai_config().spend;
    let answer = if query.own.is_some() {
        serde_json::to_value(own_spend(&state, config).await?)
    } else {
        serde_json::to_value(overview(&state, config).await?)
    };
    Ok(Json(answer.map_err(anyhow::Error::from)?))
}

async fn overview(state: &AppState, config: &SpendConfig) -> anyhow::Result<Spend> {
    let (here, other, development) = tokio::join!(
        own_spend(state, config),
        ask(config.other_hall.as_ref()),
        ask(config.development.as_ref()),
    );
    Ok(Spend {
        here: here?,
        other,
        development,
    })
}

async fn ask(server: Option<&Peer>) -> Option<SiteSpend> {
    server?.ask("/ai/spend?own=1", ASK_TIMEOUT).await
}

async fn own_spend(state: &AppState, config: &SpendConfig) -> anyhow::Result<SiteSpend> {
    let site = config.site.clone();
    let soniox = state.soniox_spend();
    if config.is_development() {
        // What both keys cost. The other part is told also when Soniox's is not
        // known, and that it is not all.
        let ai = state.ai().await?.key_month_usd().await;
        let voice = soniox.map(|soniox| soniox.month_usd());
        return Ok(SiteSpend {
            site,
            rows: Vec::new(),
            key_month_usd: ai.map(|ai| ai + voice.flatten().unwrap_or_default()),
            lacks_voice: voice == Some(None),
        });
    }
    let today = Local::now().date_naive();
    let oldest = today
        .checked_sub_months(Months::new(MONTHS - 1))
        .unwrap_or(today);
    let since = format!("{:04}-{:02}", oldest.year(), oldest.month());
    let rows = state.ai_service().spent_since(&since).await?;
    Ok(SiteSpend {
        site,
        rows: rows.into_iter().map(purpose).collect(),
        key_month_usd: None,
        lacks_voice: soniox.is_some_and(|soniox| soniox.is_behind()),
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

#[cfg(test)]
mod tests;
