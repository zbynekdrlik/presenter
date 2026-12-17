//! #1089: `place_stories`, what the study reader's place sheet tells (an AI
//! article per place, an era scene per KJV chapter), one row per key
//! (`article:<place id>` / `scene:<BOOK>.<chapter>`): the latest attempt's
//! status and the last ready body, kept while an update runs or after one
//! failed. `place_ai_calls` logs every paid AI call for the daily cap.
//! Site-local (no sync columns). Additive + idempotent per the repo DB
//! policy: new `if_not_exists` tables + index, never an edit of an applied
//! migration.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum PlaceStories {
    Table,
    Key,
    Status,
    Body,
    Model,
    PromptVersion,
    ReadyAt,
    StartedAt,
    Error,
}

#[derive(DeriveIden)]
enum PlaceAiCalls {
    Table,
    Id,
    At,
    Key,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(PlaceStories::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PlaceStories::Key)
                            .text()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(PlaceStories::Status).text().not_null())
                    .col(ColumnDef::new(PlaceStories::Body).text().null())
                    .col(ColumnDef::new(PlaceStories::Model).text().null())
                    .col(ColumnDef::new(PlaceStories::PromptVersion).integer().null())
                    .col(
                        ColumnDef::new(PlaceStories::ReadyAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(PlaceStories::StartedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(ColumnDef::new(PlaceStories::Error).text().null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table(PlaceAiCalls::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PlaceAiCalls::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(PlaceAiCalls::At)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(ColumnDef::new(PlaceAiCalls::Key).text().not_null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_place_ai_calls_at")
                    .table(PlaceAiCalls::Table)
                    .col(PlaceAiCalls::At)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Brand-new tables in this migration; a rollback simply removes them.
        manager
            .drop_table(
                Table::drop()
                    .table(PlaceAiCalls::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .drop_table(
                Table::drop()
                    .table(PlaceStories::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await
    }
}
