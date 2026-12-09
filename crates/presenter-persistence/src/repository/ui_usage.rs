//! How each control of the GUI is used (#913, #1061): per day, page, shell,
//! control (`data-role`) and action kind, a count and the first and last time
//! of use that day. Read before deciding what gets a place on a screen and
//! whether a control stays (`.claude/rules/ui-usage.md`).

use std::collections::BTreeMap;

use super::Repository;
use anyhow::Context;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, TransactionTrait};
use tracing::instrument;

/// One control's uses of one kind, as a batch adds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiUsageCount {
    pub page: String,
    pub shell: String,
    pub role: String,
    /// `click`, `change`, `submit` or `input`.
    pub kind: String,
    pub count: i64,
}

/// One control over the days read, all kinds together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiUsageControl {
    pub page: String,
    pub shell: String,
    pub role: String,
    pub count: i64,
    /// The distinct days with a use.
    pub days: i64,
    pub first_day: String,
    pub last_day: String,
    /// The first use (Unix ms) when it is known: `None` when any of the first
    /// day's rows was counted before #1061 (a day row without a time; a later
    /// use that day never gives it one, so no first time is ever made up).
    pub first_ms: Option<i64>,
    /// The last use (Unix ms); `None` only when no use since #1061 has a time.
    pub last_ms: Option<i64>,
    /// The count per action kind, by name.
    pub kinds: BTreeMap<String, i64>,
}

#[derive(Debug, FromQueryResult)]
struct ControlRow {
    page: String,
    shell: String,
    role: String,
    count: i64,
    days: i64,
    first_day: String,
    last_day: String,
    first_ms_on_first_day: Option<i64>,
    last_ms: Option<i64>,
}

#[derive(Debug, FromQueryResult)]
struct KindRow {
    page: String,
    shell: String,
    role: String,
    kind: String,
    count: i64,
}

const CONTROLS_SQL: &str = "SELECT page, shell, role, \
     CAST(SUM(count) AS INTEGER) AS count, COUNT(DISTINCT day) AS days, \
     MIN(day) AS first_day, MAX(day) AS last_day, \
     (SELECT CASE WHEN COUNT(f.first_ms) < COUNT(*) THEN NULL ELSE MIN(f.first_ms) END \
        FROM ui_usage f WHERE f.page = u.page AND f.shell = u.shell \
        AND f.role = u.role AND f.day = MIN(u.day)) AS first_ms_on_first_day, \
     MAX(last_ms) AS last_ms \
     FROM ui_usage u WHERE day >= ? GROUP BY page, shell, role \
     ORDER BY count DESC, page, shell, role";

const KINDS_SQL: &str = "SELECT page, shell, role, kind, CAST(SUM(count) AS INTEGER) AS count \
     FROM ui_usage WHERE day >= ? GROUP BY page, shell, role, kind";

impl Repository {
    /// Adds `rows` to `day`, used at `now_ms`, and forgets the days before
    /// `oldest_kept`. Dates are `YYYY-MM-DD`, so they compare as text. A row's
    /// first time is set by its insert only: a #913 row (no time) keeps none.
    #[instrument(skip_all)]
    pub async fn add_ui_usage(
        &self,
        day: &str,
        oldest_kept: &str,
        now_ms: i64,
        rows: &[UiUsageCount],
    ) -> anyhow::Result<()> {
        let backend = self.db.get_database_backend();
        let txn = self.db.begin().await.context("ui usage: begin")?;
        for row in rows {
            txn.execute(Statement::from_sql_and_values(
                backend,
                "INSERT INTO ui_usage (day, page, shell, role, kind, count, first_ms, last_ms) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT (day, page, shell, role, kind) DO UPDATE SET \
                 count = count + excluded.count, \
                 last_ms = MAX(COALESCE(last_ms, 0), excluded.last_ms)",
                [
                    day.into(),
                    row.page.clone().into(),
                    row.shell.clone().into(),
                    row.role.clone().into(),
                    row.kind.clone().into(),
                    row.count.into(),
                    now_ms.into(),
                    now_ms.into(),
                ],
            ))
            .await
            .context("ui usage: add")?;
        }
        txn.execute(Statement::from_sql_and_values(
            backend,
            "DELETE FROM ui_usage WHERE day < ?",
            [oldest_kept.into()],
        ))
        .await
        .context("ui usage: retention")?;
        txn.commit().await.context("ui usage: commit")?;
        Ok(())
    }

