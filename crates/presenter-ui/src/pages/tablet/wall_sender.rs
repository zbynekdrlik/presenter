//! Sends the tablet's taps (#1009): the browser side of
//! [`crate::state::wall_tap`], which holds every decision. It owns the
//! requests and the timers; a timer may fire late (a sleeping tablet), so
//! the state machine looks at the clocks again every time.

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::bible::wall::{ClearWall, ReadWall, ShowPreparedSlide, TapAsk};
use presenter_core::bible::wall_tap::WallState;
use web_sys::AbortController;

use crate::api::call::{call_within, outgoing};
use crate::api::limited::send_limited;
use crate::state::server_clock::PageTime;
use crate::state::tablet::{OwnSlide, TabletContext};
use crate::state::wall_tap::{
    Attempt, AttemptEnd, Confirms, Step, TapAction, TapFailure, WallNews, WallTaps,
    ATTEMPT_PATIENCE_MS,
};
use crate::utils::window::now_ms;

fn page_time() -> PageTime {
    PageTime {
        monotonic: now_ms(),
        wall: js_sys::Date::now(),
    }
}

/// While the page is in doubt which server runs, it reads the wall once, then
/// after 1, 2, 4 and 8 s (the last pause repeats) until it knows.
const SETTLE_PAUSES_MS: [u32; 4] = [1_000, 2_000, 4_000, 8_000];

/// The page's taps and their open requests. The page never unmounts.
#[derive(Clone, Copy)]
pub struct WallSender {
    taps: StoredValue<WallTaps>,
    requests: StoredValue<Vec<AbortController>, LocalStorage>,
    /// The reads made in doubt are running.
    settling: StoredValue<bool>,
}

impl WallSender {
    pub fn new() -> Self {
        let page_id = uuid::Uuid::new_v4().to_string();
        Self {
            taps: StoredValue::new(WallTaps::new(page_id)),
            requests: StoredValue::new_local(Vec::new()),
            settling: StoredValue::new(false),
        }
    }

