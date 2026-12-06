//! Who needs the transcript (#1043): the open interpreter screens
//! (`/listen/ws` readers, [`ScreenGuard`]) and the operators' AI tips (the
//! `listen.aiTips` row in [`super::Rows`]). The supervisor reads [`needed`]
//! on every decision and publishes the [`TranscriptionDemand`] view on every
//! change — the midnight reset of every switch included (an id counts only
//! on its day) — INFO `transcription demand changed`.

use std::time::Duration;

use chrono::NaiveDate;
use presenter_core::listen::ai_tips::{tips_operators, AiTipsRow, TranscriptionDemand};
use presenter_core::listen::transcription::OffReason;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{Rows, Transcription, ASR_TARGET};
use crate::listen::ListenService;

/// The last interpreter screen closed this long ago still counts: a reload or
/// a network blip never stops and restarts the sessions.
pub(crate) const INTERPRETER_LINGER: Duration = Duration::from_secs(60);

/// The open interpreter screens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Screens {
    pub(crate) open: u32,
    /// When the last one closed (while none is open).
    pub(crate) closed_at: Option<Instant>,
}

impl Screens {
    /// An interpreter screen is open now or closed less than
    /// [`INTERPRETER_LINGER`] ago.
    pub(crate) fn wanted(&self, now: Instant) -> bool {
        self.open > 0
            || self
                .closed_at
                .is_some_and(|at| now.saturating_duration_since(at) < INTERPRETER_LINGER)
    }
}

/// The screens and the published view, owned by `Transcription`.
pub(crate) struct DemandState {
    pub(super) screens: watch::Sender<Screens>,
    pub(super) view: watch::Sender<TranscriptionDemand>,
}

impl DemandState {
    pub(crate) fn new() -> Self {
        Self {
            screens: watch::channel(Screens::default()).0,
            view: watch::channel(TranscriptionDemand::default()).0,
        }
    }
}

impl Transcription {
    /// The operators' AI tips (#1043): loaded at startup, saved by a switch;
    /// the generation to wait for (`decided_on`).
    pub(crate) fn set_ai_tips(&self, row: Option<AiTipsRow>) -> u64 {
        self.change(|rows| rows.ai_tips = row)
    }

    /// Who needs the transcript, as the supervisor last decided.
    pub(crate) fn demand(&self) -> TranscriptionDemand {
        self.demand.view.borrow().clone()
    }

    /// The interpreter screens open now (tests read the guard's effect).
    #[cfg(test)]
    pub(crate) fn screens(&self) -> Screens {
        *self.demand.screens.borrow()
    }

    /// Told every time [`Self::demand`] changes.
    pub(crate) fn demand_changes(&self) -> watch::Receiver<TranscriptionDemand> {
        self.demand.view.subscribe()
    }
}

/// One open interpreter screen; dropping it closes it.
pub(crate) struct ScreenGuard {
    listen: ListenService,
}

impl ScreenGuard {
    /// Count an interpreter screen open for the guard's life.
    pub(crate) fn open(listen: ListenService) -> Self {
        listen
            .transcription()
            .demand
            .screens
            .send_modify(|screens| {
                screens.open = screens.open.saturating_add(1);
                screens.closed_at = None;
            });
        Self { listen }
    }
}

impl Drop for ScreenGuard {
    fn drop(&mut self) {
        self.listen
            .transcription()
            .demand
            .screens
            .send_modify(|screens| {
                screens.open = screens.open.saturating_sub(1);
                if screens.open == 0 {
                    screens.closed_at = Some(Instant::now());
                }
            });
    }
}

/// Whether someone needs the transcript, and the view without `active`.
pub(super) fn needed(
    rows: &Rows,
    screens: Screens,
    today: NaiveDate,
    now: Instant,
) -> TranscriptionDemand {
    let tips_operators = tips_operators(rows.ai_tips.as_ref(), today);
    TranscriptionDemand {
        day: Some(today),
        needed: screens.wanted(now) || !tips_operators.is_empty(),
        tips_operators,
        interpreter_screens: screens.open,
        active: false,
        reason: None,
    }
}

/// The view after the decision: runs when nothing stops it; else why not
/// (the decision's reason, else the provider's block).
pub(super) fn decided(
    mut view: TranscriptionDemand,
    off: Option<OffReason>,
    blocked: Option<OffReason>,
) -> TranscriptionDemand {
    view.reason = off.or(blocked);
    view.active = view.reason.is_none();
    view
}

/// Publish the view when it changed; INFO on every change.
pub(super) fn publish(state: &DemandState, view: TranscriptionDemand) {
    let changed = state.view.send_if_modified(|current| {
        if *current == view {
            return false;
        }
        *current = view.clone();
        true
    });
    if changed {
        tracing::info!(
            target: ASR_TARGET,
            needed = view.needed,
            active = view.active,
            interpreter_screens = view.interpreter_screens,
            tips_operators = view.tips_operators.len(),
            day = ?view.day,
            "transcription demand changed"
        );
    }
}
