//! Sends the tablet's taps (#1009): the browser side of
//! [`crate::state::wall_tap`], which holds every decision. One request at a
//! time: a newer tap cancels the older one's.

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_core::bible::wall_tap::{TapReport, WallState, WallTap};
use web_sys::AbortController;

use crate::api::bible;
use crate::api::limited::send_limited;
use crate::components::stage::ndi_watchdog::now_ms;
use crate::state::tablet::TabletContext;
use crate::state::wall_tap::{
    Attempt, Step, TapAction, TapFailure, WallNews, WallTaps, ATTEMPT_TIMEOUT_MS,
};

/// How long the read of the wall's revision may take.
const WALL_READ_LIMIT_MS: u32 = 5_000;

/// The page's taps and the running request. The page never unmounts.
#[derive(Clone, Copy)]
pub struct WallSender {
    taps: StoredValue<WallTaps>,
    request: StoredValue<Option<AbortController>, LocalStorage>,
}

impl WallSender {
    pub fn new() -> Self {
        let page_id = uuid::Uuid::new_v4().to_string();
        Self {
            taps: StoredValue::new(WallTaps::new(page_id)),
            request: StoredValue::new_local(None),
        }
    }

    /// Mark the tap as pending at once and send it.
    pub fn tap(self, ctx: &TabletContext, action: TapAction) {
        let seq = self
            .taps
            .try_update_value(|taps| taps.begin(action, now_ms()));
        self.cancel_request();
        ctx.failed_tap.set(None);
        ctx.hide_toast();
        self.show_pending(ctx);
        if let Some(seq) = seq {
            let ctx = ctx.clone();
            leptos::task::spawn_local(async move { self.run(&ctx, seq).await });
        }
    }

    /// The wall changed (the live event, or a read of it).
    pub fn wall_changed(self, ctx: &TabletContext, wall: &WallState) {
        let news = self
            .taps
            .try_update_value(|taps| taps.wall_news(wall, now_ms()));
        match news {
            Some(WallNews::Own {
                action,
                ends_pending,
            }) => {
                if ends_pending {
                    self.cancel_request();
                }
                self.show_pending(ctx);
                if let Some(action) = action {
                    mark_on_wall(ctx, &action);
                    if ends_pending {
                        show_confirmation(ctx, &action);
                    }
                }
            }
            // The verse itself comes with the `Bible` event.
            Some(WallNews::OtherDevice) => ctx.active_slide_id.set(None),
            Some(WallNews::Old) | None => {}
        }
    }

    /// Learn the newest revision: when the page opens and after a reconnect.
    pub async fn read_wall(self, ctx: &TabletContext) {
        // A failed read costs the next tap one more round trip.
        if let Ok(wall) = bible::get_wall(WALL_READ_LIMIT_MS).await {
            self.wall_changed(ctx, &wall);
        }
    }

    async fn run(self, ctx: &TabletContext, seq: u64) {
        loop {
            let next = self.taps.try_update_value(|taps| taps.attempt(seq));
            let Some((action, tap, report)) = next.flatten() else {
                return;
            };
            let attempt = self.send(&action, &tap, report.as_ref()).await;
            let step = self
                .taps
                .try_update_value(|taps| taps.finish(seq, attempt, now_ms()));
            match step {
                Some(Step::SendAfter(0)) => {}
                Some(Step::SendAfter(pause)) => TimeoutFuture::new(pause).await,
                Some(Step::Confirmed { action, on_wall }) => {
                    self.show_pending(ctx);
                    if on_wall {
                        mark_on_wall(ctx, &action);
                        show_confirmation(ctx, &action);
                    }
                    return;
                }
                Some(Step::Failed { action, failure }) => {
                    self.show_pending(ctx);
                    return show_failure(ctx, action, &failure);
                }
                Some(Step::Stale) | None => return,
            }
        }
    }

    async fn send(
        self,
        action: &TapAction,
        tap: &WallTap,
        previous: Option<&TapReport>,
    ) -> Attempt {
        let (Ok(body), Ok(abort)) = (bible::tap_body(tap, previous), AbortController::new()) else {
            return Attempt::Rejected("cannot build the request".to_string());
        };
        self.request.set_value(Some(abort.clone()));
        let path = bible::tap_path(action);
        let answer = send_limited("POST", &path, Some(&body), ATTEMPT_TIMEOUT_MS, &abort).await;
        answer.map_or(Attempt::Lost, |(status, body)| {
            Attempt::of_response(status, &body)
        })
    }

    /// Aborting a request that already ended does nothing.
    fn cancel_request(self) {
        if let Some(Some(abort)) = self.request.try_update_value(Option::take) {
            abort.abort();
        }
    }

    fn show_pending(self, ctx: &TabletContext) {
        let pending = self.taps.with_value(|taps| taps.pending().cloned());
        ctx.pending_tap.set(pending);
    }
}

/// The server confirmed that this is on the wall.
fn mark_on_wall(ctx: &TabletContext, action: &TapAction) {
    if *action == TapAction::Clear {
        ctx.active_broadcast.set(None);
    }
    let slide_id = action.slide_id().map(str::to_string);
    ctx.active_slide_id.set(slide_id);
}

fn show_confirmation(ctx: &TabletContext, action: &TapAction) {
    let text = match action {
        TapAction::Show { .. } => "Slide triggered",
        TapAction::Clear => "Bible cleared",
    };
    ctx.show_toast(text, "success");
}

/// Stays until the next tap: the wall does not show what was tapped.
fn show_failure(ctx: &TabletContext, action: TapAction, failure: &TapFailure) {
    let what = match action {
        TapAction::Show { .. } => "Not shown",
        TapAction::Clear => "Not cleared",
    };
    let why: &str = match failure {
        TapFailure::NoAnswer => "no answer from the server, tap again",
        TapFailure::OtherDevice => "Another device changed the wall",
        TapFailure::Rejected(message) => message,
    };
    ctx.failed_tap.set(Some(action));
    ctx.show_lasting_toast(&format!("{what}: {why}"), "error");
}
