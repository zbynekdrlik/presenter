//! What the server keeps about itself: how each control of the pages is used
//! (#913), who changed a setting, and how each push to Resolume went (#483). It is
//! read over HTTP after a service.

use chrono::{DateTime, Duration, Local, Utc};
use presenter_persistence::{
    Repository, ResolumePushAuditEntry, SettingsAuditEntry, UiUsageControl, UiUsageCount,
};

/// Of the uses.
pub(crate) const KEPT_DAYS: i64 = 400;
/// Newest first.
const ROWS: u64 = 100;
const MOST_ROWS: u64 = 1000;

#[derive(Clone)]
pub(crate) struct Records {
    repository: Repository,
}

/// Which changes of the settings are asked for; `None` = all.
#[derive(Debug, Default)]
pub(crate) struct ChangesAsked {
    pub(crate) table: Option<String>,
    pub(crate) setting: Option<String>,
    pub(crate) since: Option<DateTime<Utc>>,
    pub(crate) limit: Option<u64>,
}

/// Which pushes to Resolume are asked for; `None` = all.
#[derive(Debug, Default)]
pub(crate) struct PushesAsked {
    pub(crate) host: Option<String>,
    /// How the outcome begins: `error` = every push that failed.
    pub(crate) outcome: Option<String>,
    pub(crate) since: Option<DateTime<Utc>>,
    pub(crate) limit: Option<u64>,
}

impl Records {
    pub(crate) fn new(repository: Repository) -> Self {
        Self { repository }
    }

    /// The time of a use is the server's. One read of the clock: the day and the time
    /// of a use always agree.
    pub(crate) async fn add_uses(&self, uses: &[UiUsageCount]) -> anyhow::Result<()> {
        let now = Local::now();
        let (day, oldest) = (day_before(now, 0), day_before(now, KEPT_DAYS));
        let at = now.timestamp_millis();
        self.repository.add_ui_usage(&day, &oldest, at, uses).await
    }

    /// Of the last `days`, the most used first.
    pub(crate) async fn uses(&self, days: i64) -> anyhow::Result<Vec<UiUsageControl>> {
        let since = day_before(Local::now(), days);
        self.repository.ui_usage_summary(&since).await
    }

    pub(crate) async fn changes(
        &self,
        asked: ChangesAsked,
    ) -> anyhow::Result<Vec<SettingsAuditEntry>> {
        let (table, setting) = (asked.table.as_deref(), asked.setting.as_deref());
        let limit = rows(asked.limit);
        let changes = &self.repository;
        changes
            .list_settings_audit(table, setting, asked.since, limit)
            .await
    }

    pub(crate) async fn pushes(
        &self,
        asked: PushesAsked,
    ) -> anyhow::Result<Vec<ResolumePushAuditEntry>> {
        let (host, outcome) = (asked.host.as_deref(), asked.outcome.as_deref());
        let limit = rows(asked.limit);
        let pushes = &self.repository;
        pushes
            .list_resolume_push_audit(host, outcome, asked.since, limit)
            .await
    }
}

fn rows(limit: Option<u64>) -> u64 {
    limit.unwrap_or(ROWS).min(MOST_ROWS)
}

/// The local date `days` before `now`, `YYYY-MM-DD`.
fn day_before(now: DateTime<Local>, days: i64) -> String {
    let day = now.date_naive() - Duration::days(days);
    day.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_has_a_hundred_rows_and_never_more_than_a_thousand() {
        assert_eq!(rows(None), 100);
        assert_eq!(rows(Some(7)), 7);
        assert_eq!(rows(Some(5000)), 1000);
    }
}
