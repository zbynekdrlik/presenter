//! #852 (owner 08.12.2026): the Slovak translation of each stored guest
//! sentence (Soniox one-way translation in the same stream), so a restart
//! mid-sermon keeps what the interpreter taps. One nullable TEXT column on
//! `listen_transcript` (NULL = no translation came: translation off, a row
//! stored before). Additive + idempotent per the repo DB policy: SQLite has no
//! `ADD COLUMN IF NOT EXISTS`, so the column is looked up first; never an edit
//! of the applied create migration.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        let result = db
            .query_one(sea_orm::Statement::from_string(
                sea_orm::DatabaseBackend::Sqlite,
                "SELECT COUNT(*) AS cnt FROM pragma_table_info('listen_transcript') \
                 WHERE name = 'translation'",
            ))
            .await?;
        let has_column = match result {
            Some(row) => row.try_get::<i32>("", "cnt")? > 0,
            None => false,
        };
        if !has_column {
            db.execute(sea_orm::Statement::from_string(
                sea_orm::DatabaseBackend::Sqlite,
                "ALTER TABLE listen_transcript ADD COLUMN translation TEXT NULL",
            ))
            .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // A non-destructive addition: nothing to undo (the column stays NULL
        // for an older binary, which never reads it).
        let _ = manager;
        Ok(())
    }
}
