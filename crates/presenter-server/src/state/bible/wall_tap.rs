//! Tapped wall changes (#1009): judge and change are one step under
//! `BibleManager::wall_order`, in a task of its own. A tablet that aborts its
//! request makes hyper drop the handler, and a show dropped half way would be
//! recorded but not shown; its retry would then be confirmed.

use super::{BibleSlideReferenceMetadata, WallChange};
use crate::state::bible_show_log::BibleShowOrigin;
use crate::state::AppState;
use anyhow::Context;
use presenter_core::bible::wall_order::TapVerdict;
use presenter_core::bible::wall_tap::{TapAnswer, TapReport, WallState, WallTap};
use presenter_core::BibleSlideOutput;
use tracing::Instrument;

/// A tap with the page's measurement of its previous one.
#[derive(Debug, Clone)]
pub(crate) struct TappedRequest {
    pub(crate) tap: WallTap,
    pub(crate) previous: Option<TapReport>,
    pub(crate) client_ip: String,
}

impl AppState {
    /// The wall's newest change (`GET /bible/wall`).
    pub(crate) async fn bible_wall(&self) -> WallState {
        let order = self.bible.wall_order.lock().await;
        order.state(self.bible.uptime_ms())
    }

    /// `trigger_bible_slide_output` for a tap: only when it is the newest.
    pub(crate) async fn show_tapped_slide(
        &self,
        output: BibleSlideOutput,
        reference_metadata: BibleSlideReferenceMetadata,
        origin: BibleShowOrigin,
        request: TappedRequest,
    ) -> anyhow::Result<TapAnswer> {
        let broadcast = Box::new(super::slide_broadcast(&output, reference_metadata));
        let change = WallChange::Show {
            output,
            broadcast,
            origin,
        };
        self.change_wall_if_newest(change, request).await
    }

    /// `clear_bible_broadcast` for a tap: only when it is the newest.
    pub(crate) async fn clear_tapped_wall(
        &self,
        request: TappedRequest,
    ) -> anyhow::Result<TapAnswer> {
        self.change_wall_if_newest(WallChange::Clear, request).await
    }

    async fn change_wall_if_newest(
        &self,
        change: WallChange,
        request: TappedRequest,
    ) -> anyhow::Result<TapAnswer> {
        let state = self.clone();
        let task = async move {
            let mut order = state.bible.wall_order.lock().await;
            // Read under the lock: a tap that waited for it is older by then.
            match order.judge(&request.tap, state.bible.uptime_ms()) {
                TapVerdict::Apply => {
                    log_previous_tap(&request);
                    let source = Some(request.tap.source());
                    state.change_wall(&mut order, change, source).await;
                    order.applied(&request.tap, state.bible.uptime_ms())
                }
                TapVerdict::Answer(answer) => {
                    log_unapplied_tap(&request, &answer);
                    answer
                }
            }
        };
        tokio::spawn(task.in_current_span())
            .await
            .context("the wall change did not finish")
    }
}

/// How long the tablet waited for its previous tap. Logged only with an
/// APPLIED tap: a retry is never applied twice, so this is one line per tap.
fn log_previous_tap(request: &TappedRequest) {
    let Some(previous) = &request.previous else {
        return;
    };
    tracing::info!(
        target: "presenter::bible::tap",
        page_id = request.tap.page_id.as_str(),
        previous_seq = previous.seq,
        round_trip_ms = previous.round_trip_ms,
        attempts = previous.attempts,
        outcome = previous.outcome.as_str(),
        client_ip = request.client_ip.as_str(),
        "previous tap"
    );
}

/// A refused tap, or a retry of one that is already on the wall: both mean
/// that a request was late.
fn log_unapplied_tap(request: &TappedRequest, answer: &TapAnswer) {
    tracing::info!(
        target: "presenter::bible::late_tap",
        page_id = request.tap.page_id.as_str(),
        seq = request.tap.seq,
        refusal = ?answer.refusal,
        client_ip = request.client_ip.as_str(),
        "tap not applied"
    );
}