    /// Every control used since `since`, most used first.
    #[instrument(skip_all)]
    pub async fn ui_usage_summary(&self, since: &str) -> anyhow::Result<Vec<UiUsageControl>> {
        let backend = self.db.get_database_backend();
        let controls = ControlRow::find_by_statement(Statement::from_sql_and_values(
            backend,
            CONTROLS_SQL,
            [since.into()],
        ))
        .all(&self.db)
        .await
        .context("ui usage: read controls")?;
        let kind_rows = KindRow::find_by_statement(Statement::from_sql_and_values(
            backend,
            KINDS_SQL,
            [since.into()],
        ))
        .all(&self.db)
        .await
        .context("ui usage: read kinds")?;
        let mut kinds: BTreeMap<(String, String, String), BTreeMap<String, i64>> = BTreeMap::new();
        for row in kind_rows {
            kinds
                .entry((row.page, row.shell, row.role))
                .or_default()
                .insert(row.kind, row.count);
        }
        Ok(controls
            .into_iter()
            .map(|row| {
                let key = (row.page, row.shell, row.role);
                let kinds = kinds.remove(&key).unwrap_or_default();
                let (page, shell, role) = key;
                UiUsageControl {
                    page,
                    shell,
                    role,
                    count: row.count,
                    days: row.days,
                    first_day: row.first_day,
                    last_day: row.last_day,
                    first_ms: row.first_ms_on_first_day,
                    last_ms: row.last_ms,
                    kinds,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(role: &str, kind: &str, count: i64) -> UiUsageCount {
        UiUsageCount {
            page: "/ui/study".to_string(),
            shell: "phone".to_string(),
            role: role.to_string(),
            kind: kind.to_string(),
            count,
        }
    }

    async fn repo() -> Repository {
        Repository::connect_in_memory().await.unwrap()
    }

    fn summary_of<'a>(rows: &'a [UiUsageControl], role: &str) -> &'a UiUsageControl {
        rows.iter().find(|row| row.role == role).unwrap()
    }

    #[tokio::test]
    async fn uses_add_up_per_control_with_days_first_and_last_most_used_first() {
        let repo = repo().await;
        let oldest = "2026-01-01";
        repo.add_ui_usage(
            "2026-11-06",
            oldest,
            1_000,
            &[press("a", "click", 2), press("b", "click", 5)],
        )
        .await
        .unwrap();
        repo.add_ui_usage("2026-11-07", oldest, 2_000, &[press("a", "click", 4)])
            .await
            .unwrap();
        repo.add_ui_usage("2026-11-07", oldest, 3_000, &[press("a", "change", 1)])
            .await
            .unwrap();
        let rows = repo.ui_usage_summary("2026-11-01").await.unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| (row.role.as_str(), row.count))
                .collect::<Vec<_>>(),
            vec![("a", 7), ("b", 5)]
        );
        let a = summary_of(&rows, "a");
        assert_eq!(a.days, 2);
        assert_eq!(
            (a.first_day.as_str(), a.last_day.as_str()),
            ("2026-11-06", "2026-11-07")
        );
        assert_eq!((a.first_ms, a.last_ms), (Some(1_000), Some(3_000)));
        assert_eq!(
            a.kinds,
            BTreeMap::from([("change".to_string(), 1), ("click".to_string(), 6)])
        );
        let a_since = repo.ui_usage_summary("2026-11-07").await.unwrap();
        let a_since = summary_of(&a_since, "a");
        assert_eq!(
            (a_since.count, a_since.days, a_since.first_ms),
            (5, 1, Some(2_000))
        );
    }

    #[tokio::test]
    async fn a_first_day_counted_before_times_were_kept_has_no_first_time() {
        let repo = repo().await;
        repo.add_ui_usage("2026-11-06", "2026-01-01", 1_000, &[press("a", "click", 1)])
            .await
            .unwrap();
        repo.add_ui_usage("2026-11-07", "2026-01-01", 2_000, &[press("a", "click", 1)])
            .await
            .unwrap();
        // A #913 day row: copied by the migration without a time.
        repo.db
            .execute_unprepared(
                "UPDATE ui_usage SET first_ms = NULL, last_ms = NULL WHERE day = '2026-11-06'",
            )
            .await
            .unwrap();
        let rows = repo.ui_usage_summary("2026-01-01").await.unwrap();
        assert_eq!((rows[0].first_ms, rows[0].last_ms), (None, Some(2_000)));
        assert_eq!(rows[0].first_day, "2026-11-06");
        // A use on that #913 day after the deploy, and a change: still no
        // made-up first time; the last time moves on.
        repo.add_ui_usage("2026-11-06", "2026-01-01", 3_000, &[press("a", "click", 1)])
            .await
            .unwrap();
        repo.add_ui_usage(
            "2026-11-06",
            "2026-01-01",
            4_000,
            &[press("a", "change", 1)],
        )
        .await
        .unwrap();
        let rows = repo.ui_usage_summary("2026-01-01").await.unwrap();
        assert_eq!(
            (rows[0].count, rows[0].first_ms, rows[0].last_ms),
            (4, None, Some(4_000))
        );
    }

    #[tokio::test]
    async fn an_earlier_clock_never_moves_the_last_use_back() {
        let repo = repo().await;
        repo.add_ui_usage("2026-11-07", "2026-01-01", 5_000, &[press("a", "click", 1)])
            .await
            .unwrap();
        repo.add_ui_usage("2026-11-07", "2026-01-01", 4_000, &[press("a", "click", 1)])
            .await
            .unwrap();
        let rows = repo.ui_usage_summary("2026-01-01").await.unwrap();
        assert_eq!(
            (rows[0].first_ms, rows[0].last_ms),
            (Some(5_000), Some(5_000))
        );
    }

    #[tokio::test]
    async fn the_days_before_the_oldest_kept_are_forgotten() {
        let repo = repo().await;
        repo.add_ui_usage("2025-01-01", "2020-01-01", 1, &[press("old", "click", 3)])
            .await
            .unwrap();
        repo.add_ui_usage("2026-11-07", "2026-01-01", 2, &[press("new", "click", 1)])
            .await
            .unwrap();
        let rows = repo.ui_usage_summary("2000-01-01").await.unwrap();
        assert_eq!(
            rows.iter().map(|row| row.role.as_str()).collect::<Vec<_>>(),
            vec!["new"]
        );
    }
}
