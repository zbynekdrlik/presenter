//! #1061 (fleet rule airuleset#1450): `ui_usage` also names the action kind of
//! a use (`click`, `change`, `submit`, `input`) and when a control was first and
//! last used that day. The kind joins the primary key, which SQLite cannot
//! alter, so the table is rebuilt: every #913 row is copied as a `click` with no
//! time (`NULL`), then the new table takes the old one's name. Each step can run
//! again after an interruption (an existing `kind` column = done; a copy left
//! behind = finish the swap), so no count is ever lost.
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const CREATE_NEXT: &str = "CREATE TABLE IF NOT EXISTS ui_usage_next (\
    day TEXT NOT NULL, page TEXT NOT NULL, shell TEXT NOT NULL, role TEXT NOT NULL, \
    kind TEXT NOT NULL, count BIGINT NOT NULL, first_ms BIGINT NULL, last_ms BIGINT NULL, \
    PRIMARY KEY (day, page, shell, role, kind))";

const COPY_913_ROWS: &str = "INSERT OR IGNORE INTO ui_usage_next \
    (day, page, shell, role, kind, count, first_ms, last_ms) \
    SELECT day, page, shell, role, 'click', count, NULL, NULL FROM ui_usage";

async fn count(db: &SchemaManagerConnection<'_>, sql: &str) -> Result<i64, DbErr> {
    let row = db
        .query_one(Statement::from_string(DatabaseBackend::Sqlite, sql))
        .await?;
    match row {
        Some(row) => row.try_get::<i64>("", "cnt"),
        None => Ok(0),
    }
}

async fn run(db: &SchemaManagerConnection<'_>, sql: &str) -> Result<(), DbErr> {
    db.execute(Statement::from_string(DatabaseBackend::Sqlite, sql))
        .await
        .map(|_| ())
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        let has_kind = count(
            db,
            "SELECT COUNT(*) AS cnt FROM pragma_table_info('ui_usage') WHERE name = 'kind'",
        )
        .await?;
        if has_kind > 0 {
            return Ok(());
        }
        let old_exists = count(
            db,
            "SELECT COUNT(*) AS cnt FROM sqlite_master WHERE type = 'table' AND name = 'ui_usage'",
        )
        .await?;
        run(db, CREATE_NEXT).await?;
        if old_exists > 0 {
            run(db, COPY_913_ROWS).await?;
            run(db, "DROP TABLE ui_usage").await?;
        }
        run(db, "ALTER TABLE ui_usage_next RENAME TO ui_usage").await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The rebuilt table keeps every #913 count; nothing to undo.
        let _ = manager;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::Database;

    async fn rows(
        db: &sea_orm::DatabaseConnection,
    ) -> Vec<(String, String, String, i64, Option<i64>)> {
        let found = db
            .query_all(Statement::from_string(
                DatabaseBackend::Sqlite,
                "SELECT day, role, kind, count, first_ms FROM ui_usage ORDER BY day, role, kind",
            ))
            .await
            .expect("read");
        found
            .iter()
            .map(|row| {
                (
                    row.try_get("", "day").expect("day"),
                    row.try_get("", "role").expect("role"),
                    row.try_get("", "kind").expect("kind"),
                    row.try_get("", "count").expect("count"),
                    row.try_get("", "first_ms").expect("first_ms"),
                )
            })
            .collect()
    }

    async fn exec(db: &sea_orm::DatabaseConnection, sql: &str) {
        db.execute(Statement::from_string(DatabaseBackend::Sqlite, sql))
            .await
            .expect("seed");
    }

    /// `ui_usage` as m20261107 left it, with two SNV-like rows.
    async fn db_before() -> sea_orm::DatabaseConnection {
        let db = Database::connect("sqlite::memory:").await.expect("connect");
        exec(
            &db,
            "CREATE TABLE ui_usage (day TEXT NOT NULL, page TEXT NOT NULL, shell TEXT NOT NULL, \
             role TEXT NOT NULL, count BIGINT NOT NULL, PRIMARY KEY (day, page, shell, role))",
        )
        .await;
        exec(
            &db,
            "INSERT INTO ui_usage VALUES ('2026-11-07', '/ui/study', 'phone', 'study-fav', 82), \
             ('2026-11-08', '/ui/study', 'phone', 'study-fav', 3)",
        )
        .await;
        db
    }

    #[tokio::test]
    async fn every_913_count_is_kept_as_a_click_and_a_rerun_is_a_no_op() {
        let db = db_before().await;
        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.expect("up");
        Migration
            .up(&manager)
            .await
            .expect("a second up is a no-op");
        let expected = vec![
            (
                "2026-11-07".into(),
                "study-fav".into(),
                "click".into(),
                82,
                None,
            ),
            (
                "2026-11-08".into(),
                "study-fav".into(),
                "click".into(),
                3,
                None,
            ),
        ];
        assert_eq!(rows(&db).await, expected);
        // A change of the same control on the same day is its own row now.
        exec(
            &db,
            "INSERT INTO ui_usage VALUES ('2026-11-08', '/ui/study', 'phone', 'study-fav', \
             'change', 1, 10, 10)",
        )
        .await;
        assert_eq!(rows(&db).await.len(), 3);
    }

    #[tokio::test]
    async fn a_swap_interrupted_after_the_create_or_the_copy_is_finished_without_a_loss() {
        for steps in [&[CREATE_NEXT][..], &[CREATE_NEXT, COPY_913_ROWS][..]] {
            let db = db_before().await;
            for sql in steps {
                exec(&db, sql).await;
            }
            Migration
                .up(&SchemaManager::new(&db))
                .await
                .expect("up finishes the swap");
            let counts: Vec<i64> = rows(&db).await.into_iter().map(|row| row.3).collect();
            assert_eq!(counts, vec![82, 3], "after {} step(s)", steps.len());
        }
    }

    #[tokio::test]
    async fn a_swap_interrupted_after_the_drop_is_finished_without_a_loss() {
        let db = db_before().await;
        exec(&db, CREATE_NEXT).await;
        exec(&db, COPY_913_ROWS).await;
        exec(&db, "DROP TABLE ui_usage").await;
        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up finishes the swap");
        assert_eq!(rows(&db).await.len(), 2);
    }
}
