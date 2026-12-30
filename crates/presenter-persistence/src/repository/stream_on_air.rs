//! What is on air on the outputs of the stream: the one base scene and the
//! overlays. None of these writes is a new revision of an output: its pages have
//! the scenes and only show others of them.

use super::util::RepositoryError;
use super::Repository;
use crate::entities::{stream_output, stream_scene};
use chrono::Utc;
use presenter_core::missing;
use presenter_core::stream::{SceneKind, StreamShowState};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, IntoActiveModel,
    QueryFilter, QueryOrder, Set, TransactionTrait,
};
use tracing::instrument;

/// An output as a write has just left it, read before the write was committed:
/// what the pages are told is what is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamOutputNow {
    pub slug: String,
    pub shown: StreamShowState,
}

impl Repository {
    #[instrument(skip_all)]
    pub async fn set_active_scene(
        &self,
        slug: &str,
        scene_id: Option<i64>,
    ) -> anyhow::Result<StreamOutputNow> {
        let txn = self.db.begin().await?;
        let output = Self::output_by_slug(&txn, slug).await?;
        if let Some(sid) = scene_id {
            let scene = Self::scene_in_output(&txn, output.id, sid).await?;
            if SceneKind::from_db(&scene.kind) != Some(SceneKind::Base) {
                return Err(
                    RepositoryError::Invalid("Toto nie je základná scéna".to_string()).into(),
                );
            }
        }
        let mut active = output.into_active_model();
        active.active_scene_id = Set(scene_id.map(|v| v as i32));
        active.updated_at = Set(Utc::now().into());
        let output = active.update(&txn).await?;
        let on = Self::now_on(&txn, output).await?;
        txn.commit().await?;
        Ok(on)
    }

    #[instrument(skip_all)]
    pub async fn set_overlay_active(
        &self,
        slug: &str,
        scene_id: i64,
        active: bool,
    ) -> anyhow::Result<StreamOutputNow> {
        let txn = self.db.begin().await?;
        let output = Self::output_by_slug(&txn, slug).await?;
        let scene = Self::scene_in_output(&txn, output.id, scene_id).await?;
        if SceneKind::from_db(&scene.kind) != Some(SceneKind::Overlay) {
            return Err(RepositoryError::Invalid("Toto nie je prekryvná scéna".to_string()).into());
        }
        let mut model = scene.into_active_model();
        model.is_active = Set(i32::from(active));
        model.updated_at = Set(Utc::now().into());
        model.update(&txn).await?;
        let on = Self::now_on(&txn, output).await?;
        txn.commit().await?;
        Ok(on)
    }

    #[instrument(skip_all)]
    pub async fn clear_stream_output(&self, slug: &str) -> anyhow::Result<StreamOutputNow> {
        let txn = self.db.begin().await?;
        let output = Self::output_by_slug(&txn, slug).await?;
        let output_id = output.id;
        let mut active = output.into_active_model();
        active.active_scene_id = Set(None);
        active.updated_at = Set(Utc::now().into());
        let output = active.update(&txn).await?;
        stream_scene::Entity::update_many()
            .col_expr(stream_scene::Column::IsActive, Expr::value(0))
            .col_expr(
                stream_scene::Column::UpdatedAt,
                Expr::value(Into::<sea_orm::prelude::DateTimeWithTimeZone>::into(
                    Utc::now(),
                )),
            )
            .filter(stream_scene::Column::OutputId.eq(output_id))
            .exec(&txn)
            .await?;
        let on = Self::now_on(&txn, output).await?;
        txn.commit().await?;
        Ok(on)
    }

    pub async fn get_stream_show_state(&self, slug: &str) -> anyhow::Result<StreamShowState> {
        let output = Self::output_by_slug(&self.db, slug).await?;
        Ok(Self::now_on(&self.db, output).await?.shown)
    }

    pub(super) async fn output_now<C: ConnectionTrait>(
        conn: &C,
        output_id: i32,
    ) -> anyhow::Result<StreamOutputNow> {
        let output = Self::output_by_id(conn, output_id).await?;
        Self::now_on(conn, output).await
    }

    async fn now_on<C: ConnectionTrait>(
        conn: &C,
        output: stream_output::Model,
    ) -> anyhow::Result<StreamOutputNow> {
        let shown = Self::active_scene_ids(conn, output.id).await?;
        let overlays = stream_scene::Entity::find()
            .filter(stream_scene::Column::Id.is_in(shown))
            .filter(stream_scene::Column::OutputId.eq(output.id))
            .filter(stream_scene::Column::Kind.eq(SceneKind::Overlay.as_str()))
            .filter(stream_scene::Column::IsActive.eq(1))
            .order_by_asc(stream_scene::Column::Position)
            .order_by_asc(stream_scene::Column::Id)
            .all(conn)
            .await?;
        Ok(StreamOutputNow {
            slug: output.slug,
            shown: StreamShowState {
                active_scene_id: output.active_scene_id.map(|v| v as i64),
                active_overlay_ids: overlays.iter().map(|s| s.id as i64).collect(),
                config_revision: output.config_revision.max(0) as u64,
            },
        })
    }

    /// Fetch a scene that MUST belong to `output_id` — used by the activation
    /// paths. A missing body-referenced scene is `TargetNotFound` (422, the
    /// documented taxonomy for a missing body target); a wrong-output scene is
    /// `Invalid` (422, the target exists but is not valid for this request).
    async fn scene_in_output<C: ConnectionTrait>(
        conn: &C,
        output_id: i32,
        scene_id: i64,
    ) -> anyhow::Result<stream_scene::Model> {
        let id =
            i32::try_from(scene_id).map_err(|_| RepositoryError::TargetNotFound(missing::SCENE))?;
        let scene = stream_scene::Entity::find_by_id(id)
            .one(conn)
            .await?
            .ok_or(RepositoryError::TargetNotFound(missing::SCENE))?;
        if scene.output_id != output_id {
            return Err(RepositoryError::Invalid("Scéna patrí inému výstupu".to_string()).into());
        }
        // #1022: only the active preset's scenes can go on air.
        if !Self::active_scene_ids(conn, output_id)
            .await?
            .contains(&scene.id)
        {
            return Err(RepositoryError::Invalid(
                "Scéna nie je v predvoľbe, ktorá je naživo".to_string(),
            )
            .into());
        }
        Ok(scene)
    }
}
