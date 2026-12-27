use crate::entities::{
    playlist, playlist_entry, playlist_favorite, presentation as presentation_entity,
};
use chrono::Utc;
use presenter_core::{playlist::PlaylistEntryKind, Playlist, PlaylistId, PresentationId};
use sea_orm::{
    sea_query::Expr, sea_query::OnConflict, ColumnTrait, ConnectionTrait, DbErr, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, Set, SqlErr, TransactionTrait,
};
use std::collections::{HashMap, HashSet};
use tracing::instrument;
use uuid::Uuid;

use super::util::{parse_uuid, to_domain_playlist, to_domain_playlist_entry, RepositoryError};
use super::Repository;

/// Two playlists never share a name (`idx_playlists_name_unique`): a 409.
const PLAYLIST_NAME_TAKEN: &str = "Playlist s týmto názvom už existuje";

/// The database itself refuses a taken name, so no other request can take it
/// between a check and the write.
fn name_taken(err: DbErr) -> anyhow::Error {
    match err.sql_err() {
        Some(SqlErr::UniqueConstraintViolation(_)) => {
            RepositoryError::Conflict(PLAYLIST_NAME_TAKEN).into()
        }
        _ => err.into(),
    }
}

impl Repository {
    #[instrument(skip_all)]
    pub async fn list_playlists(&self) -> anyhow::Result<Vec<Playlist>> {
        let models = playlist::Entity::find()
            .order_by_asc(playlist::Column::CreatedAt)
            .all(&self.db)
            .await?;
        let favorites = playlist_favorite::Entity::find().all(&self.db).await?;
        let favorite_ids: HashSet<_> = favorites.into_iter().map(|fav| fav.playlist_id).collect();
        let mut playlists = Vec::with_capacity(models.len());
        for model in models {
            let entries_models = playlist_entry::Entity::find()
                .filter(playlist_entry::Column::PlaylistId.eq(model.id.clone()))
                .order_by_asc(playlist_entry::Column::Position)
                .all(&self.db)
                .await?;
            let entries = entries_models
                .into_iter()
                .map(to_domain_playlist_entry)
                .collect::<Result<Vec<_>, RepositoryError>>()?;
            let playlist = to_domain_playlist(&favorite_ids, model, entries)?;
            playlists.push(playlist);
        }
        Ok(playlists)
    }

    #[instrument(skip_all)]
    pub async fn create_playlist(
        &self,
        name: &str,
        show_in_dashboard: bool,
    ) -> anyhow::Result<Playlist> {
        let id = Uuid::new_v4();
        let playlist_id = PlaylistId::from_uuid(id);
        let active = playlist::ActiveModel {
            id: Set(id.to_string()),
            name: Set(name.to_string()),
            created_at: Set(Utc::now().into()),
        };
        playlist::Entity::insert(active)
            .exec(&self.db)
            .await
            .map_err(name_taken)?;
        if show_in_dashboard {
            self.set_playlist_favorite_internal(playlist_id, true)
                .await?;
        }
        let playlist =
            Playlist::from_parts(playlist_id, name.to_string(), show_in_dashboard, vec![])?;
        Ok(playlist)
    }

    #[instrument(skip_all)]
    pub async fn rename_playlist(&self, playlist_id: PlaylistId, name: &str) -> anyhow::Result<()> {
        playlist::Entity::update_many()
            .col_expr(playlist::Column::Name, Expr::value(name))
            .filter(playlist::Column::Id.eq(playlist_id.to_string()))
            .exec(&self.db)
            .await
            .map_err(name_taken)?;
        Ok(())
    }

    #[instrument(skip_all)]
    pub async fn list_playlist_favorites(&self) -> anyhow::Result<Vec<PlaylistId>> {
        let favorites = playlist_favorite::Entity::find().all(&self.db).await?;
        let mut ids = Vec::with_capacity(favorites.len());
        for fav in favorites {
            let uuid = parse_uuid(&fav.playlist_id)?;
            ids.push(PlaylistId::from_uuid(uuid));
        }
        Ok(ids)
    }

    #[instrument(skip_all)]
    pub async fn set_playlist_favorite(
        &self,
        playlist_id: PlaylistId,
        favorite: bool,
    ) -> anyhow::Result<()> {
        self.ensure_playlist_exists(&self.db, playlist_id).await?;
        self.set_playlist_favorite_internal(playlist_id, favorite)
            .await
    }

