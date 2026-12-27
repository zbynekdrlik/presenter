//! Sermons (#851 spec §7.1, §7.5). A sermon IS a Bible presentation (its slides
//! are what the operator, the tablet and the walls already play) plus a
//! `bible_sermons` row with its text (#1150). The server generates the slides
//! from the text; [`Repository::save_sermon_change`] stores text and slides
//! in ONE transaction guarded by the sermon's `revision`, so a stale write from
//! a second device is a 409 and never half-applied.

use std::collections::HashMap;

use anyhow::Context;
use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::prelude::DateTimeWithTimeZone;
use sea_orm::sea_query::{Expr, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
};
use tracing::instrument;

use super::presentation_order::move_to_top;
use super::presentations::bible_slide_to_active_model;
use crate::entities::{bible_presentation, bible_sermon, bible_slide};
use crate::repository::util::{parse_uuid, RepositoryError};
use crate::repository::Repository;
use presenter_core::bible::sermon::Document;
use presenter_core::{BiblePresentationId, BiblePresentationSlide};

/// The 409 of every stale sermon write (spec §7.5).
pub const SERMON_CONFLICT: &str = "sermon changed on another device";
pub const SERMON_NOT_FOUND: &str = "sermon not found";
const DATE_FORMAT: &str = "%Y-%m-%d";

/// A sermon to create: the presentation's name is `title`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSermon {
    pub title: String,
    pub service_date: NaiveDate,
    pub default_translation_code: String,
    pub secondary_translation_code: Option<String>,
    pub author_email: Option<String>,
}

/// The `bible_sermons` row with its presentation's name as the title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SermonRecord {
    pub id: BiblePresentationId,
    pub title: String,
    pub service_date: NaiveDate,
    pub default_translation_code: String,
    pub secondary_translation_code: Option<String>,
    pub author_email: Option<String>,
    pub text: String,
    pub revision: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One row of the sermon list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SermonSummary {
    pub id: BiblePresentationId,
    pub title: String,
    pub service_date: NaiveDate,
    pub author_email: Option<String>,
    pub place_count: usize,
    pub slide_count: usize,
    pub revision: i64,
    pub updated_at: DateTime<Utc>,
}

/// The whole new state of one sermon write: meta, text and the slides generated
/// from it.
#[derive(Debug, Clone, PartialEq)]
pub struct SermonWrite {
    pub expected_revision: i64,
    pub title: String,
    pub service_date: NaiveDate,
    pub secondary_translation_code: Option<String>,
    pub text: String,
    pub slides: Vec<BiblePresentationSlide>,
}

#[derive(Debug, FromQueryResult)]
struct SlideTotal {
    presentation_id: String,
    slide_count: i64,
}

impl Repository {
    /// Create the presentation and its sermon row (revision 0) in one
    /// transaction.
    #[instrument(skip_all)]
    pub async fn create_sermon(&self, new: &NewSermon) -> anyhow::Result<SermonRecord> {
        let id = BiblePresentationId::new();
        let now = Utc::now();
        let txn = self.db.begin().await?;
        bible_presentation::Entity::insert(bible_presentation::ActiveModel {
            id: Set(id.to_string()),
            name: Set(new.title.clone()),
            created_at: Set(now.into()),
            position: Set(0),
            archived_at: Set(None),
        })
        .exec(&txn)
        .await?;
        move_to_top(&txn, &id.to_string()).await?;
        bible_sermon::Entity::insert(bible_sermon::ActiveModel {
            presentation_id: Set(id.to_string()),
            service_date: Set(new.service_date.format(DATE_FORMAT).to_string()),
            default_translation_code: Set(new.default_translation_code.clone()),
            secondary_translation_code: Set(new.secondary_translation_code.clone()),
            author_email: Set(new.author_email.clone()),
            text: Set(String::new()),
            revision: Set(0),
            created_at: Set(now.into()),
            updated_at: Set(now.into()),
        })
        .exec(&txn)
        .await?;
        txn.commit().await?;
        Ok(SermonRecord {
            id,
            title: new.title.clone(),
            service_date: new.service_date,
            default_translation_code: new.default_translation_code.clone(),
            secondary_translation_code: new.secondary_translation_code.clone(),
            author_email: new.author_email.clone(),
            text: String::new(),
            revision: 0,
            created_at: now,
            updated_at: now,
        })
    }

