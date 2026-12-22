//! #1101: one reader's question about a place (`place_questions`, migration
//! `m20261222_000001_create_place_questions`). Site-local data.
use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "place_questions")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub place_id: String,
    pub question: String,
    /// `running` / `ready` / `failed`.
    pub status: String,
    /// The answer's JSON.
    pub answer: Option<String>,
    pub model: Option<String>,
    pub asked_at: DateTimeWithTimeZone,
    pub ready_at: Option<DateTimeWithTimeZone>,
    /// Set = part of the place's information.
    pub kept_at: Option<DateTimeWithTimeZone>,
    pub error: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