    pub(super) async fn set_playlist_favorite_internal(
        &self,
        playlist_id: PlaylistId,
        favorite: bool,
    ) -> anyhow::Result<()> {
        let txn = self.db.begin().await?;
        let id_string = playlist_id.to_string();
        if favorite {
            playlist_favorite::Entity::insert(playlist_favorite::ActiveModel {
                playlist_id: Set(id_string.clone()),
            })
            .on_conflict(
                OnConflict::column(playlist_favorite::Column::PlaylistId)
                    .do_nothing()
                    .to_owned(),
            )
            .exec_without_returning(&txn)
            .await?;
        } else {
            playlist_favorite::Entity::delete_by_id(id_string)
                .exec(&txn)
                .await?;
        }
        txn.commit().await?;
        Ok(())
    }

    /// #652 F3: takes the connection generically so callers that need the
    /// check to run INSIDE their own transaction (`replace_playlist_entries`)
    /// can pass `&txn`; callers with no transaction of their own pass
    /// `&self.db` (`set_playlist_favorite`).
    async fn ensure_playlist_exists(
        &self,
        conn: &impl ConnectionTrait,
        playlist_id: PlaylistId,
    ) -> anyhow::Result<()> {
        let count = playlist::Entity::find()
            .filter(playlist::Column::Id.eq(playlist_id.to_string()))
            .count(conn)
            .await?;
        if count > 0 {
            Ok(())
        } else {
            // #586: typed refusal (#584 pattern) — the router downcasts to
            // `RepositoryError` and maps `NotFound` to 404 instead of a bare 500.
            Err(RepositoryError::NotFound("playlist not found").into())
        }
    }

    /// #632: `presentation_id` is the twin FK to `playlist_id` above
    /// (`fk_playlist_entries_presentation`), but had no equivalent pre-write
    /// check — a `Presentation`-kind entry naming an unknown presentation
    /// reached the raw INSERT unchecked and tripped the SQLite FK
    /// constraint (`PRAGMA foreign_keys = ON`) -> DbErr -> 500. `presentation_id`
    /// is BODY-referenced (the entries array), not the URL, so the refusal is
    /// `TargetNotFound` (422), not `NotFound` (404) — the router maps it
    /// alongside `NotFound`.
    ///
    /// #652 F2: DOES filter on `deleted_at IS NULL` (reversing the original
    /// #632 rationale) — a trashed presentation's row still physically
    /// exists so it would NOT trip the raw FK constraint either, but a
    /// trashed target IS the "body-referenced target does not exist" case
    /// this 422 already describes. Without the filter, a stale editor's
    /// full-array PUT could silently re-persist a trashed song as a
    /// nameless, un-triggerable ghost entry — undoing #555's "a deleted song
    /// leaves every playlist" (the same filter the name lookup in this file
    /// already applies).
    ///
    /// #652 F3: takes the connection generically — `replace_playlist_entries`
    /// passes `&txn` so this guard runs INSIDE the same transaction as the
    /// delete+insert below it, closing the window where a concurrent hard
    /// delete (sync apply / purge) between a guard on `&self.db` and the
    /// insert could still trip the raw FK 500 this guard exists to prevent.
    async fn ensure_presentation_targets_exist(
        &self,
        conn: &impl ConnectionTrait,
        entries: &[presenter_core::PlaylistEntry],
    ) -> anyhow::Result<()> {
        let mut ids: Vec<String> = entries
            .iter()
            .filter_map(|entry| match &entry.kind {
                PlaylistEntryKind::Presentation {
                    presentation_id, ..
                } => Some(presentation_id.to_string()),
                PlaylistEntryKind::Separator { .. } => None,
            })
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        ids.sort();
        ids.dedup();
        // #652 F10: capture the length before `ids` moves into `.is_in(ids)`
        // — cloning just to keep `ids.len()` alive afterward was needless.
        let expected = ids.len();
        let existing = presentation_entity::Entity::find()
            .filter(presentation_entity::Column::Id.is_in(ids))
            .filter(presentation_entity::Column::DeletedAt.is_null())
            .count(conn)
            .await?;
        if existing as usize == expected {
            Ok(())
        } else {
            Err(RepositoryError::TargetNotFound(
                "one or more playlist entries reference an unknown presentation",
            )
            .into())
        }
    }

    #[instrument(skip_all)]
    pub async fn delete_playlist(&self, playlist_id: PlaylistId) -> anyhow::Result<()> {
        playlist::Entity::delete_by_id(playlist_id.to_string())
            .exec(&self.db)
            .await?;
        Ok(())
    }

