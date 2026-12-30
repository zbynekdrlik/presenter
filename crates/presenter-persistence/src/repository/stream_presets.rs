//! Stream-graphics composition presets (#1022, owner rulings on the ticket).
//!
//! A preset shows, per output, a list of scene REFERENCES
//! (`stream_preset_scenes`): its OWN scenes (`stream_scenes.preset_id` = the
//! preset) and scenes LINKED from the preset that owns them. A new preset made
//! from preset X references every scene X shows (always the owning scene, so a
//! chain never links to a link) and activates nothing. "Upraviť samostatne"
//! forks one linked scene into an own copy; "znova zdieľať" drops that copy and
//! references the origin again.
//!
//! Live show state stays where it always was (`stream_outputs.active_scene_id`,
//! `stream_scenes.is_active`) and always belongs to the ACTIVE preset. A
//! switch writes the outgoing preset's live state into its references
//! (`remembered_active`), applies the incoming preset's remembered state and
//! bumps every output's `config_revision` (the output pages must refetch: the
//! def's scene set changed).

use super::stream_on_air::StreamOutputNow;
use super::util::RepositoryError;
use super::Repository;
use crate::entities::{
    stream_element, stream_output, stream_preset, stream_preset_scene, stream_scene,
};
use chrono::Utc;
use presenter_core::missing;
use presenter_core::stream::{
    preset_name, SceneKind, StreamElementProps, StreamPresetRef, StreamPresetSummary,
    StreamSceneDef, STREAM_PRESET_NAME_MAX,
};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, IntoActiveModel,
    NotSet, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use std::collections::{HashMap, HashSet};
use tracing::instrument;

/// One scene as a preset shows it: the reference row + the scene row.
pub(super) type PresetScene = (stream_preset_scene::Model, stream_scene::Model);

const SCENE_NAME_TAKEN: &str = "Scéna s týmto názvom už vo výstupe je";

impl Repository {
    // ---- Preset CRUD ------------------------------------------------------

    /// Every preset, by position then id.
    pub async fn list_stream_presets(&self) -> anyhow::Result<Vec<StreamPresetSummary>> {
        let presets = Self::all_presets(&self.db).await?;
        Ok(presets.into_iter().map(preset_summary).collect())
    }

    /// The preset every output shows now.
    pub async fn active_stream_preset(&self) -> anyhow::Result<StreamPresetSummary> {
        Ok(preset_summary(Self::active_preset(&self.db).await?))
    }

    /// Create a preset. With `from`, it shows every scene `from` shows, all
    /// LINKED, and remembers `from`'s current activation; without, it starts
    /// empty. Never active: only [`Self::switch_stream_preset`] activates.
    #[instrument(skip_all)]
    pub async fn create_stream_preset(
        &self,
        name: &str,
        from: Option<i64>,
    ) -> anyhow::Result<StreamPresetSummary> {
        let name = checked_preset_name(name)?;
        let txn = self.db.begin().await?;
        let presets = Self::all_presets(&txn).await?;
        ensure_preset_name_free(&presets, &name, None)?;
        let source = match from {
            Some(id) => Some(Self::preset_by_id(&txn, id, true).await?),
            None => None,
        };
        let now = Utc::now();
        let created = stream_preset::ActiveModel {
            id: NotSet,
            name: Set(name),
            is_active: Set(0),
            position: Set(presets.iter().map(|p| p.position).max().unwrap_or(-1) + 1),
            created_at: Set(now.into()),
            updated_at: Set(now.into()),
        }
        .insert(&txn)
        .await?;
        if let Some(source) = source {
            let live = source.is_active != 0;
            let outputs = Self::outputs_by_id(&txn).await?;
            for (reference, scene) in Self::preset_scenes(&txn, source.id, None).await? {
                let remembered = if live {
                    live_active(&scene, &outputs)
                } else {
                    reference.remembered_active != 0
                };
                stream_preset_scene::ActiveModel {
                    id: NotSet,
                    preset_id: Set(created.id),
                    scene_id: Set(scene.id),
                    position: Set(reference.position),
                    remembered_active: Set(i32::from(remembered)),
                    forked_from_scene_id: Set(None),
                }
                .insert(&txn)
                .await?;
            }
        }
        txn.commit().await?;
        tracing::info!(preset = created.id, ?from, "stream preset created");
        Ok(preset_summary(created))
    }

