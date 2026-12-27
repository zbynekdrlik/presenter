//! #1163 (owner 27.12.2026): the words of each stored sentence with the time
//! each was spoken, so another program can match the text to a recording. One
//! nullable TEXT column on `listen_transcript`, a JSON list (NULL = a row stored
//! before). Additive and idempotent like the translation's column.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        // `has_column` panics here: the crate is built without its SQLite part.
        let stands = db
            .query_one(sea_orm::Statement::from_string(
                sea_orm::DatabaseBackend::Sqlite,
                "SELECT 1 FROM pragma_table_info('listen_transcript') WHERE name = 'words'",
            ))
            .await?;
        if stands.is_none() {
            db.execute_unprepared("ALTER TABLE listen_transcript ADD COLUMN words TEXT NULL")
                .await?;
        }
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        // The column stays: an older server never reads it.
        Ok(())
    }
}
