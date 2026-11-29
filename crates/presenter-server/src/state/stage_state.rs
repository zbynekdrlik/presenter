//! Stage-state mutation and slide-edit reconciliation for [`AppState`].
//!
//! Extracted from `state/mod.rs` (#486) to keep the central module under the
//! file-size cap. Behaviour is unchanged — these are the same `impl AppState`
//! methods, only relocated.

use super::song_start::{NoteOutcome, StageTrigger};
use super::stage::{
    build_stage_playlist_entries, stage_resolution_from_presentation, StageResolution,
};
use super::AppState;
use presenter_core::{PlaylistId, Presentation, PresentationId, Slide, SlideId, StageState};
use presenter_persistence::RepositoryError;
use std::time::Instant;
use uuid::Uuid;

impl AppState {
    /// A MANUAL trigger (operator, tablet, Companion, AI tool): it ends the
    /// wait of a song start and cancels every older AbleSet note (#1010).
    /// AbleSet notes use `show_ableset_slide`.
    pub async fn update_stage_state(
        &self,
        presentation_id: PresentationId,
        current_slide_id: SlideId,
        next_slide_id: Option<SlideId>,
        playlist_id: Option<PlaylistId>,
        entry_index: Option<u32>,
    ) -> anyhow::Result<()> {
        let state = StageState::new(
            Some(presentation_id),
            Some(current_slide_id),
            next_slide_id,
            playlist_id,
        )
        .with_active_entry_index(entry_index);
        let app = self.clone();
        self.finish_stage_change(async move {
            app.trigger_stage(presentation_id, state, StageTrigger::Manual)
                .await
        })
        .await?;
        Ok(())
    }

    /// Show `state`, whose slides must be slides of `presentation_id`.
    pub(super) async fn trigger_stage(
        &self,
        presentation_id: PresentationId,
        state: StageState,
        trigger: StageTrigger,
    ) -> anyhow::Result<NoteOutcome> {
        let correlation_id = Uuid::new_v4();
        let start = Instant::now();

        let (library_name, presentation) = self.validate_trigger(presentation_id, &state).await?;
        let t_validate_ms = start.elapsed().as_secs_f64() * 1000.0;

        // #515: serialize triggers — without this, two near-simultaneous
        // triggers from independent sources (operator + Companion pedal)
        // could interleave state-write / marker-switch / broadcast so the
        // stage ends on the LOSING trigger's layout or snapshot.
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        if let Some(refused) = self.refuse_trigger(&trigger) {
            return Ok(refused);
        }

        let db_start = Instant::now();
        self.store_trigger(&state, &trigger).await?;
        let t_db_write_ms = db_start.elapsed().as_secs_f64() * 1000.0;

        // #515: a slide carrying a stage-layout marker switches the stage
        // display BEFORE the resolution broadcast, so the snapshot below is
        // already published for the new layout. Never fails the trigger.
        // #1010: a note that waited must not undo a newer layout choice.
        let marker_start = Instant::now();
        if let Some(slide) = state.current_slide_id {
            let layouts_seen = match &trigger {
                StageTrigger::Manual => None,
                StageTrigger::AbleSet(origin) => Some(origin.stamp.layouts()),
            };
            self.apply_slide_stage_layout_marker(slide, layouts_seen)
                .await;
        }
        let t_marker_ms = marker_start.elapsed().as_secs_f64() * 1000.0;

        let broadcast_start = Instant::now();
        let shown = self
            .broadcast_trigger(&state, library_name, &presentation, correlation_id)
            .await;
        if let Err(err) = shown {
            // The slide is stored and the wait is over: the displays must not
            // stay on what was before (#1010).
            if let Err(again) = self.broadcast_stage_snapshots_locked().await {
                tracing::warn!(?again, "failed to publish a stored slide");
            }
            return Err(err);
        }
        let t_broadcast_ms = broadcast_start.elapsed().as_secs_f64() * 1000.0;

        let t_total_ms = start.elapsed().as_secs_f64() * 1000.0;
        tracing::info!(
            target: "presenter::stage::handler",
            correlation_id = %correlation_id,
            t_validate_ms,
            t_db_write_ms,
            t_marker_ms,
            t_broadcast_ms,
            t_total_ms,
            "stage handler timing"
        );

        Ok(NoteOutcome::Shown)
    }

    async fn validate_trigger(
        &self,
        presentation_id: PresentationId,
        state: &StageState,
    ) -> anyhow::Result<(String, Presentation)> {
        // #652 F4: `presentation_id` is the trigger's SUBJECT — a missing one
        // is the typed refusal (#584 pattern) the router downcasts to 404,
        // never a bare `anyhow!` that falls through to the router's default
        // 500 mapping.
        let Some((_, library_name, presentation)) =
            self.presentation_detail(presentation_id).await?
        else {
            return Err(RepositoryError::NotFound("presentation not found").into());
        };

        // #652 F4: `currentSlideId`/`nextSlideId` are BODY-referenced (not
        // the URL) — a stale client sending an id that doesn't belong to
        // this presentation is a body-referenced missing target, matching
        // the established convention used by `paste_slides`/`reorder_slides`
        // (422), not a bare `anyhow!` that fell through to 500 (or, before
        // this fix, was blanket-mapped to 400 at the router).
        let missing = |id: Option<SlideId>| {
            id.is_some_and(|id| !presentation.slides.iter().any(|slide| slide.id == id))
        };
        if missing(state.current_slide_id) {
            return Err(
                RepositoryError::TargetNotFound("current slide not found in presentation").into(),
            );
        }
        if missing(state.next_slide_id) {
            return Err(
                RepositoryError::TargetNotFound("next slide not found in presentation").into(),
            );
        }
        Ok((library_name, presentation))
    }