    #[instrument(skip_all)]
    pub async fn rename_stream_preset(
        &self,
        preset_id: i64,
        name: &str,
    ) -> anyhow::Result<StreamPresetSummary> {
        let name = checked_preset_name(name)?;
        let txn = self.db.begin().await?;
        let preset = Self::preset_by_id(&txn, preset_id, false).await?;
        ensure_preset_name_free(&Self::all_presets(&txn).await?, &name, Some(preset.id))?;
        let mut active = preset.into_active_model();
        active.name = Set(name);
        active.updated_at = Set(Utc::now().into());
        let updated = active.update(&txn).await?;
        txn.commit().await?;
        Ok(preset_summary(updated))
    }

    /// Delete an inactive preset with its own scenes. Refused (409) for the
    /// active preset and while another preset still links one of its scenes.
    #[instrument(skip_all)]
    pub async fn delete_stream_preset(&self, preset_id: i64) -> anyhow::Result<()> {
        let txn = self.db.begin().await?;
        let preset = Self::preset_by_id(&txn, preset_id, false).await?;
        if preset.is_active != 0 {
            return Err(RepositoryError::Conflict(
                "Predvoľba je naživo, najprv prepni výstupy na inú",
            )
            .into());
        }
        let owned: Vec<i32> = stream_scene::Entity::find()
            .filter(stream_scene::Column::PresetId.eq(preset.id))
            .all(&txn)
            .await?
            .iter()
            .map(|s| s.id)
            .collect();
        let users = Self::other_presets_linking(&txn, &owned, preset.id).await?;
        if !users.is_empty() {
            return Err(RepositoryError::ConflictDetail(format!(
                "Scény z nej používajú aj predvoľby: {}",
                users.join(", ")
            ))
            .into());
        }
        stream_preset_scene::Entity::delete_many()
            .filter(stream_preset_scene::Column::PresetId.eq(preset.id))
            .exec(&txn)
            .await?;
        for scene_id in &owned {
            Self::delete_scene_rows(&txn, *scene_id).await?;
        }
        stream_preset::Entity::delete_by_id(preset.id)
            .exec(&txn)
            .await?;
        txn.commit().await?;
        tracing::info!(
            preset = preset_id,
            scenes = owned.len(),
            "stream preset deleted"
        );
        Ok(())
    }

    /// Make `preset_id` the active preset. Answers with it and with every output,
    /// sorted by their slugs: each shows other scenes now. None when it was the
    /// active one already.
    #[instrument(skip_all)]
    pub async fn switch_stream_preset(
        &self,
        preset_id: i64,
    ) -> anyhow::Result<(StreamPresetSummary, Vec<StreamOutputNow>)> {
        let txn = self.db.begin().await?;
        let target = Self::preset_by_id(&txn, preset_id, false).await?;
        let current = Self::active_preset(&txn).await?;
        if current.id == target.id && target.is_active != 0 {
            return Ok((preset_summary(target), Vec::new()));
        }
        let outputs = Self::outputs_by_id(&txn).await?;
        Self::remember_live_state(&txn, current.id, &outputs).await?;
        Self::apply_remembered_state(&txn, target.id, &outputs).await?;
        stream_preset::Entity::update_many()
            .col_expr(stream_preset::Column::IsActive, Expr::value(0))
            .exec(&txn)
            .await?;
        let mut active = target.into_active_model();
        active.is_active = Set(1);
        active.updated_at = Set(Utc::now().into());
        let switched = active.update(&txn).await?;
        let mut on = Vec::with_capacity(outputs.len());
        for output_id in outputs.keys() {
            on.push(Self::output_now(&txn, *output_id).await?);
        }
        on.sort_by(|a, b| a.slug.cmp(&b.slug));
        txn.commit().await?;
        tracing::info!(
            from = current.id,
            to = preset_id,
            outputs = outputs.len(),
            "stream preset switched"
        );
        Ok((preset_summary(switched), on))
    }