    /// Mark the tap as pending at once and send it.
    pub fn tap(self, ctx: &TabletContext, action: TapAction) {
        let seq = self
            .taps
            .try_update_value(|taps| taps.begin(action, page_time()));
        self.cancel_requests();
        ctx.failed_tap.set(None);
        ctx.hide_toast();
        self.show_pending(ctx);
        let Some(seq) = seq else { return };
        self.send(ctx, seq, 0);
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move { self.watch_deadline(&ctx, seq).await });
    }

    /// The wall as the server tells it: when a line opens and after each change.
    pub fn wall_changed(self, ctx: &TabletContext, wall: &WallState) {
        let news = self
            .taps
            .try_update_value(|taps| taps.wall_news(wall, page_time()));
        self.show_news(ctx, news);
    }

    fn show_news(self, ctx: &TabletContext, news: Option<WallNews>) {
        self.settle(ctx);
        match news {
            Some(WallNews::Own { action, confirms }) => {
                if confirms == Confirms::Pending {
                    self.cancel_requests();
                }
                if confirms == Confirms::Failed {
                    // It was reported as "not shown", and it is shown.
                    ctx.failed_tap.set(None);
                }
                self.show_pending(ctx);
                if let Some(action) = action {
                    mark_on_wall(ctx, &action);
                    if confirms != Confirms::Nothing {
                        show_confirmation(ctx, &action);
                    }
                }
            }
            // The verse itself comes with the `Bible` event.
            Some(WallNews::OtherDevice) => ctx.own_slide.set(None),
            Some(WallNews::Old) | None => {}
        }
        self.check(ctx);
    }

    /// Learn the server's clock and newest change.
    async fn read_wall(self, ctx: &TabletContext) {
        let Some(asked) = self.taps.try_with_value(WallTaps::asking) else {
            return;
        };
        // A failed read costs the next tap one more round trip.
        if let Ok(wall) = call_within(ReadWall, (), (), super::READ_LIMIT_MS).await {
            let news = self
                .taps
                .try_update_value(|taps| taps.wall_read(&wall, &asked, page_time()));
            self.show_news(ctx, news);
        }
    }

    /// A message of another server put the page in doubt: read the wall
    /// until it knows which one runs, one read at a time. Taps go on.
    fn settle(self, ctx: &TabletContext) {
        let in_doubt = self.taps.with_value(WallTaps::in_doubt);
        if !in_doubt || self.settling.get_value() {
            return;
        }
        self.settling.set_value(true);
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            for n in 0.. {
                if !self.taps.with_value(WallTaps::in_doubt) {
                    break;
                }
                self.read_wall(&ctx).await;
                let pause = SETTLE_PAUSES_MS[n.min(SETTLE_PAUSES_MS.len() - 1)];
                TimeoutFuture::new(pause).await;
            }
            self.settling.set_value(false);
        });
    }

    /// End a tap whose deadline has passed: time may have gone by unnoticed.
    pub fn check(self, ctx: &TabletContext) {
        if let Some(step) = self.taps.try_update_value(|taps| taps.check(page_time())) {
            self.follow(ctx, step);
        }
    }

    async fn watch_deadline(self, ctx: &TabletContext, seq: u64) {
        while let Some(left) = self
            .taps
            .with_value(|taps| taps.time_left(seq, page_time()))
        {
            TimeoutFuture::new(left.max(1)).await;
            if self.is_waiting(seq) {
                self.check(ctx);
            }
        }
    }

    fn is_waiting(self, seq: u64) -> bool {
        let left = self
            .taps
            .with_value(|taps| taps.time_left(seq, page_time()));
        left.is_some()
    }

    /// Send the attempt after attempt `after`, if it is still wanted.
    fn send(self, ctx: &TabletContext, seq: u64, after: u32) {
        let next = self
            .taps
            .try_update_value(|taps| taps.attempt(seq, after, page_time()));
        let Some(attempt) = next.flatten() else {
            return;
        };
        let number = attempt.number;
        let waiting = ctx.clone();
        leptos::task::spawn_local(async move {
            TimeoutFuture::new(ATTEMPT_PATIENCE_MS).await;
            let step = self
                .taps
                .try_update_value(|taps| taps.overdue(seq, number, page_time()));
            self.follow_tap(&waiting, seq, step);
        });
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            let end = self.request(&attempt).await;
            let step = self
                .taps
                .try_update_value(|taps| taps.finish(seq, number, end, page_time()));
            self.settle(&ctx);
            self.follow_tap(&ctx, seq, step);
        });
    }

    async fn request(self, attempt: &Attempt) -> AttemptEnd {
        let ask = TapAsk {
            tap: Some(attempt.tap.clone()),
            previous_tap: attempt.previous.clone(),
        };
        let request = match attempt.action {
            TapAction::Show {
                presentation_id,
                slide_id,
            } => outgoing(ShowPreparedSlide, &(presentation_id, slide_id), &ask),
            TapAction::Clear => outgoing(ClearWall, &(), &ask),
        };
        let (Ok(request), Ok(abort)) = (request, AbortController::new()) else {
            return AttemptEnd::Rejected("cannot build the request".to_string());
        };
        self.requests
            .update_value(|requests| requests.push(abort.clone()));
        let answer = send_limited(&request, attempt.limit_ms, &abort).await;
        answer.map_or(AttemptEnd::Lost, |(status, body)| {
            AttemptEnd::of_response(status, &body)
        })
    }

    fn follow_tap(self, ctx: &TabletContext, seq: u64, step: Option<Step>) {
        match step {
            Some(Step::Send { after, wait_ms: 0 }) => self.send(ctx, seq, after),
            Some(Step::Send { after, wait_ms }) => {
                let ctx = ctx.clone();
                leptos::task::spawn_local(async move {
                    TimeoutFuture::new(wait_ms).await;
                    self.send(&ctx, seq, after);
                });
            }
            Some(step) => self.follow(ctx, step),
            None => {}
        }
    }

    /// Show how a tap ended.
    fn follow(self, ctx: &TabletContext, step: Step) {
        match step {
            Step::Nothing | Step::Send { .. } => {}
            Step::Confirmed { action, on_wall } => {
                self.cancel_requests();
                self.show_pending(ctx);
                if on_wall {
                    mark_on_wall(ctx, &action);
                    show_confirmation(ctx, &action);
                }
            }
            Step::Failed { action, failure } => {
                self.cancel_requests();
                self.show_pending(ctx);
                if let TapFailure::OtherDevice { is_told } = failure {
                    ctx.own_slide.set(None);
                    // What the line told last is older than the change.
                    if !is_told {
                        ctx.active_broadcast.set(None);
                    }
                }
                show_failure(ctx, action, &failure);
            }
        }
    }

    /// Aborting a request that already ended does nothing.
    fn cancel_requests(self) {
        let requests = self.requests.try_update_value(std::mem::take);
        for abort in requests.unwrap_or_default() {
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
    let own = match *action {
        TapAction::Clear => {
            ctx.active_broadcast.set(None);
            None
        }
        TapAction::Show {
            presentation_id,
            slide_id: id,
        } => Some(OwnSlide {
            id,
            is_empty: ctx.slides_cache.with_untracked(|cache| {
                let slides = cache.get(&presentation_id).into_iter().flatten();
                slides.into_iter().any(|one| one.id == id && one.is_empty())
            }),
        }),
    };
    ctx.own_slide.set(own);
}

fn show_confirmation(ctx: &TabletContext, action: &TapAction) {
    let text = match action {
        TapAction::Show { .. } => "Na stene",
        TapAction::Clear => "Verš je zo steny preč",
    };
    ctx.show_toast(text, "success");
}

/// Stays until the next tap, or until a late event shows that the change was
/// made after all.
fn show_failure(ctx: &TabletContext, action: TapAction, failure: &TapFailure) {
    let what = match action {
        // Tapped once more while it is there.
        TapAction::Show { slide_id, .. } if untrack(|| ctx.is_on_wall(slide_id)) => {
            "Ťuknutie neprešlo"
        }
        TapAction::Show { .. } => "Nie je na stene",
        TapAction::Clear => "Stena sa nezmazala",
    };
    let why: &str = match failure {
        TapFailure::NoAnswer => "server neodpovedá, ťukni znova",
        TapFailure::OtherDevice { .. } => "medzitým ju zmenilo iné zariadenie",
        TapFailure::Rejected(message) => message,
    };
    ctx.failed_tap.set(Some(action));
    ctx.show_lasting_toast(&format!("{what}: {why}"), "error");
}