    #[instrument(skip_all)]
    pub async fn replace_playlist_entries(
        &self,
        playlist_id: PlaylistId,
        entries: &[presenter_core::PlaylistEntry],
    ) -> anyhow::Result<()> {
        // #652 F3: begin the transaction FIRST and run BOTH existence guards
        // against `&txn` — running them on `&self.db` before the txn began
        // (pre-#652) left a window where a concurrent hard delete (sync
        // apply / purge) between a guard and the insert below could still
        // trip the raw FK 500 these guards exist to prevent. A guard failure
        // returns via `?` before `txn.commit()`, so the transaction is
        // dropped and rolled back — no delete_many/insert below has run yet.
        let txn = self.db.begin().await?;

        // #610: without this check, an unknown `playlist_id` with a NON-EMPTY `entries` slice
        // trips `fk_playlist_entries_playlist` on the INSERT below (PRAGMA foreign_keys = ON) ->
        // raw DbErr -> 500. An empty slice skipped the insert loop and never exercised that path.
        self.ensure_playlist_exists(&txn, playlist_id).await?;
        // #632: the twin FK check for `presentation_id` (see doc comment above).
        self.ensure_presentation_targets_exist(&txn, entries)
            .await?;

        playlist_entry::Entity::delete_many()
            .filter(playlist_entry::Column::PlaylistId.eq(playlist_id.to_string()))
            .exec(&txn)
            .await?;

        for (index, entry) in entries.iter().enumerate() {
            let (entry_type, presentation_id, midi_note, label) = match &entry.kind {
                PlaylistEntryKind::Presentation {
                    presentation_id,
                    midi_binding,
                    ..
                } => (
                    "presentation".to_string(),
                    Some(presentation_id.to_string()),
                    midi_binding.map(|binding| binding.note() as i32),
                    None,
                ),
                PlaylistEntryKind::Separator { name } => {
                    ("separator".to_string(), None, None, Some(name.to_string()))
                }
            };
            let entry_id = entry.id.into_uuid();
            let active = playlist_entry::ActiveModel {
                id: Set(entry_id.to_string()),
                playlist_id: Set(playlist_id.to_string()),
                entry_type: Set(entry_type),
                presentation_id: Set(presentation_id),
                position: Set(index as i32),
                midi_note: Set(midi_note),
                label: Set(label),
            };
            playlist_entry::Entity::insert(active).exec(&txn).await?;
        }

        txn.commit().await?;
        Ok(())
    }

    #[instrument(skip_all)]
    pub async fn fetch_playlist_by_id(
        &self,
        playlist_id: PlaylistId,
    ) -> anyhow::Result<Option<Playlist>> {
        let model = playlist::Entity::find_by_id(playlist_id.to_string())
            .one(&self.db)
            .await?;
        let Some(model) = model else {
            return Ok(None);
        };
        let favorites = playlist_favorite::Entity::find().all(&self.db).await?;
        let favorite_ids: HashSet<_> = favorites.into_iter().map(|fav| fav.playlist_id).collect();
        let entries_models = playlist_entry::Entity::find()
            .filter(playlist_entry::Column::PlaylistId.eq(model.id.clone()))
            .order_by_asc(playlist_entry::Column::Position)
            .all(&self.db)
            .await?;
        let entries = entries_models
            .into_iter()
            .map(to_domain_playlist_entry)
            .collect::<Result<Vec<_>, RepositoryError>>()?;
        let playlist = to_domain_playlist(&favorite_ids, model, entries)?;
        Ok(Some(playlist))
    }

    #[instrument(skip_all)]
    pub async fn fetch_presentation_names_for_playlist(
        &self,
        playlist: &Playlist,
    ) -> anyhow::Result<HashMap<PresentationId, String>> {
        self.fetch_presentation_names_for_playlists(std::slice::from_ref(playlist))
            .await
    }

    /// Batched variant: collect all presentation_ids across the given
    /// playlists and fetch their names in a single query. Used by the
    /// list-playlists response path so we don't issue N queries for N
    /// playlists.
    #[instrument(skip_all)]
    pub async fn fetch_presentation_names_for_playlists(
        &self,
        playlists: &[Playlist],
    ) -> anyhow::Result<HashMap<PresentationId, String>> {
        let mut ids: Vec<String> = Vec::new();
        for playlist in playlists {
            for entry in &playlist.entries {
                if let PlaylistEntryKind::Presentation {
                    presentation_id, ..
                } = &entry.kind
                {
                    ids.push(presentation_id.to_string());
                }
            }
        }
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let models = presentation_entity::Entity::find()
            .filter(presentation_entity::Column::Id.is_in(ids))
            .filter(presentation_entity::Column::DeletedAt.is_null())
            .all(&self.db)
            .await?;
        let mut map = HashMap::with_capacity(models.len());
        for model in models {
            let id = PresentationId::from_uuid(parse_uuid(&model.id)?);
            map.insert(id, model.name);
        }
        Ok(map)
    }
}