    // ---- Scene references -------------------------------------------------

    /// "Upraviť samostatne": replace a LINKED scene in `preset_id` by an own
    /// copy (scene + elements), same place, same remembered / live state.
    #[instrument(skip_all)]
    pub async fn fork_stream_scene(
        &self,
        preset_id: i64,
        scene_id: i64,
    ) -> anyhow::Result<(StreamSceneDef, StreamOutputNow)> {
        let txn = self.db.begin().await?;
        let preset = Self::preset_by_id(&txn, preset_id, false).await?;
        let (reference, scene) = Self::preset_reference(&txn, preset.id, scene_id).await?;
        if scene.preset_id == Some(preset.id) {
            return Err(
                RepositoryError::Invalid("Scéna už patrí tejto predvoľbe".to_string()).into(),
            );
        }
        let now = Utc::now();
        let copy = stream_scene::ActiveModel {
            id: NotSet,
            output_id: Set(scene.output_id),
            name: Set(scene.name.clone()),
            kind: Set(scene.kind.clone()),
            position: Set(scene.position),
            // Live state only travels with the copy in the preset on air.
            is_active: Set(if preset.is_active != 0 {
                scene.is_active
            } else {
                0
            }),
            transition_ms: Set(scene.transition_ms),
            preset_id: Set(Some(preset.id)),
            created_at: Set(now.into()),
            updated_at: Set(now.into()),
        }
        .insert(&txn)
        .await?;
        Self::copy_elements(&txn, scene.id, copy.id).await?;
        let mut swapped = reference.into_active_model();
        swapped.scene_id = Set(copy.id);
        swapped.forked_from_scene_id = Set(Some(scene.id));
        swapped.update(&txn).await?;
        if preset.is_active != 0 {
            Self::move_live_state(&txn, &scene, copy.id).await?;
        }
        if preset.is_active != 0 {
            Self::bump_config_revision(&txn, scene.output_id).await?;
        }
        let on = Self::output_now(&txn, scene.output_id).await?;
        let elements = Self::elements_for_scene(&txn, copy.id).await?;
        let def = Self::scene_def_in(&txn, copy, elements, preset.id, Some(scene.id)).await?;
        txn.commit().await?;
        tracing::info!(
            preset = preset_id,
            from = scene_id,
            copy = def.id,
            "stream scene forked"
        );
        Ok((def, on))
    }

    /// "Znova zdieľať": drop the own copy made by [`Self::fork_stream_scene`]
    /// and reference its origin again (same place, same state).
    #[instrument(skip_all)]
    pub async fn reshare_stream_scene(
        &self,
        preset_id: i64,
        scene_id: i64,
    ) -> anyhow::Result<StreamOutputNow> {
        let txn = self.db.begin().await?;
        let preset = Self::preset_by_id(&txn, preset_id, false).await?;
        let (reference, copy) = Self::preset_reference(&txn, preset.id, scene_id).await?;
        let users = Self::other_presets_linking(&txn, &[copy.id], preset.id).await?;
        if !users.is_empty() {
            return Err(RepositoryError::ConflictDetail(format!(
                "Túto kópiu používajú aj predvoľby: {}",
                users.join(", ")
            ))
            .into());
        }
        let origin_id = reference
            .forked_from_scene_id
            .ok_or(RepositoryError::Conflict(
                "Scéna nie je kópia zdieľanej scény",
            ))?;
        let origin = stream_scene::Entity::find_by_id(origin_id)
            .one(&txn)
            .await?
            .ok_or(RepositoryError::Conflict("Zdieľaná scéna už neexistuje"))?;
        let names: Vec<String> = Self::preset_scenes(&txn, preset.id, Some(copy.output_id))
            .await?
            .into_iter()
            .filter(|(_, s)| s.id != copy.id && s.id != origin.id)
            .map(|(_, s)| s.name)
            .collect();
        if names
            .iter()
            .any(|n| n.to_lowercase() == origin.name.to_lowercase())
        {
            return Err(RepositoryError::Conflict(SCENE_NAME_TAKEN).into());
        }
        let mut swapped = reference.into_active_model();
        swapped.scene_id = Set(origin.id);
        swapped.forked_from_scene_id = Set(None);
        swapped.update(&txn).await?;
        if preset.is_active != 0 {
            Self::move_live_state(&txn, &copy, origin.id).await?;
        }
        Self::delete_scene_rows(&txn, copy.id).await?;
        if preset.is_active != 0 {
            Self::bump_config_revision(&txn, copy.output_id).await?;
        }
        let on = Self::output_now(&txn, copy.output_id).await?;
        txn.commit().await?;
        tracing::info!(
            preset = preset_id,
            copy = scene_id,
            origin = origin_id,
            "stream scene shared again"
        );
        Ok(on)
    }

