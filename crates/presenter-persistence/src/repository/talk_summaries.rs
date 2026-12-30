//! The talk summaries' store (#1080): plain writes and reads over
//! `talk_summaries`. The job's rules (one at a time, what "again" means) live
//! in the server's `talk_summary` module. Rows convert to the wire type
//! through one typed error: a stored value the wire cannot carry is
//! [`TalkSummaryRowError`], never a silent default or a panic.

use super::Repository;
use crate::entities::talk_summary;
use chrono::Utc;
use presenter_core::missing;
use presenter_core::talk_summary::{SummaryBody, SummaryStatus, TalkSummary};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, NotSet, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use tracing::instrument;

/// A stored row the wire type cannot carry (an internal data fault, 500).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TalkSummaryRowError {
    #[error("talk_summaries row {id}: unknown status {status:?}")]
    Status { id: i32, status: String },
    #[error("talk_summaries row {id}: the stored body does not parse: {error}")]
    Body { id: i32, error: String },
}

fn to_wire(
    model: talk_summary::Model,
    with_body: bool,
) -> Result<TalkSummary, TalkSummaryRowError> {
    let status =
        SummaryStatus::parse(&model.status).ok_or_else(|| TalkSummaryRowError::Status {
            id: model.id,
            status: model.status.clone(),
        })?;
    let body = match model.body.as_deref().filter(|_| with_body) {
        Some(json) => Some(serde_json::from_str::<SummaryBody>(json).map_err(|err| {
            TalkSummaryRowError::Body {
                id: model.id,
                error: err.to_string(),
            }
        })?),
        None => None,
    };
    Ok(TalkSummary {
        id: i64::from(model.id),
        url: model.url,
        video_id: model.video_id,
        title: model.title,
        status,
        error: model.error,
        created_at: model.created_at.to_rfc3339(),
        duration_s: model.duration_s.and_then(|s| u32::try_from(s).ok()),
        body,
    })
}

fn row_id(id: i64) -> Option<i32> {
    i32::try_from(id).ok()
}

impl Repository {
    /// A new summary in `running`.
    #[instrument(skip(self))]
    pub async fn create_talk_summary(
        &self,
        url: &str,
        video_id: &str,
        created_by: Option<&str>,
    ) -> anyhow::Result<TalkSummary> {
        let now = Utc::now().fixed_offset();
        let model = talk_summary::ActiveModel {
            id: NotSet,
            url: Set(url.to_string()),
            video_id: Set(video_id.to_string()),
            title: Set(None),
            status: Set(SummaryStatus::Running.as_str().to_string()),
            error: Set(None),
            duration_s: Set(None),
            body: Set(None),
            created_by: Set(created_by.map(str::to_string)),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.db)
        .await?;
        Ok(to_wire(model, true)?)
    }

    /// One summary with its body; `None` = no such id.
    pub async fn talk_summary(&self, id: i64) -> anyhow::Result<Option<TalkSummary>> {
        let Some(id) = row_id(id) else {
            return Ok(None);
        };
        let model = talk_summary::Entity::find_by_id(id).one(&self.db).await?;
        Ok(model.map(|model| to_wire(model, true)).transpose()?)
    }

    /// The newest summary of a video that did not fail (running or ready).
    pub async fn latest_talk_summary_of_video(
        &self,
        video_id: &str,
    ) -> anyhow::Result<Option<TalkSummary>> {
        let model = talk_summary::Entity::find()
            .filter(talk_summary::Column::VideoId.eq(video_id))
            .filter(talk_summary::Column::Status.ne(SummaryStatus::Failed.as_str()))
            .order_by_desc(talk_summary::Column::Id)
            .one(&self.db)
            .await?;
        Ok(model.map(|model| to_wire(model, false)).transpose()?)
    }

