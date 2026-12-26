//! #1137: `ai_calls`, one row per answered call of the AI: what it was for,
//! which model, what the provider charged. Read as sums per month and
//! purpose. Site-local (no sync columns). Additive + idempotent.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(
            "CREATE TABLE IF NOT EXISTS ai_calls (\
             id INTEGER PRIMARY KEY AUTOINCREMENT, \
             at TEXT NOT NULL, \
             purpose TEXT NOT NULL, \
             model TEXT NOT NULL, \
             prompt_tokens BIGINT NULL, \
             completion_tokens BIGINT NULL, \
             cost_usd REAL NULL)",
        )
        .await?;
        db.execute_unprepared("CREATE INDEX IF NOT EXISTS idx_ai_calls_at ON ai_calls (at)")
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("DROP TABLE IF EXISTS ai_calls")
            .await?;
        Ok(())
    }
}
