//! The stage layout of a slide (#515).
//!
//! The operator can mark a slide with a stage layout; when that slide becomes
//! current (`POST /stage/state`), the server switches the stage display to the
//! marked layout exactly like `POST /stage/layout` does (persist + broadcast
//! over /live/ws). Slides without a marker leave the layout untouched.

use super::stage_display::LayoutChange;
use super::AppState;
use presenter_core::SlideId;

impl AppState {
    /// Trigger hook (#515): when the now-current slide carries a marker and
    /// the stage is on a different layout, switch — same path as
    /// `POST /stage/layout` (persist + `LiveEvent::StageLayout` + snapshot
    /// broadcast). A stale marker (layout removed in a later release) must
    /// NEVER fail the slide trigger: log and continue.
    ///
    /// `layouts_seen` (#1010): the number of layouts the operator had chosen
    /// when the slide was asked for. A newer choice wins over the marker.
    pub(super) async fn apply_slide_stage_layout_marker(
        &self,
        slide_id: SlideId,
        layouts_seen: Option<u64>,
    ) {
        let code = match self.songbook.slides.layout_of(slide_id).await {
            Ok(Some(code)) => code,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!(
                    target: "presenter::stage::slide_layout",
                    ?err,
                    slide_id = %slide_id,
                    "failed to look up slide stage-layout marker — leaving layout unchanged"
                );
                return;
            }
        };
        if self.stage_layout_code().await == code {
            return;
        }
        // A marker publishes no snapshots: the trigger broadcasts the fresh
        // resolution right after this call, so the full-context snapshot fan-
        // out inside the switch would reach every /live/ws client twice.
        let change = LayoutChange::Marker { layouts_seen };
        let switched = self.switch_stage_layout(&code, change).await;
        if switched.is_ok() && self.stage_layout_code().await != code {
            tracing::info!(
                target: "presenter::stage::slide_layout",
                slide_id = %slide_id,
                layout_code = %code,
                "slide marker skipped — a newer layout was chosen"
            );
            return;
        }
        match switched {
            Ok(layout) => {
                tracing::info!(
                    target: "presenter::stage::slide_layout",
                    slide_id = %slide_id,
                    layout_code = %layout.code,
                    "stage layout switched by slide marker"
                );
            }
            Err(err) => {
                // Two failure modes share this arm: an unusable marker code
                // (validation failed — layout genuinely unchanged) and a
                // broadcast error AFTER the switch was committed (clients
                // already received StageLayout). Do not claim "unchanged".
                tracing::warn!(
                    target: "presenter::stage::slide_layout",
                    ?err,
                    slide_id = %slide_id,
                    layout_code = %code,
                    "slide stage-layout marker switch failed — invalid marker, or the switch committed but its broadcast errored"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::state::AppState;
    use presenter_core::{Presentation, DEFAULT_STAGE_LAYOUT_CODE};

    async fn seeded_state() -> (AppState, Presentation) {
        let state = AppState::in_memory().await.unwrap();
        crate::state::seed_sample_library(&state).await.unwrap();
        let libraries = state.songbook().libraries.read_all().await.unwrap();
        let presentation = libraries[0].presentations[0].clone();
        (state, presentation)
    }

    /// The core #515 behavior: triggering a slide that carries a marker
    /// switches the stage layout, exactly like `POST /stage/layout` would.
    #[tokio::test]
    async fn triggering_marked_slide_switches_stage_layout() {
        let (state, presentation) = seeded_state().await;
        let current = presentation.slides[0].id;
        let next = presentation.slides.get(1).map(|slide| slide.id);

        state
            .set_stage_layout_code(DEFAULT_STAGE_LAYOUT_CODE)
            .await
            .unwrap();
        state
            .songbook()
            .slides
            .set_layout(presentation.id, current, Some("fulltext"))
            .await
            .unwrap();

        state
            .update_stage_state(presentation.id, current, next, None, None)
            .await
            .unwrap();

        assert_eq!(state.stage_layout_code().await, "fulltext");
    }

    /// A slide WITHOUT a marker leaves the operator-chosen layout untouched —
    /// markers switch, absence never reverts.
    #[tokio::test]
    async fn triggering_unmarked_slide_keeps_current_layout() {
        let (state, presentation) = seeded_state().await;
        let marked = presentation.slides[0].id;
        let unmarked = presentation.slides[1].id;

        state
            .set_stage_layout_code(DEFAULT_STAGE_LAYOUT_CODE)
            .await
            .unwrap();
        state
            .songbook()
            .slides
            .set_layout(presentation.id, marked, Some("fulltext"))
            .await
            .unwrap();

        // Marked slide switches …
        state
            .update_stage_state(presentation.id, marked, Some(unmarked), None, None)
            .await
            .unwrap();
        assert_eq!(state.stage_layout_code().await, "fulltext");

        // … the following unmarked slide does NOT revert.
        state
            .update_stage_state(presentation.id, unmarked, None, None, None)
            .await
            .unwrap();
        assert_eq!(state.stage_layout_code().await, "fulltext");
    }

    /// A stale marker (its layout no longer usable) must never fail the slide
    /// trigger — the trigger succeeds and the layout stays unchanged.
    #[tokio::test]
    async fn stale_marker_does_not_fail_slide_trigger() {
        let (state, presentation) = seeded_state().await;
        let current = presentation.slides[0].id;

        // Write an invalid marker directly through the repository, bypassing
        // the assignment validation (simulates a layout removed in a later
        // release while the DB row survived).
        state
            .repository()
            .set_slide_stage_layout(presentation.id, current, "removed-layout")
            .await
            .unwrap();
        state
            .set_stage_layout_code(DEFAULT_STAGE_LAYOUT_CODE)
            .await
            .unwrap();

        state
            .update_stage_state(presentation.id, current, None, None, None)
            .await
            .unwrap();

        assert_eq!(state.stage_layout_code().await, DEFAULT_STAGE_LAYOUT_CODE);
    }
}
