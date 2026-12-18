//! The place stories' store (#1089): one row per story key with the latest
//! attempt's status and the last ready body, and the log of paid AI calls the
//! daily cap counts. The job's rules (one at a time per key, the cap, the
//! peer copy) live in the server's `place_story` module.

use super::Repository;
use crate::entities::{place_ai_call, place_story};
use chrono::{DateTime, FixedOffset, Utc};
use presenter_core::bible::place_story::{StoryKey, StoryStatus};
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, NotSet, PaginatorTrait, QueryFilter, Set,
};
use tracing::instrument;

/// A stored row the server cannot use (an internal data fault, 500).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlaceStoryRowError {
    #[error("place_stories row {key}: unknown key")]
    Key { key: String },
    #[error("place_stories row {key}: unknown status {status:?}")]
    Status { key: String, status: String },
}

/// One stored story: the latest attempt and the last ready result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceStoryRow {
    pub key: StoryKey,
    pub status: StoryStatus,
    /// The last ready result's JSON.
    pub body: Option<String>,
    pub model: Option<String>,
    pub prompt_version: Option<u32>,
    /// RFC 3339.
    pub ready_at: Option<String>,
    /// RFC 3339.
    pub started_at: String,
    pub error: Option<String>,
}

fn to_row(model: place_story::Model) -> Result<PlaceStoryRow, PlaceStoryRowError> {
    let key = StoryKey::parse(&model.key).ok_or_else(|| PlaceStoryRowError::Key {
        key: model.key.clone(),
    })?;
    let status = StoryStatus::parse(&model.status).ok_or_else(|| PlaceStoryRowError::Status {
        key: model.key.clone(),
        status: model.status.clone(),
    })?;
    Ok(PlaceStoryRow {
        key,
        status,
        body: model.body,
        model: model.model,
        prompt_version: model.prompt_version.and_then(|v| u32::try_from(v).ok()),
        ready_at: model.ready_at.map(|at| at.to_rfc3339()),
        started_at: model.started_at.to_rfc3339(),
        error: model.error,
    })
}

fn parse_time(text: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(text).ok()
}

impl Repository {
    /// The stored story of `key`; `None` = never asked for.
    pub async fn place_story(&self, key: &StoryKey) -> anyhow::Result<Option<PlaceStoryRow>> {
        let model = place_story::Entity::find_by_id(key.as_text())
            .one(&self.db)
            .await?;
        Ok(model.map(to_row).transpose()?)
    }

    /// An attempt starts: the row is created `running`, or an existing one
    /// turns `running` with its error cleared and its last body KEPT (the
    /// sheet shows it while the update runs).
    #[instrument(skip(self))]
    pub async fn begin_place_story(&self, key: &StoryKey) -> anyhow::Result<PlaceStoryRow> {
        let now = Utc::now().fixed_offset();
        let model = place_story::ActiveModel {
            key: Set(key.as_text()),
            status: Set(StoryStatus::Running.as_str().to_string()),
            body: Set(None),
            model: Set(None),
            prompt_version: Set(None),
            ready_at: Set(None),
            started_at: Set(now),
            error: Set(None),
        };
        place_story::Entity::insert(model)
            .on_conflict(
                OnConflict::column(place_story::Column::Key)
                    .update_columns([
                        place_story::Column::Status,
                        place_story::Column::StartedAt,
                        place_story::Column::Error,
                    ])
                    .to_owned(),
            )
            .exec(&self.db)
            .await?;
        self.place_story(key).await?.ok_or_else(|| {
            anyhow::anyhow!("place story {} vanished after its start", key.as_text())
        })
    }

    /// The attempt is ready: its body replaces the stored one.
    #[instrument(skip(self, body))]
    pub async fn finish_place_story(
        &self,
        key: &StoryKey,
        body: &str,
        model: &str,
        prompt_version: u32,
    ) -> anyhow::Result<()> {
        self.update_place_story(key, |row| {
            row.status = Set(StoryStatus::Ready.as_str().to_string());
            row.body = Set(Some(body.to_string()));
            row.model = Set(Some(model.to_string()));
            row.prompt_version = Set(i32::try_from(prompt_version).ok());
            row.ready_at = Set(Some(Utc::now().fixed_offset()));
            row.error = Set(None);
        })
        .await
    }