    /// The newest `limit` summaries, newest first, without their bodies.
    pub async fn list_talk_summaries(&self, limit: u64) -> anyhow::Result<Vec<TalkSummary>> {
        let models = talk_summary::Entity::find()
            .order_by_desc(talk_summary::Column::Id)
            .limit(limit)
            .all(&self.db)
            .await?;
        Ok(models
            .into_iter()
            .map(|model| to_wire(model, false))
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// How many summaries were started at or after `since` (the daily cap).
    pub async fn count_talk_summaries_since(
        &self,
        since: chrono::DateTime<chrono::FixedOffset>,
    ) -> anyhow::Result<u64> {
        Ok(talk_summary::Entity::find()
            .filter(talk_summary::Column::CreatedAt.gte(since))
            .count(&self.db)
            .await?)
    }

    /// The video's title and length, read before the summary is made.
    #[instrument(skip(self))]
    pub async fn set_talk_summary_video(
        &self,
        id: i64,
        title: &str,
        duration_s: Option<u32>,
    ) -> anyhow::Result<()> {
        self.update_talk_summary(id, |model| {
            model.title = Set(Some(title.to_string()));
            model.duration_s = Set(duration_s.and_then(|s| i32::try_from(s).ok()));
        })
        .await
    }

    /// A running summary is ready.
    #[instrument(skip(self, body))]
    pub async fn finish_talk_summary(&self, id: i64, body: &SummaryBody) -> anyhow::Result<()> {
        let json = serde_json::to_string(body)?;
        self.update_talk_summary(id, |model| {
            model.status = Set(SummaryStatus::Ready.as_str().to_string());
            model.body = Set(Some(json));
            model.error = Set(None);
        })
        .await
    }

    /// A running summary failed, with its Slovak reason.
    #[instrument(skip(self))]
    pub async fn fail_talk_summary(&self, id: i64, reason: &str) -> anyhow::Result<()> {
        self.update_talk_summary(id, |model| {
            model.status = Set(SummaryStatus::Failed.as_str().to_string());
            model.error = Set(Some(reason.to_string()));
        })
        .await
    }

    /// Every summary still `running` is failed with `reason` (a restart ended
    /// its job); returns how many.
    #[instrument(skip(self))]
    pub async fn fail_running_talk_summaries(&self, reason: &str) -> anyhow::Result<u64> {
        let result = talk_summary::Entity::update_many()
            .col_expr(
                talk_summary::Column::Status,
                sea_orm::sea_query::Expr::value(SummaryStatus::Failed.as_str()),
            )
            .col_expr(
                talk_summary::Column::Error,
                sea_orm::sea_query::Expr::value(reason),
            )
            .col_expr(
                talk_summary::Column::UpdatedAt,
                sea_orm::sea_query::Expr::value(Utc::now().fixed_offset()),
            )
            .filter(talk_summary::Column::Status.eq(SummaryStatus::Running.as_str()))
            .exec(&self.db)
            .await?;
        Ok(result.rows_affected)
    }

    async fn update_talk_summary(
        &self,
        id: i64,
        change: impl FnOnce(&mut talk_summary::ActiveModel),
    ) -> anyhow::Result<()> {
        let model = match row_id(id) {
            Some(id) => talk_summary::Entity::find_by_id(id).one(&self.db).await?,
            None => None,
        }
        .ok_or(super::RepositoryError::NotFound(missing::SUMMARY))?;
        let mut active: talk_summary::ActiveModel = model.into();
        change(&mut active);
        active.updated_at = Set(Utc::now().fixed_offset());
        active.update(&self.db).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::talk_summary::SummaryPoint;

    async fn repo() -> Repository {
        Repository::connect_in_memory().await.unwrap()
    }

    #[tokio::test]
    async fn a_summary_runs_then_is_ready_with_its_body() {
        let repo = repo().await;
        let made = repo
            .create_talk_summary("https://youtu.be/5Ct8xlTMhiY", "5Ct8xlTMhiY", Some("a@b.c"))
            .await
            .unwrap();
        assert_eq!(made.status, SummaryStatus::Running);
        repo.set_talk_summary_video(made.id, "Vision", Some(8258))
            .await
            .unwrap();
        let body = SummaryBody {
            meaning_sk: "Zmysel".into(),
            points: vec![SummaryPoint {
                title: "Zákon 1".into(),
                key_sentence: "k".into(),
                summary_sk: "s".into(),
                start_s: 12,
                verses: vec![],
            }],
            source: presenter_core::talk_summary::TranscriptSource::Audio,
        };
        repo.finish_talk_summary(made.id, &body).await.unwrap();
        let read = repo.talk_summary(made.id).await.unwrap().unwrap();
        assert_eq!(read.status, SummaryStatus::Ready);
        assert_eq!(read.title.as_deref(), Some("Vision"));
        assert_eq!(read.duration_s, Some(8258));
        assert_eq!(read.body, Some(body));
        let list = repo.list_talk_summaries(10).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].body, None, "the list carries no bodies");
    }

    #[tokio::test]
    async fn the_latest_of_a_video_skips_failed_ones() {
        let repo = repo().await;
        let first = repo
            .create_talk_summary("u", "AAAAAAAAAAA", None)
            .await
            .unwrap();
        assert_eq!(
            repo.latest_talk_summary_of_video("AAAAAAAAAAA")
                .await
                .unwrap()
                .map(|s| s.id),
            Some(first.id)
        );
        repo.fail_talk_summary(first.id, "Video nemá titulky")
            .await
            .unwrap();
        assert_eq!(
            repo.latest_talk_summary_of_video("AAAAAAAAAAA")
                .await
                .unwrap(),
            None
        );
        let failed = repo.talk_summary(first.id).await.unwrap().unwrap();
        assert_eq!(failed.error.as_deref(), Some("Video nemá titulky"));
        assert_eq!(repo.talk_summary(9_999_999_999).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_restart_fails_only_the_running_ones() {
        let repo = repo().await;
        let running = repo
            .create_talk_summary("u", "AAAAAAAAAAA", None)
            .await
            .unwrap();
        let ready = repo
            .create_talk_summary("u", "BBBBBBBBBBB", None)
            .await
            .unwrap();
        repo.finish_talk_summary(ready.id, &SummaryBody::default())
            .await
            .unwrap();
        assert_eq!(
            repo.fail_running_talk_summaries("reštart").await.unwrap(),
            1
        );
        let since = (Utc::now() - chrono::Duration::hours(1)).fixed_offset();
        assert_eq!(repo.count_talk_summaries_since(since).await.unwrap(), 2);
        let later = (Utc::now() + chrono::Duration::hours(1)).fixed_offset();
        assert_eq!(repo.count_talk_summaries_since(later).await.unwrap(), 0);
        let read = repo.talk_summary(running.id).await.unwrap().unwrap();
        assert_eq!(read.status, SummaryStatus::Failed);
        assert_eq!(read.error.as_deref(), Some("reštart"));
        let kept = repo.talk_summary(ready.id).await.unwrap().unwrap();
        assert_eq!(kept.status, SummaryStatus::Ready);
    }

    #[tokio::test]
    async fn an_update_of_an_unknown_id_is_not_found() {
        let repo = repo().await;
        let err = repo.fail_talk_summary(42, "x").await.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<super::super::RepositoryError>(),
            Some(super::super::RepositoryError::NotFound(_))
        ));
    }
}