    /// The sermon; `None` when `id` is no sermon.
    #[instrument(skip_all)]
    pub async fn fetch_sermon(
        &self,
        id: BiblePresentationId,
    ) -> anyhow::Result<Option<SermonRecord>> {
        let id_str = id.to_string();
        let Some(row) = bible_sermon::Entity::find_by_id(id_str.clone())
            .one(&self.db)
            .await?
        else {
            return Ok(None);
        };
        let title = bible_presentation::Entity::find_by_id(id_str.clone())
            .one(&self.db)
            .await?
            .map(|presentation| presentation.name)
            .ok_or(RepositoryError::NotFound(SERMON_NOT_FOUND))?;
        sermon_from_model(row, title).map(Some)
    }

    /// Every sermon not archived, by service date, with its place and slide
    /// counts. An archived sermon (by hand or after a month, #940) leaves the
    /// study's list and its „Pridať do kázne“ choice; the Prepared tab's
    /// archive brings it back.
    #[instrument(skip_all)]
    pub async fn list_sermon_summaries(&self) -> anyhow::Result<Vec<SermonSummary>> {
        let rows = bible_sermon::Entity::find()
            .order_by_asc(bible_sermon::Column::ServiceDate)
            .order_by_asc(bible_sermon::Column::CreatedAt)
            .all(&self.db)
            .await?;
        let names: HashMap<String, String> = bible_presentation::Entity::find()
            .filter(
                bible_presentation::Column::Id
                    .is_in(rows.iter().map(|row| row.presentation_id.clone())),
            )
            .filter(bible_presentation::Column::ArchivedAt.is_null())
            .all(&self.db)
            .await?
            .into_iter()
            .map(|presentation| (presentation.id, presentation.name))
            .collect();
        let totals = slide_totals(&self.db).await?;
        let mut summaries = Vec::with_capacity(rows.len());
        for row in rows {
            let slide_count = totals.get(&row.presentation_id).copied().unwrap_or(0);
            // Not among the names = its presentation is archived.
            let Some(title) = names.get(&row.presentation_id).cloned() else {
                continue;
            };
            let sermon = sermon_from_model(row, title)?;
            summaries.push(SermonSummary {
                id: sermon.id,
                title: sermon.title,
                service_date: sermon.service_date,
                author_email: sermon.author_email,
                place_count: Document::read(&sermon.text).places.len(),
                slide_count,
                revision: sermon.revision,
                updated_at: sermon.updated_at,
            });
        }
        Ok(summaries)
    }

    /// The sermons whose service date is `date`, oldest first.
    #[instrument(skip_all)]
    pub async fn sermon_ids_on(&self, date: NaiveDate) -> anyhow::Result<Vec<BiblePresentationId>> {
        // An archived sermon is not handed to the console or tablet (#874).
        let archived = Query::select()
            .column(bible_presentation::Column::Id)
            .from(bible_presentation::Entity)
            .and_where(bible_presentation::Column::ArchivedAt.is_not_null())
            .to_owned();
        let rows = bible_sermon::Entity::find()
            .filter(bible_sermon::Column::ServiceDate.eq(date.format(DATE_FORMAT).to_string()))
            .filter(bible_sermon::Column::PresentationId.not_in_subquery(archived))
            .order_by_asc(bible_sermon::Column::CreatedAt)
            .all(&self.db)
            .await?;
        sermon_ids(rows)
    }

