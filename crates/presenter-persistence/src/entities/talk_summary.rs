//! #1080: one summary of a recorded talk (`talk_summaries`, migration
//! `m20261214_000001_create_talk_summaries`). No relations and no sync
//! columns: site-local data.
use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "talk_summaries")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub url: String,
    pub video_id: String,
    pub title: Option<String>,
    /// `running` / `ready` / `failed`.
    pub status: String,
    /// A failed summary's Slovak reason.
    pub error: Option<String>,
    pub duration_s: Option<i32>,
    /// The ready summary's JSON (`presenter_core::talk_summary::SummaryBody`).
    pub body: Option<String>,
    /// The Access e-mail of whoever asked, NULL = unknown.
    pub created_by: Option<String>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
