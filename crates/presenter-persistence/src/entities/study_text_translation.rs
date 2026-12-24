//! #1117: one text in Slovak (`study_text_translations`, migration
//! `m20261223_000002_create_study_text_translations`). Site-local data.
use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "study_text_translations")]
pub struct Model {
    /// The text as its author wrote it.
    #[sea_orm(primary_key, auto_increment = false)]
    pub source: String,
    /// `None` = asked at `at` without an answer.
    pub slovak: Option<String>,
    /// `None` also for a copy from the other hall.
    pub model: Option<String>,
    pub at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
