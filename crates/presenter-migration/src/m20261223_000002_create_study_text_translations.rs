//! #1117: `study_text_translations`, other people's texts of the study pages
//! (photo captions, video titles) in Slovak, each paid for once. No `slovak`
//! = asked at `at` without an answer. Site-local, copied between the halls
//! over the places' own reads. Additive + idempotent: a new `if_not_exists`
//! table.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum StudyTextTranslations {
    Table,
    Source,
    Slovak,
    Model,
    At,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(StudyTextTranslations::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(StudyTextTranslations::Source)
                            .text()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(StudyTextTranslations::Slovak).text().null())
                    .col(ColumnDef::new(StudyTextTranslations::Model).text().null())
                    .col(
                        ColumnDef::new(StudyTextTranslations::At)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(StudyTextTranslations::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await
    }
}