    async fn broadcast_trigger(
        &self,
        state: &StageState,
        library_name: String,
        presentation: &Presentation,
        correlation_id: Uuid,
    ) -> anyhow::Result<()> {
        let mut resolution = stage_resolution_from_presentation(
            presentation,
            Some(library_name),
            state.current_slide_id,
            state.next_slide_id,
        );
        if let Some(pid) = state.playlist_id {
            if let Some(playlist) = self.repository.fetch_playlist_by_id(pid).await? {
                let name_lookup = self
                    .repository
                    .fetch_presentation_names_for_playlist(&playlist)
                    .await?;
                resolution.playlist_id = Some(pid);
                resolution.playlist_name = Some(playlist.name.clone());
                resolution.active_entry_index = state.active_entry_index;
                resolution.playlist_entries = Some(build_stage_playlist_entries(
                    &playlist,
                    resolution.presentation_id,
                    state.active_entry_index,
                    &name_lookup,
                ));
            }
        }
        self.broadcast_stage_resolution(resolution, Some(correlation_id))
            .await
    }

    /// #566: the operator's broom acts like triggering an EMPTY slide — it
    /// blanks the slide output but KEEPS the presentation/playlist context
    /// (song name, playlist highlight, the layout's boxes). Only when nothing
    /// is on stage — or the on-stage presentation no longer exists — does it
    /// remain the full reset it used to be: persisting a dangling
    /// presentation_id would make a reconnecting stage client fall back to
    /// `resolve_default_stage` and show a DIFFERENT song's first slide.
    ///
    /// A manual action like a click (#1010): it ends the wait of a song start
    /// and cancels every older note. The stage keeps its owner.
    pub async fn clear_stage(&self) -> anyhow::Result<()> {
        let app = self.clone();
        self.finish_stage_change(async move { app.sweep_stage().await })
            .await
    }

    async fn sweep_stage(&self) -> anyhow::Result<()> {
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        let blanked = match self.repository.get_stage_state().await? {
            Some(prior) if prior.presentation_id.is_some() => {
                StageState::new(prior.presentation_id, None, None, prior.playlist_id)
                    .with_active_entry_index(prior.active_entry_index)
            }
            _ => StageState::cleared(),
        };
        let (state_to_persist, resolution) = match self.resolve_stage_from_state(&blanked).await? {
            Some(resolution) => (blanked, resolution),
            // The referenced presentation was deleted/trashed after the
            // trigger — blank context is unresolvable, fall back to the
            // full reset so nothing dangling is persisted.
            None => (StageState::cleared(), StageResolution::cleared()),
        };
        self.repository
            .upsert_stage_state(&state_to_persist)
            .await?;
        let ended_a_wait = self.note_stage_swept();
        let swept = self.broadcast_stage_resolution(resolution, None).await;
        if swept.is_ok() && !ended_a_wait {
            return Ok(());
        }
        if ended_a_wait {
            if let Err(err) = self.settle_stage_for_song().await {
                tracing::warn!(?err, "failed to settle the swept stage");
            }
        }
        self.broadcast_stage_snapshots_locked().await?;
        swept
    }

    pub(super) fn reindex_slides(slides: &mut [Slide]) {
        for (index, slide) in slides.iter_mut().enumerate() {
            slide.order = index as u32;
        }
    }

    pub(super) async fn reconcile_stage_state_after_edit(
        &self,
        presentation_id: PresentationId,
        slides: &[Slide],
    ) -> anyhow::Result<()> {
        // Read, change, write: a trigger in between would be undone (#1010).
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        let Some(mut state) = self.repository.get_stage_state().await? else {
            return Ok(());
        };
        if state.presentation_id != Some(presentation_id) {
            return Ok(());
        }

        if slides.is_empty() {
            if state.current_slide_id.is_some() || state.next_slide_id.is_some() {
                state.current_slide_id = None;
                state.next_slide_id = None;
                self.repository.upsert_stage_state(&state).await?;
            }
            return Ok(());
        }

        let mut changed = false;
        let contains = |id: Option<SlideId>| {
            id.is_none_or(|target| slides.iter().any(|slide| slide.id == target))
        };
        if !contains(state.current_slide_id) {
            state.current_slide_id = Some(slides[0].id);
            state.next_slide_id = slides.get(1).map(|slide| slide.id);
            changed = true;
        } else if !contains(state.next_slide_id) {
            if let Some(current) = state.current_slide_id {
                if let Some(position) = slides.iter().position(|slide| slide.id == current) {
                    state.next_slide_id = slides.get(position + 1).map(|slide| slide.id);
                } else {
                    state.next_slide_id = slides.get(1).map(|slide| slide.id);
                }
            } else {
                state.next_slide_id = slides.get(1).map(|slide| slide.id);
            }
            changed = true;
        }

        if changed {
            self.repository.upsert_stage_state(&state).await?;
        }
        Ok(())
    }
}