    /// Drop a LINKED scene from `preset_id` (its owner keeps it). An own scene
    /// is deleted with `DELETE /stream/api/scenes/{id}` instead.
    #[instrument(skip_all)]
    pub async fn unlink_stream_scene(
        &self,
        preset_id: i64,
        scene_id: i64,
    ) -> anyhow::Result<StreamOutputNow> {
        let txn = self.db.begin().await?;
        let preset = Self::preset_by_id(&txn, preset_id, false).await?;
        let (reference, scene) = Self::preset_reference(&txn, preset.id, scene_id).await?;
        if scene.preset_id == Some(preset.id) {
            return Err(RepositoryError::Invalid(
                "Scéna patrí tejto predvoľbe, dá sa z nej len zmazať".to_string(),
            )
            .into());
        }
        stream_preset_scene::Entity::delete_by_id(reference.id)
            .exec(&txn)
            .await?;
        if preset.is_active != 0 {
            Self::clear_live_state(&txn, &scene).await?;
        }
        if preset.is_active != 0 {
            Self::bump_config_revision(&txn, scene.output_id).await?;
        }
        let on = Self::output_now(&txn, scene.output_id).await?;
        txn.commit().await?;
        tracing::info!(
            preset = preset_id,
            scene = scene_id,
            "stream scene unlinked"
        );
        Ok(on)
    }

    /// The props of EVERY playback element, whatever preset its scene is in: the
    /// files of a preset that is not on air are kept too. `None` for a row that
    /// cannot be read; who deletes files by this must not take it for no element.
    pub async fn playback_elements(&self) -> anyhow::Result<Vec<Option<StreamElementProps>>> {
        let elements = stream_element::Entity::find()
            .filter(stream_element::Column::Kind.eq("playback"))
            .all(&self.db)
            .await?;
        let read = |element: stream_element::Model| serde_json::from_str(&element.props).ok();
        Ok(elements.into_iter().map(read).collect())
    }

    /// What is stored of one element; `None` also when it cannot be read.
    pub async fn stream_element_props(
        &self,
        element: i64,
    ) -> anyhow::Result<Option<StreamElementProps>> {
        let Ok(id) = i32::try_from(element) else {
            return Ok(None);
        };
        let stored = stream_element::Entity::find_by_id(id).one(&self.db).await?;
        Ok(stored.and_then(|element| serde_json::from_str(&element.props).ok()))
    }

    // ---- Helpers shared with `stream.rs` ----------------------------------

    pub(super) async fn all_presets<C: ConnectionTrait>(
        conn: &C,
    ) -> anyhow::Result<Vec<stream_preset::Model>> {
        Ok(stream_preset::Entity::find()
            .order_by_asc(stream_preset::Column::Position)
            .order_by_asc(stream_preset::Column::Id)
            .all(conn)
            .await?)
    }

