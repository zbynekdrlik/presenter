//! #1089: one stored place story (`place_stories`, migration
//! `m20261217_000001_create_place_stories`): an AI article of a place or the
//! era scene of a chapter. Site-local data.
use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "place_stories")]
pub struct Model {
    /// `article:<place id>` / `scene:<BOOK>.<chapter>`.
    #[sea_orm(primary_key, auto_increment = false)]
    pub key: String,
    /// The latest attempt: `running` / `ready` / `failed`.
    pub status: String,
    /// The last ready result's JSON, kept while an update runs or after it failed.
    pub body: Option<String>,
    pub model: Option<String>,
    pub prompt_version: Option<i32>,
    pub ready_at: Option<DateTimeWithTimeZone>,
    pub started_at: DateTimeWithTimeZone,
    /// The latest failed attempt's Slovak reason.
    pub error: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
