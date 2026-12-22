//! The readers' questions about places (#1101). An answer is kept as part of
//! the place's information by `kept_at` alone: nothing is copied into the
//! stored article, so remaking that never loses it.

use super::Repository;
use crate::entities::{place_ai_call, place_question};
use chrono::{DateTime, FixedOffset, Utc};
use presenter_core::bible::place_story::StoryStatus;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, NotSet, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use tracing::instrument;

/// One stored question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceQuestionRow {
    pub id: i32,
    pub place_id: String,
    pub question: String,
    pub status: StoryStatus,
    /// The answer's JSON.
    pub answer: Option<String>,
    pub asked_at: DateTime<FixedOffset>,
    pub kept: bool,
    pub error: Option<String>,
}

fn to_row(model: place_question::Model) -> anyhow::Result<PlaceQuestionRow> {
    let status = StoryStatus::parse(&model.status).ok_or_else(|| {
        anyhow::anyhow!(
            "place_questions row {}: unknown status {:?}",
            model.id,
            model.status
        )
    })?;
    Ok(PlaceQuestionRow {
        id: model.id,
        place_id: model.place_id,
        question: model.question,
        status,
        answer: model.answer,
        asked_at: model.asked_at,
        kept: model.kept_at.is_some(),
        error: model.error,
    })
}

impl Repository {
    /// The place's questions, the oldest first.
    pub async fn place_questions(&self, place_id: &str) -> anyhow::Result<Vec<PlaceQuestionRow>> {
        place_question::Entity::find()
            .filter(place_question::Column::PlaceId.eq(place_id))
            .order_by_asc(place_question::Column::Id)
            .all(&self.db)
            .await?
            .into_iter()
            .map(to_row)
            .collect()
    }

    /// A question whose answer a job starts to look for, and its paid call.
    /// `replaces` = a failed question of the place this one stands for.
    #[instrument(skip(self, question))]
    pub async fn begin_place_question(
        &self,
        place_id: &str,
        question: &str,
        replaces: Option<i32>,
    ) -> anyhow::Result<PlaceQuestionRow> {
        let now = Utc::now().fixed_offset();
        let txn = self.db.begin().await?;
        let row = place_question::ActiveModel {
            id: NotSet,
            place_id: Set(place_id.to_string()),
            question: Set(question.to_string()),
            status: Set(StoryStatus::Running.as_str().to_string()),
            answer: Set(None),
            model: Set(None),
            asked_at: Set(now),
            ready_at: Set(None),
            kept_at: Set(None),
            error: Set(None),
        }
        .insert(&txn)
        .await?;
        place_ai_call::ActiveModel {
            id: NotSet,
            at: Set(now),
            key: Set(format!("question:{}", row.id)),
        }
        .insert(&txn)
        .await?;
        if let Some(failed) = replaces {
            place_question::Entity::delete_many()
                .filter(place_question::Column::Id.eq(failed))
                .filter(place_question::Column::PlaceId.eq(place_id))
                .filter(place_question::Column::Status.ne(StoryStatus::Ready.as_str()))
                .exec(&txn)
                .await?;
        }
        txn.commit().await?;
        to_row(row)
    }

    /// The job's end. A question dropped meanwhile stays dropped.
    #[instrument(skip(self, outcome))]
    pub async fn end_place_question(
        &self,
        id: i32,
        outcome: Result<&str, &str>,
        model: &str,
    ) -> anyhow::Result<()> {
        let update =
            place_question::Entity::update_many().filter(place_question::Column::Id.eq(id));
        let set = |update: sea_orm::UpdateMany<place_question::Entity>, status: StoryStatus| {
            update.col_expr(place_question::Column::Status, Expr::value(status.as_str()))
        };
        let update = match outcome {
            Ok(answer) => set(update, StoryStatus::Ready)
                .col_expr(place_question::Column::Answer, Expr::value(answer))
                .col_expr(place_question::Column::Model, Expr::value(model))
                .col_expr(
                    place_question::Column::ReadyAt,
                    Expr::value(Utc::now().fixed_offset()),
                ),
            Err(reason) => set(update, StoryStatus::Failed)
                .col_expr(place_question::Column::Error, Expr::value(reason)),
        };
        update.exec(&self.db).await?;
        Ok(())
    }

    /// Put an answered question into the place's information, or take it out.
    /// `false` = the place has no such answered question.
    #[instrument(skip(self))]
    pub async fn keep_place_question(
        &self,
        place_id: &str,
        id: i32,
        keep: bool,
    ) -> anyhow::Result<bool> {
        let kept_at = keep.then(|| Utc::now().fixed_offset());
        let result = place_question::Entity::update_many()
            .col_expr(place_question::Column::KeptAt, Expr::value(kept_at))
            .filter(place_question::Column::Id.eq(id))
            .filter(place_question::Column::PlaceId.eq(place_id))
            .filter(place_question::Column::Status.eq(StoryStatus::Ready.as_str()))
            .exec(&self.db)
            .await?;
        Ok(result.rows_affected > 0)
    }

    /// Drop a question that is not part of the information; `false` = none such.
    #[instrument(skip(self))]
    pub async fn drop_place_question(&self, place_id: &str, id: i32) -> anyhow::Result<bool> {
        let result = place_question::Entity::delete_many()
            .filter(place_question::Column::Id.eq(id))
            .filter(place_question::Column::PlaceId.eq(place_id))
            .filter(place_question::Column::KeptAt.is_null())
            .exec(&self.db)
            .await?;
        Ok(result.rows_affected > 0)
    }

    /// Every question still `running` fails with `error` (a restart).
    #[instrument(skip(self))]
    pub async fn fail_running_place_questions(&self, error: &str) -> anyhow::Result<u64> {
        let result = place_question::Entity::update_many()
            .col_expr(
                place_question::Column::Status,
                Expr::value(StoryStatus::Failed.as_str()),
            )
            .col_expr(place_question::Column::Error, Expr::value(error))
            .filter(place_question::Column::Status.eq(StoryStatus::Running.as_str()))
            .exec(&self.db)
            .await?;
        Ok(result.rows_affected)
    }
}