    /// The active preset (the lowest id if none is marked, which only a
    /// hand-edited DB can produce).
    pub(super) async fn active_preset<C: ConnectionTrait>(
        conn: &C,
    ) -> anyhow::Result<stream_preset::Model> {
        let presets = Self::all_presets(conn).await?;
        let fallback = presets.iter().min_by_key(|p| p.id).cloned();
        Ok(presets
            .into_iter()
            .find(|p| p.is_active != 0)
            .or(fallback)
            .ok_or(RepositoryError::NotFound(missing::PRESET))?)
    }

    /// `None` = the active preset. `body` picks the refusal of a missing id:
    /// a body field (422) or the URL (404).
    pub(super) async fn preset_by_id<C: ConnectionTrait>(
        conn: &C,
        preset_id: i64,
        body: bool,
    ) -> anyhow::Result<stream_preset::Model> {
        let missing = if body {
            RepositoryError::TargetNotFound(missing::PRESET)
        } else {
            RepositoryError::NotFound(missing::PRESET)
        };
        let Ok(id) = i32::try_from(preset_id) else {
            return Err(missing.into());
        };
        match stream_preset::Entity::find_by_id(id).one(conn).await? {
            Some(model) => Ok(model),
            None => Err(missing.into()),
        }
    }

    pub(super) async fn resolve_preset<C: ConnectionTrait>(
        conn: &C,
        preset_id: Option<i64>,
    ) -> anyhow::Result<stream_preset::Model> {
        match preset_id {
            Some(id) => Self::preset_by_id(conn, id, false).await,
            None => Self::active_preset(conn).await,
        }
    }

    /// The scenes a preset shows (optionally of one output), by reference
    /// position then scene id.
    pub(super) async fn preset_scenes<C: ConnectionTrait>(
        conn: &C,
        preset_id: i32,
        output_id: Option<i32>,
    ) -> anyhow::Result<Vec<PresetScene>> {
        let references = stream_preset_scene::Entity::find()
            .filter(stream_preset_scene::Column::PresetId.eq(preset_id))
            .order_by_asc(stream_preset_scene::Column::Position)
            .order_by_asc(stream_preset_scene::Column::SceneId)
            .all(conn)
            .await?;
        let ids: Vec<i32> = references.iter().map(|r| r.scene_id).collect();
        let mut query = stream_scene::Entity::find().filter(stream_scene::Column::Id.is_in(ids));
        if let Some(output_id) = output_id {
            query = query.filter(stream_scene::Column::OutputId.eq(output_id));
        }
        let mut scenes: HashMap<i32, stream_scene::Model> = query
            .all(conn)
            .await?
            .into_iter()
            .map(|s| (s.id, s))
            .collect();
        Ok(references
            .into_iter()
            .filter_map(|r| scenes.remove(&r.scene_id).map(|s| (r, s)))
            .collect())
    }

    /// The ids of the scenes the active preset shows on one output.
    pub(super) async fn active_scene_ids<C: ConnectionTrait>(
        conn: &C,
        output_id: i32,
    ) -> anyhow::Result<HashSet<i32>> {
        let preset = Self::active_preset(conn).await?;
        Ok(Self::preset_scenes(conn, preset.id, Some(output_id))
            .await?
            .into_iter()
            .map(|(_, s)| s.id)
            .collect())
    }

    /// Scene names must be unique per output WITHIN each preset that shows
    /// them (case-insensitive, compared in Rust: Slovak names). `presets` =
    /// the presets the scene is (or will be) in; `exclude` = the scene itself.
    pub(super) async fn ensure_scene_name_free<C: ConnectionTrait>(
        conn: &C,
        presets: &[i32],
        output_id: i32,
        name: &str,
        exclude: Option<i32>,
    ) -> anyhow::Result<()> {
        let target = name.to_lowercase();
        for preset_id in presets {
            let clash = Self::preset_scenes(conn, *preset_id, Some(output_id))
                .await?
                .iter()
                .any(|(_, s)| Some(s.id) != exclude && s.name.to_lowercase() == target);
            if clash {
                return Err(RepositoryError::Conflict(SCENE_NAME_TAKEN).into());
            }
        }
        Ok(())
    }

