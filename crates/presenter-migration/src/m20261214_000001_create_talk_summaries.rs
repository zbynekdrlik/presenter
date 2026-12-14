//! #1080: `talk_summaries`, the summaries of recorded talks (a YouTube
//! video's points, verses and meaning in Slovak) the Study page lists. One
//! row per summary; `body` is the stored JSON of a ready one
//! (`presenter_core::talk_summary::SummaryBody`). Site-local (no sync
//! columns). Additive + idempotent per the repo DB policy (prod data): a new
//! `if_not_exists` table + index, never an edit of an applied migration.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum TalkSummaries {
    Table,
    Id,
    Url,
    VideoId,
    Title,
    Status,
    Error,
    DurationS,
    Body,
    CreatedBy,
    CreatedAt,
    UpdatedAt,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(TalkSummaries::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(TalkSummaries::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(TalkSummaries::Url).text().not_null())
                    .col(ColumnDef::new(TalkSummaries::VideoId).text().not_null())
                    .col(ColumnDef::new(TalkSummaries::Title).text().null())
                    .col(ColumnDef::new(TalkSummaries::Status).text().not_null())
                    .col(ColumnDef::new(TalkSummaries::Error).text().null())
                    .col(ColumnDef::new(TalkSummaries::DurationS).integer().null())
                    .col(ColumnDef::new(TalkSummaries::Body).text().null())
                    .col(ColumnDef::new(TalkSummaries::CreatedBy).text().null())
                    .col(
                        ColumnDef::new(TalkSummaries::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(TalkSummaries::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_talk_summaries_video_id")
                    .table(TalkSummaries::Table)
                    .col(TalkSummaries::VideoId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Brand-new table in this migration; a rollback simply removes it.
        manager
            .drop_table(
                Table::drop()
                    .table(TalkSummaries::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement};

    async fn exec(db: &DatabaseConnection, sql: &str) -> Result<sea_orm::ExecResult, DbErr> {
        db.execute(Statement::from_string(DbBackend::Sqlite, sql.to_string()))
            .await
    }

    #[tokio::test]
    async fn up_adds_the_table_keeps_other_data_and_runs_twice() {
        let db = Database::connect("sqlite::memory:").await.expect("connect");
        exec(
            &db,
            "CREATE TABLE app_settings (key TEXT PRIMARY KEY, value TEXT)",
        )
        .await
        .expect("existing table");
        exec(&db, "INSERT INTO app_settings VALUES ('k', 'v')")
            .await
            .expect("existing row");
        let select = "SELECT id, url, video_id, title, status, error, duration_s, body, \
                      created_by, created_at, updated_at FROM talk_summaries";
        assert!(exec(&db, select).await.is_err(), "no table before up");

        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.expect("migration up");
        Migration.up(&manager).await.expect("idempotent second up");

        assert!(exec(&db, select).await.is_ok(), "every column exists");
        let kept = db
            .query_one(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT COUNT(*) AS n FROM app_settings".to_string(),
            ))
            .await
            .expect("query")
            .expect("row")
            .try_get_by::<i64, _>("n")
            .expect("count");
        assert_eq!(kept, 1, "other tables untouched");
    }
}
