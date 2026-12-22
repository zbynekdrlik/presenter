//! #1101: `place_questions`, a reader's own questions about a place and the
//! AI's answers. `kept_at` = the answer is part of the place's information: it
//! is laid over the article when read, so remaking the article never loses it.
//! Site-local. Additive + idempotent: a new `if_not_exists` table and index.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum PlaceQuestions {
    Table,
    Id,
    PlaceId,
    Question,
    Status,
    Answer,
    Model,
    AskedAt,
    ReadyAt,
    KeptAt,
    Error,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let when = |column| {
            ColumnDef::new(column)
                .timestamp_with_time_zone()
                .null()
                .to_owned()
        };
        manager
            .create_table(
                Table::create()
                    .table(PlaceQuestions::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PlaceQuestions::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(PlaceQuestions::PlaceId).text().not_null())
                    .col(ColumnDef::new(PlaceQuestions::Question).text().not_null())
                    .col(ColumnDef::new(PlaceQuestions::Status).text().not_null())
                    .col(ColumnDef::new(PlaceQuestions::Answer).text().null())
                    .col(ColumnDef::new(PlaceQuestions::Model).text().null())
                    .col(
                        ColumnDef::new(PlaceQuestions::AskedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(when(PlaceQuestions::ReadyAt))
                    .col(when(PlaceQuestions::KeptAt))
                    .col(ColumnDef::new(PlaceQuestions::Error).text().null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_place_questions_place")
                    .table(PlaceQuestions::Table)
                    .col(PlaceQuestions::PlaceId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(PlaceQuestions::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await
    }
}