    /// For each of `scenes`, the names of the presets other than `preset_id`
    /// that show it.
    pub(super) async fn linked_elsewhere<C: ConnectionTrait>(
        conn: &C,
        scenes: &[i32],
        preset_id: i32,
        names: &HashMap<i32, String>,
    ) -> anyhow::Result<HashMap<i32, Vec<String>>> {
        let mut out: HashMap<i32, Vec<String>> = HashMap::new();
        let references = stream_preset_scene::Entity::find()
            .filter(stream_preset_scene::Column::SceneId.is_in(scenes.to_vec()))
            .filter(stream_preset_scene::Column::PresetId.ne(preset_id))
            .order_by_asc(stream_preset_scene::Column::PresetId)
            .all(conn)
            .await?;
        for reference in references {
            if let Some(name) = names.get(&reference.preset_id) {
                out.entry(reference.scene_id)
                    .or_default()
                    .push(name.clone());
            }
        }
        Ok(out)
    }

    /// The presets that show a scene.
    pub(super) async fn presets_showing<C: ConnectionTrait>(
        conn: &C,
        scene_id: i32,
    ) -> anyhow::Result<Vec<i32>> {
        Ok(stream_preset_scene::Entity::find()
            .filter(stream_preset_scene::Column::SceneId.eq(scene_id))
            .all(conn)
            .await?
            .iter()
            .map(|r| r.preset_id)
            .collect())
    }

    /// The next reference position for a new scene of `kind` in a preset's
    /// output.
    pub(super) async fn next_reference_position<C: ConnectionTrait>(
        conn: &C,
        preset_id: i32,
        output_id: i32,
        kind: SceneKind,
    ) -> anyhow::Result<i32> {
        Ok(Self::preset_scenes(conn, preset_id, Some(output_id))
            .await?
            .iter()
            .filter(|(_, s)| s.kind == kind.as_str())
            .map(|(r, _)| r.position)
            .max()
            .unwrap_or(-1)
            + 1)
    }

    /// Delete a scene with its elements and references (explicitly: a DB
    /// without `foreign_keys` must not keep orphans).
    pub(super) async fn delete_scene_rows<C: ConnectionTrait>(
        conn: &C,
        scene_id: i32,
    ) -> anyhow::Result<()> {
        stream_preset_scene::Entity::delete_many()
            .filter(stream_preset_scene::Column::SceneId.eq(scene_id))
            .exec(conn)
            .await?;
        stream_preset_scene::Entity::update_many()
            .col_expr(
                stream_preset_scene::Column::ForkedFromSceneId,
                Expr::value(Option::<i32>::None),
            )
            .filter(stream_preset_scene::Column::ForkedFromSceneId.eq(scene_id))
            .exec(conn)
            .await?;
        stream_element::Entity::delete_many()
            .filter(stream_element::Column::SceneId.eq(scene_id))
            .exec(conn)
            .await?;
        stream_scene::Entity::delete_by_id(scene_id)
            .exec(conn)
            .await?;
        Ok(())
    }

    /// A scene def as `preset_id` shows it: `shared_from` names the owner when
    /// the scene is linked.
    pub(super) async fn scene_def_in<C: ConnectionTrait>(
        conn: &C,
        scene: stream_scene::Model,
        elements: Vec<presenter_core::StreamElementDef>,
        preset_id: i32,
        forked_from: Option<i32>,
    ) -> anyhow::Result<StreamSceneDef> {
        let presets: HashMap<i32, String> = Self::all_presets(conn)
            .await?
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect();
        let shared_from = shared_from(&scene, preset_id, &presets);
        let mut def = super::stream::scene_def_from_model(scene, elements)?;
        def.shared_from = shared_from;
        def.forked_from_scene_id = forked_from.map(i64::from);
        Ok(def)
    }

    // ---- Private ----------------------------------------------------------

    async fn outputs_by_id<C: ConnectionTrait>(
        conn: &C,
    ) -> anyhow::Result<HashMap<i32, stream_output::Model>> {
        Ok(stream_output::Entity::find()
            .all(conn)
            .await?
            .into_iter()
            .map(|o| (o.id, o))
            .collect())
    }

