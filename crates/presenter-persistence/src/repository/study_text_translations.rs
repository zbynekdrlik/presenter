//! Other people's texts in Slovak (#1117): photo captions and video titles of
//! the study pages. One row per text, whichever places show it; a row without
//! a translation remembers an attempt that brought none.

use std::collections::{BTreeMap, HashMap};

use super::Repository;
use crate::entities::{place_ai_call, study_text_translation as translation};
use chrono::{DateTime, FixedOffset, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, NotSet, QueryFilter, Set};
use tracing::instrument;

/// What is stored about one text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextTranslation {
    /// `None` = asked at `at` without an answer.
    pub slovak: Option<String>,
    pub at: DateTime<FixedOffset>,
}

impl Repository {
    /// What is stored about `sources`, by the source text.
    pub async fn text_translations(
        &self,
        sources: &[String],
    ) -> anyhow::Result<HashMap<String, TextTranslation>> {
        let rows = translation::Entity::find()
            .filter(translation::Column::Source.is_in(sources))
            .all(&self.db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let held = TextTranslation {
                    slovak: row.slovak,
                    at: row.at,
                };
                (row.source, held)
            })
            .collect())
    }

    /// Keep translations (source → Slovak). `model` = who made them, `None`
    /// for a copy from the other hall.
    #[instrument(skip(self, found), fields(count = found.len()))]
    pub async fn store_text_translations(
        &self,
        found: &BTreeMap<String, String>,
        model: Option<&str>,
    ) -> anyhow::Result<()> {
        let rows = found
            .iter()
            .map(|(source, slovak)| (source.clone(), Some(slovak.clone())));
        self.put_text_translations(
            rows,
            model,
            OnConflict::column(translation::Column::Source)
                .update_columns([
                    translation::Column::Slovak,
                    translation::Column::Model,
                    translation::Column::At,
                ])
                .to_owned(),
        )
        .await
    }

    /// These texts were asked about now and got no answer. A translation
    /// already stored stays.
    #[instrument(skip(self, sources), fields(count = sources.len()))]
    pub async fn mark_texts_unanswered(&self, sources: &[String]) -> anyhow::Result<()> {
        self.put_text_translations(
            sources.iter().map(|source| (source.clone(), None)),
            None,
            OnConflict::column(translation::Column::Source)
                .update_column(translation::Column::At)
                .to_owned(),
        )
        .await
    }

    async fn put_text_translations(
        &self,
        rows: impl Iterator<Item = (String, Option<String>)>,
        model: Option<&str>,
        known: OnConflict,
    ) -> anyhow::Result<()> {
        let now = Utc::now().fixed_offset();
        let rows: Vec<translation::ActiveModel> = rows
            .map(|(source, slovak)| translation::ActiveModel {
                source: Set(source),
                slovak: Set(slovak),
                model: Set(model.map(str::to_string)),
                at: Set(now),
            })
            .collect();
        if rows.is_empty() {
            return Ok(());
        }
        translation::Entity::insert_many(rows)
            .on_conflict(known)
            .exec(&self.db)
            .await?;
        Ok(())
    }

    /// One paid AI call for the texts of `place_id` (the places' daily cap).
    pub async fn record_place_captions_call(&self, place_id: &str) -> anyhow::Result<()> {
        place_ai_call::ActiveModel {
            id: NotSet,
            at: Set(Utc::now().fixed_offset()),
            key: Set(format!("captions:{place_id}")),
        }
        .insert(&self.db)
        .await?;
        Ok(())
    }
}