    /// The attempt failed: the stored body (if any) stays.
    #[instrument(skip(self))]
    pub async fn fail_place_story(&self, key: &StoryKey, error: &str) -> anyhow::Result<()> {
        self.update_place_story(key, |row| {
            row.status = Set(StoryStatus::Failed.as_str().to_string());
            row.error = Set(Some(error.to_string()));
        })
        .await
    }

    /// Every story still `running` fails with `error` (a restart ended its
    /// job); returns how many.
    #[instrument(skip(self))]
    pub async fn fail_running_place_stories(&self, error: &str) -> anyhow::Result<u64> {
        let result = place_story::Entity::update_many()
            .col_expr(
                place_story::Column::Status,
                Expr::value(StoryStatus::Failed.as_str()),
            )
            .col_expr(place_story::Column::Error, Expr::value(error))
            .filter(place_story::Column::Status.eq(StoryStatus::Running.as_str()))
            .exec(&self.db)
            .await?;
        Ok(result.rows_affected)
    }

    /// A ready story copied from the other site: its body, model, prompt
    /// version and date as that site stored them.
    #[instrument(skip(self, row), fields(key = %key.as_text()))]
    pub async fn store_copied_place_story(
        &self,
        key: &StoryKey,
        row: &PlaceStoryRow,
    ) -> anyhow::Result<()> {
        let now = Utc::now().fixed_offset();
        let ready_at = row.ready_at.as_deref().and_then(parse_time).unwrap_or(now);
        let model = place_story::ActiveModel {
            key: Set(key.as_text()),
            status: Set(StoryStatus::Ready.as_str().to_string()),
            body: Set(row.body.clone()),
            model: Set(row.model.clone()),
            prompt_version: Set(row.prompt_version.and_then(|v| i32::try_from(v).ok())),
            ready_at: Set(Some(ready_at)),
            started_at: Set(now),
            error: Set(None),
        };
        place_story::Entity::insert(model)
            .on_conflict(
                OnConflict::column(place_story::Column::Key)
                    .update_columns([
                        place_story::Column::Status,
                        place_story::Column::Body,
                        place_story::Column::Model,
                        place_story::Column::PromptVersion,
                        place_story::Column::ReadyAt,
                        place_story::Column::StartedAt,
                        place_story::Column::Error,
                    ])
                    .to_owned(),
            )
            .exec(&self.db)
            .await?;
        Ok(())
    }

    /// One paid AI call for `key`.
    pub async fn record_place_ai_call(&self, key: &StoryKey) -> anyhow::Result<()> {
        place_ai_call::ActiveModel {
            id: NotSet,
            at: Set(Utc::now().fixed_offset()),
            key: Set(key.as_text()),
        }
        .insert(&self.db)
        .await?;
        Ok(())
    }

    /// Paid AI calls at or after `since` (the daily cap).
    pub async fn count_place_ai_calls_since(
        &self,
        since: DateTime<FixedOffset>,
    ) -> anyhow::Result<u64> {
        // The calls are stored in UTC and SQLite compares the text: the
        // moment in another offset would miss the first hours of a local day.
        let since = since.with_timezone(&Utc).fixed_offset();
        Ok(place_ai_call::Entity::find()
            .filter(place_ai_call::Column::At.gte(since))
            .count(&self.db)
            .await?)
    }

    async fn update_place_story(
        &self,
        key: &StoryKey,
        change: impl FnOnce(&mut place_story::ActiveModel),
    ) -> anyhow::Result<()> {
        let model = place_story::Entity::find_by_id(key.as_text())
            .one(&self.db)
            .await?
            .ok_or_else(|| anyhow::anyhow!("place story {} not found", key.as_text()))?;
        let mut active: place_story::ActiveModel = model.into();
        change(&mut active);
        active.update(&self.db).await?;
        Ok(())
    }
}
