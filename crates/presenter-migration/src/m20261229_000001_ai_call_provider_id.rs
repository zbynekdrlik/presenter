//! #1187: Soniox tells the price of a request only in its own log, which is read
//! again and again. `ai_calls.provider_id` is the request's name there, so each
//! is kept once (NULL = a call whose answer named its price). Additive and
//! idempotent.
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
                "SELECT 1 FROM pragma_table_info('ai_calls') WHERE name = 'provider_id'",
            ))
            .await?;
        if stands.is_none() {
            db.execute_unprepared("ALTER TABLE ai_calls ADD COLUMN provider_id TEXT NULL")
                .await?;
        }
        db.execute_unprepared(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_ai_calls_provider_id ON ai_calls (provider_id)",
        )
        .await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        // The column stays: an older server never reads it.
        Ok(())
    }
}