    /// #940: the sermons still in the active list whose service date is in
    /// `from..before` (`from = None` = no lower bound), oldest first, with that
    /// date — the automatic archive's input.
    #[instrument(skip_all)]
    pub async fn active_sermons_dated(
        &self,
        from: Option<NaiveDate>,
        before: NaiveDate,
    ) -> anyhow::Result<Vec<(BiblePresentationId, NaiveDate)>> {
        let archived = Query::select()
            .column(bible_presentation::Column::Id)
            .from(bible_presentation::Entity)
            .and_where(bible_presentation::Column::ArchivedAt.is_not_null())
            .to_owned();
        let mut query = bible_sermon::Entity::find()
            .filter(bible_sermon::Column::ServiceDate.lt(before.format(DATE_FORMAT).to_string()))
            .filter(bible_sermon::Column::PresentationId.not_in_subquery(archived));
        if let Some(from) = from {
            query = query.filter(
                bible_sermon::Column::ServiceDate.gte(from.format(DATE_FORMAT).to_string()),
            );
        }
        let rows = query
            .order_by_asc(bible_sermon::Column::ServiceDate)
            .all(&self.db)
            .await?;
        let mut sermons = Vec::with_capacity(rows.len());
        for row in rows {
            let date = parse_date(&row.service_date)?;
            let id = BiblePresentationId::from_uuid(parse_uuid(&row.presentation_id)?);
            sermons.push((id, date));
        }
        Ok(sermons)
    }

    /// The sermons whose service date is `date` or later, by date.
    #[instrument(skip_all)]
    pub async fn sermon_ids_from(
        &self,
        date: NaiveDate,
    ) -> anyhow::Result<Vec<BiblePresentationId>> {
        let rows = bible_sermon::Entity::find()
            .filter(bible_sermon::Column::ServiceDate.gte(date.format(DATE_FORMAT).to_string()))
            .order_by_asc(bible_sermon::Column::ServiceDate)
            .all(&self.db)
            .await?;
        sermon_ids(rows)
    }

    /// Whether the presentation is a sermon (its slides are generated).
    #[instrument(skip_all)]
    pub async fn is_sermon(&self, id: BiblePresentationId) -> anyhow::Result<bool> {
        Ok(bible_sermon::Entity::find_by_id(id.to_string())
            .one(&self.db)
            .await?
            .is_some())
    }

    /// The service date of every sermon, by presentation id (the
    /// `sermon_date` of presentation summaries and details).
    pub(super) async fn sermon_dates(&self) -> anyhow::Result<HashMap<String, NaiveDate>> {
        let mut dates = HashMap::new();
        for row in bible_sermon::Entity::find().all(&self.db).await? {
            let date = parse_date(&row.service_date)?;
            dates.insert(row.presentation_id, date);
        }
        Ok(dates)
    }

    /// The service date of one presentation; `None` for a plain presentation.
    pub(super) async fn sermon_date_of(
        &self,
        presentation_id: &str,
    ) -> anyhow::Result<Option<NaiveDate>> {
        bible_sermon::Entity::find_by_id(presentation_id.to_string())
            .one(&self.db)
            .await?
            .map(|row| parse_date(&row.service_date))
            .transpose()
    }

