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
    if config.is_development() {
        return Ok(SiteSpend {
            site,
            rows: Vec::new(),
            key_month_usd: development_month(state).await?,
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

/// What both keys of the development cost this month. A part that is not known
/// is not left out: half a sum would look like the whole.
async fn development_month(state: &AppState) -> anyhow::Result<Option<f64>> {
    let ai = state.ai().await?.key_month_usd().await;
    let Some(soniox) = state.soniox_spend() else {
        return Ok(ai);
    };
    Ok(ai.zip(soniox.month_usd()).map(|(ai, soniox)| ai + soniox))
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