    async fn preset_reference<C: ConnectionTrait>(
        conn: &C,
        preset_id: i32,
        scene_id: i64,
    ) -> anyhow::Result<PresetScene> {
        let id = i32::try_from(scene_id)
            .map_err(|_| RepositoryError::NotFound("Scéna už v tejto predvoľbe nie je"))?;
        let reference = stream_preset_scene::Entity::find()
            .filter(stream_preset_scene::Column::PresetId.eq(preset_id))
            .filter(stream_preset_scene::Column::SceneId.eq(id))
            .one(conn)
            .await?
            .ok_or(RepositoryError::NotFound(
                "Scéna už v tejto predvoľbe nie je",
            ))?;
        let scene = stream_scene::Entity::find_by_id(id)
            .one(conn)
            .await?
            .ok_or(RepositoryError::NotFound(missing::SCENE))?;
        Ok((reference, scene))
    }

    /// Names of the presets other than `owner` that show one of `scenes`.
    async fn other_presets_linking<C: ConnectionTrait>(
        conn: &C,
        scenes: &[i32],
        owner: i32,
    ) -> anyhow::Result<Vec<String>> {
        let users: HashSet<i32> = stream_preset_scene::Entity::find()
            .filter(stream_preset_scene::Column::SceneId.is_in(scenes.to_vec()))
            .filter(stream_preset_scene::Column::PresetId.ne(owner))
            .all(conn)
            .await?
            .iter()
            .map(|r| r.preset_id)
            .collect();
        Ok(Self::all_presets(conn)
            .await?
            .into_iter()
            .filter(|p| users.contains(&p.id))
            .map(|p| p.name)
            .collect())
    }

    async fn copy_elements<C: ConnectionTrait>(conn: &C, from: i32, to: i32) -> anyhow::Result<()> {
        let elements = stream_element::Entity::find()
            .filter(stream_element::Column::SceneId.eq(from))
            .order_by_asc(stream_element::Column::ZOrder)
            .order_by_asc(stream_element::Column::Id)
            .all(conn)
            .await?;
        let now = Utc::now();
        for element in elements {
            stream_element::ActiveModel {
                id: NotSet,
                scene_id: Set(to),
                kind: Set(element.kind),
                z_order: Set(element.z_order),
                props: Set(element.props),
                created_at: Set(now.into()),
                updated_at: Set(now.into()),
            }
            .insert(conn)
            .await?;
        }
        Ok(())
    }

    /// Store the live activation of every scene `preset_id` shows into its
    /// references.
    async fn remember_live_state<C: ConnectionTrait>(
        conn: &C,
        preset_id: i32,
        outputs: &HashMap<i32, stream_output::Model>,
    ) -> anyhow::Result<()> {
        for (reference, scene) in Self::preset_scenes(conn, preset_id, None).await? {
            let mut model = reference.into_active_model();
            model.remembered_active = Set(i32::from(live_active(&scene, outputs)));
            model.update(conn).await?;
        }
        Ok(())
    }

    /// Put `preset_id`'s remembered activation on air on every output (an
    /// output where it remembers nothing is cleared) and bump every output's
    /// `config_revision`.
    async fn apply_remembered_state<C: ConnectionTrait>(
        conn: &C,
        preset_id: i32,
        outputs: &HashMap<i32, stream_output::Model>,
    ) -> anyhow::Result<()> {
        let shown = Self::preset_scenes(conn, preset_id, None).await?;
        stream_scene::Entity::update_many()
            .col_expr(stream_scene::Column::IsActive, Expr::value(0))
            .exec(conn)
            .await?;
        for (reference, scene) in &shown {
            if reference.remembered_active != 0 && scene.kind == SceneKind::Overlay.as_str() {
                stream_scene::Entity::update_many()
                    .col_expr(stream_scene::Column::IsActive, Expr::value(1))
                    .filter(stream_scene::Column::Id.eq(scene.id))
                    .exec(conn)
                    .await?;
            }
        }
        for output in outputs.values() {
            let base = shown
                .iter()
                .filter(|(r, s)| {
                    s.output_id == output.id
                        && r.remembered_active != 0
                        && s.kind == SceneKind::Base.as_str()
                })
                .map(|(_, s)| s.id)
                .next();
            let mut model = output.clone().into_active_model();
            model.active_scene_id = Set(base);
            model.config_revision = Set(output.config_revision + 1);
            model.updated_at = Set(Utc::now().into());
            model.update(conn).await?;
        }
        Ok(())
    }