    /// Store one sermon write (spec §7.5) in ONE transaction: bump the revision
    /// only when it still equals `expected_revision` (else `Conflict` → 409, or
    /// `NotFound` → 404 when the sermon is gone), then the meta, the text and
    /// the slides. Returns the new revision.
    #[instrument(skip_all)]
    pub async fn save_sermon_change(
        &self,
        id: BiblePresentationId,
        write: &SermonWrite,
    ) -> anyhow::Result<i64> {
        let id_str = id.to_string();
        let now: DateTimeWithTimeZone = Utc::now().into();
        let txn = self.db.begin().await?;
        let bumped = bible_sermon::Entity::update_many()
            .col_expr(
                bible_sermon::Column::Revision,
                Expr::col(bible_sermon::Column::Revision).add(1),
            )
            .col_expr(bible_sermon::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                bible_sermon::Column::ServiceDate,
                Expr::value(write.service_date.format(DATE_FORMAT).to_string()),
            )
            .col_expr(
                bible_sermon::Column::SecondaryTranslationCode,
                Expr::value(write.secondary_translation_code.clone()),
            )
            .col_expr(bible_sermon::Column::Text, Expr::value(write.text.clone()))
            .filter(bible_sermon::Column::PresentationId.eq(id_str.clone()))
            .filter(bible_sermon::Column::Revision.eq(write.expected_revision))
            .exec(&txn)
            .await?;
        if bumped.rows_affected == 0 {
            let exists = bible_sermon::Entity::find_by_id(id_str.clone())
                .one(&txn)
                .await?
                .is_some();
            let refusal = if exists {
                RepositoryError::Conflict(SERMON_CONFLICT)
            } else {
                RepositoryError::NotFound(SERMON_NOT_FOUND)
            };
            return Err(refusal.into());
        }
        bible_presentation::Entity::update_many()
            .col_expr(
                bible_presentation::Column::Name,
                Expr::value(write.title.clone()),
            )
            .filter(bible_presentation::Column::Id.eq(id_str.clone()))
            .exec(&txn)
            .await?;
        replace_slides(&txn, &id_str, &write.slides).await?;
        txn.commit().await?;
        Ok(write.expected_revision + 1)
    }
}

async fn replace_slides<C: ConnectionTrait>(
    txn: &C,
    presentation_id: &str,
    slides: &[BiblePresentationSlide],
) -> anyhow::Result<()> {
    bible_slide::Entity::delete_many()
        .filter(bible_slide::Column::PresentationId.eq(presentation_id.to_string()))
        .exec(txn)
        .await?;
    for (order, slide) in slides.iter().enumerate() {
        let mut normalized = slide.clone();
        normalized.order = u32::try_from(order).context("too many sermon slides")?;
        bible_slide::Entity::insert(bible_slide_to_active_model(&normalized, presentation_id)?)
            .exec(txn)
            .await?;
    }
    Ok(())
}

/// The number of slides of every presentation that has some.
async fn slide_totals<C: ConnectionTrait>(db: &C) -> anyhow::Result<HashMap<String, usize>> {
    let rows = bible_slide::Entity::find()
        .select_only()
        .column(bible_slide::Column::PresentationId)
        .column_as(Expr::col(bible_slide::Column::Id).count(), "slide_count")
        .group_by(bible_slide::Column::PresentationId)
        .into_model::<SlideTotal>()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let slides = usize::try_from(row.slide_count).unwrap_or(0);
            (row.presentation_id, slides)
        })
        .collect())
}

fn sermon_ids(rows: Vec<bible_sermon::Model>) -> anyhow::Result<Vec<BiblePresentationId>> {
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        ids.push(BiblePresentationId::from_uuid(parse_uuid(
            &row.presentation_id,
        )?));
    }
    Ok(ids)
}

fn parse_date(raw: &str) -> anyhow::Result<NaiveDate> {
    NaiveDate::parse_from_str(raw, DATE_FORMAT)
        .with_context(|| format!("invalid sermon service_date '{raw}' in the database"))
}

fn sermon_from_model(model: bible_sermon::Model, title: String) -> anyhow::Result<SermonRecord> {
    Ok(SermonRecord {
        id: BiblePresentationId::from_uuid(parse_uuid(&model.presentation_id)?),
        title,
        service_date: parse_date(&model.service_date)?,
        default_translation_code: model.default_translation_code,
        secondary_translation_code: model.secondary_translation_code,
        author_email: model.author_email,
        text: model.text,
        revision: model.revision,
        created_at: model.created_at.with_timezone(&Utc),
        updated_at: model.updated_at.with_timezone(&Utc),
    })
}

#[cfg(test)]
mod tests;
