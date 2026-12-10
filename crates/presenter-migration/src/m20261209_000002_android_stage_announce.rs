//! #1062: a stage display announces itself. Three nullable columns on
//! `android_stage_displays`: `device_id` (the stage page identity bound to the
//! row), `announced_host` + `announced_at` (where and when it last announced
//! itself). NULL = never announced / not bound yet. Additive + idempotent per
//! the repo DB policy: SQLite has no `ADD COLUMN IF NOT EXISTS`, so each
//! column is looked up first; never an edit of an applied migration.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const COLUMNS: [(&str, &str); 3] = [
    ("device_id", "TEXT NULL"),
    ("announced_host", "TEXT NULL"),
    ("announced_at", "TEXT NULL"),
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        for (name, kind) in COLUMNS {
            let result = db
                .query_one(sea_orm::Statement::from_string(
                    sea_orm::DatabaseBackend::Sqlite,
                    format!(
                        "SELECT COUNT(*) AS cnt FROM pragma_table_info('android_stage_displays') \
                         WHERE name = '{name}'"
                    ),
                ))
                .await?;
            let has_column = match result {
                Some(row) => row.try_get::<i32>("", "cnt")? > 0,
                None => false,
            };
            if !has_column {
                db.execute(sea_orm::Statement::from_string(
                    sea_orm::DatabaseBackend::Sqlite,
                    format!("ALTER TABLE android_stage_displays ADD COLUMN {name} {kind}"),
                ))
                .await?;
            }
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // A non-destructive addition: nothing to undo (an older binary never
        // reads the columns).
        let _ = manager;
        Ok(())
    }
}