    /// Hand the live activation of `from` to the scene `to` (fork / reshare in
    /// the active preset: the same look, another scene row).
    async fn move_live_state<C: ConnectionTrait>(
        conn: &C,
        from: &stream_scene::Model,
        to: i32,
    ) -> anyhow::Result<()> {
        let output = Self::output_by_id(conn, from.output_id).await?;
        if output.active_scene_id == Some(from.id) {
            let mut model = output.into_active_model();
            model.active_scene_id = Set(Some(to));
            model.update(conn).await?;
        }
        if from.is_active != 0 {
            for (id, value) in [(from.id, 0), (to, 1)] {
                stream_scene::Entity::update_many()
                    .col_expr(stream_scene::Column::IsActive, Expr::value(value))
                    .filter(stream_scene::Column::Id.eq(id))
                    .exec(conn)
                    .await?;
            }
        }
        Ok(())
    }

    /// Take a scene off air (it left the active preset).
    async fn clear_live_state<C: ConnectionTrait>(
        conn: &C,
        scene: &stream_scene::Model,
    ) -> anyhow::Result<()> {
        let output = Self::output_by_id(conn, scene.output_id).await?;
        if output.active_scene_id == Some(scene.id) {
            let mut model = output.into_active_model();
            model.active_scene_id = Set(None);
            model.update(conn).await?;
        }
        stream_scene::Entity::update_many()
            .col_expr(stream_scene::Column::IsActive, Expr::value(0))
            .filter(stream_scene::Column::Id.eq(scene.id))
            .exec(conn)
            .await?;
        Ok(())
    }
}

/// Whether a scene is on air now: the output's base, or an overlay that is on.
fn live_active(scene: &stream_scene::Model, outputs: &HashMap<i32, stream_output::Model>) -> bool {
    if scene.kind == SceneKind::Base.as_str() {
        outputs
            .get(&scene.output_id)
            .is_some_and(|o| o.active_scene_id == Some(scene.id))
    } else {
        scene.is_active != 0
    }
}

/// The owner of a scene LINKED into `preset_id`; `None` for an own scene.
pub(super) fn shared_from(
    scene: &stream_scene::Model,
    preset_id: i32,
    presets: &HashMap<i32, String>,
) -> Option<StreamPresetRef> {
    let owner = scene.preset_id?;
    if owner == preset_id {
        return None;
    }
    Some(StreamPresetRef {
        id: i64::from(owner),
        name: presets.get(&owner).cloned().unwrap_or_default(),
    })
}

fn preset_summary(model: stream_preset::Model) -> StreamPresetSummary {
    StreamPresetSummary {
        id: i64::from(model.id),
        name: model.name,
        is_active: model.is_active != 0,
        position: model.position,
    }
}

fn checked_preset_name(name: &str) -> anyhow::Result<String> {
    preset_name(name).ok_or_else(|| {
        RepositoryError::Invalid(format!(
            "Názov predvoľby má mať 1 až {STREAM_PRESET_NAME_MAX} znakov"
        ))
        .into()
    })
}

fn ensure_preset_name_free(
    presets: &[stream_preset::Model],
    name: &str,
    exclude: Option<i32>,
) -> anyhow::Result<()> {
    let target = name.to_lowercase();
    if presets
        .iter()
        .any(|p| Some(p.id) != exclude && p.name.to_lowercase() == target)
    {
        return Err(RepositoryError::Conflict("Predvoľba s týmto názvom už existuje").into());
    }
    Ok(())
}
