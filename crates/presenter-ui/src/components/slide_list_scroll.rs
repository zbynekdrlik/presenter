//! Operator slide-list scroll behavior. Extracted from `slide_list.rs` to
//! keep that file under the project's 1000-line cap.
//!
//! Issue #271: lookahead scroll, deterministic wheel scroll, scroll-to-top
//! on song open.

use leptos::prelude::*;
use presenter_core::{PresentationId, SlideId};
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::phone_song;

/// The grid of slides, also Biblia's (`pages/bible_slides.rs`).
const SLIDES: &str = "[data-role=\"slides\"]";
/// The slides of the open song.
const SONG_SLIDES: &str = "[data-role=\"song\"] [data-role=\"slides\"]";

/// Columns of a slide grid when its layout cannot be read (the
/// CSS default). The next-row anchor for an active slide at DOM index N is the
/// slide at index N + the grid's column count.
const DEFAULT_COLUMNS_PER_ROW: usize = 3;

/// Columns of `container` as laid out — #832 makes them a per-browser choice
/// (1–8), so the lookahead reads the computed `grid-template-columns`.
fn columns_per_row(container: &web_sys::HtmlElement) -> usize {
    web_sys::window()
        .and_then(|window| window.get_computed_style(container).ok().flatten())
        .and_then(|style| style.get_property_value("grid-template-columns").ok())
        .and_then(|tracks| crate::state::slide_columns::track_count(&tracks))
        .unwrap_or(DEFAULT_COLUMNS_PER_ROW)
}

/// Default fallback step for wheel scroll (pixels) when no slide card is
/// rendered yet to measure.
const DEFAULT_WHEEL_STEP_PX: f64 = 120.0;

/// Lookahead-aware scroll: ensures the active slide AND the next row of
/// slides are visible in the slide container. If the active
/// slide is on the last row (no next-row anchor), falls back to "ensure
/// active is visible". If the active slide is above the viewport (backward
/// navigation), top-aligns it.
///
/// Issue #271 concern 1.
pub(super) fn scroll_slide_into_view(slide_id: SlideId) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let active_selector = format!("{SONG_SLIDES} [data-slide-id=\"{slide_id}\"]");
    let Ok(Some(active_el)) = document.query_selector(&active_selector) else {
        return;
    };
    let Ok(Some(container_el)) = active_el.closest(SLIDES) else {
        return;
    };
    let Ok(container) = container_el.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    let Ok(active_html) = active_el.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };

    let container_rect = container.get_bounding_client_rect();
    let active_rect = active_html.get_bounding_client_rect();
    let scroll_top = container.scroll_top() as f64;

    // Backward navigation: top-align the active slide if it's above the viewport.
    if active_rect.top() < container_rect.top() {
        let delta = container_rect.top() - active_rect.top();
        container.set_scroll_top((scroll_top - delta) as i32);
        return;
    }

    // Find the next-row anchor: the slide at active_index + the column count
    // in DOM order within the same container.
    let columns = columns_per_row(&container);
    let cards = container.query_selector_all("[data-slide-id]").ok();
    let next_row_el: Option<web_sys::HtmlElement> = cards.and_then(|nodes| {
        let active_index = (0..nodes.length()).find(|index| {
            let card = nodes.item(*index);
            card.is_some_and(|card| card.is_same_node(Some(&active_html)))
        });
        let target_index = active_index? as usize + columns;
        nodes
            .item(target_index as u32)
            .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
    });

    if let Some(anchor) = next_row_el {
        // Scroll so the next-row anchor's bottom is at the container's bottom.
        let anchor_rect = anchor.get_bounding_client_rect();
        if anchor_rect.bottom() > container_rect.bottom() {
            let delta = anchor_rect.bottom() - container_rect.bottom();
            container.set_scroll_top((scroll_top + delta) as i32);
        }
    } else if active_rect.bottom() > container_rect.bottom() {
        // No next-row anchor (last row) — fall back to bottom-aligning active.
        let delta = active_rect.bottom() - container_rect.bottom();
        container.set_scroll_top((scroll_top + delta) as i32);
    }
}

/// Scrolls the slide container to its top. Used when the
/// operator opens a new presentation so the first slide is visible without
/// manual scroll-up. Issue #271 concern 3.
pub(super) fn scroll_slides_to_top() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(Some(container_el)) = document.query_selector(SONG_SLIDES) else {
        return;
    };
    let Ok(container) = container_el.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    container.set_scroll_top(0);
}

/// Returns the pixel distance one wheel notch should scroll the
/// slide container. Measures the first rendered slide card's
/// height + the grid row gap so the step adapts to user font-size scaling.
/// Falls back to `DEFAULT_WHEEL_STEP_PX` if no card is rendered.
fn step_for_wheel(container: &web_sys::HtmlElement) -> f64 {
    let Ok(Some(card_el)) = container.query_selector("[data-slide-id]") else {
        return DEFAULT_WHEEL_STEP_PX;
    };
    let Ok(card) = card_el.dyn_into::<web_sys::HtmlElement>() else {
        return DEFAULT_WHEEL_STEP_PX;
    };
    let card_height = card.get_bounding_client_rect().height();
    if card_height <= 0.0 {
        return DEFAULT_WHEEL_STEP_PX;
    }
    card_height + row_gap(container)
}

/// The grid's computed row gap in px (desktop 10 px since mockup v3, phone
/// differs) — read from the layout, never a copy of the CSS value.
fn row_gap(container: &web_sys::HtmlElement) -> f64 {
    web_sys::window()
        .and_then(|window| window.get_computed_style(container).ok().flatten())
        .and_then(|style| style.get_property_value("row-gap").ok())
        .and_then(|gap| parse_px(&gap))
        .unwrap_or(0.0)
}

/// "10px" → 10.0; "normal" or anything unparsable → None.
fn parse_px(value: &str) -> Option<f64> {
    value.trim().strip_suffix("px")?.trim().parse::<f64>().ok()
}

/// Cap a wheel event's vertical delta to one row of cards (`step`) per event,
/// preserving sign. Returns 0 when `delta_y` is 0 (no-op).
///
/// Issue #301: previously the wheel handler discarded `delta_y` magnitude and
/// always advanced one full row per event, so trackpad gestures (which fire
/// 20+ events per swipe) blasted through dozens of rows.
fn cap_wheel_delta(delta_y: f64, step: f64) -> f64 {
    if delta_y == 0.0 {
        return 0.0;
    }
    delta_y.signum() * delta_y.abs().min(step)
}

/// Wheel handler for slide: intercepts the native (accelerated)
/// scroll and applies a magnitude-respecting cap. Issue #271 concern 2:
/// neutralises macOS scroll acceleration. Issue #301: per-event delta is
/// capped at one row so high-frequency trackpad/mouse events can't blast
/// through the list.
pub(super) fn handle_wheel_event(ev: web_sys::WheelEvent) {
    ev.prevent_default();
    let delta_y = ev.delta_y();
    if delta_y == 0.0 {
        return;
    }
    let Some(target) = ev.target() else { return };
    let Ok(el) = target.dyn_into::<web_sys::Element>() else {
        return;
    };
    let Ok(Some(container_el)) = el.closest(SLIDES) else {
        return;
    };
    let Ok(container) = container_el.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    let step = step_for_wheel(&container);
    let capped = cap_wheel_delta(delta_y, step);
    container.set_scroll_top((container.scroll_top() as f64 + capped) as i32);
}

/// The slide is in view once the page is drawn.
pub(super) fn show_slide_soon(slide: SlideId) {
    gloo_timers::callback::Timeout::new(0, move || scroll_slide_into_view(slide)).forget();
}

/// Scroll so that the slide is in the middle of the list.
pub(super) fn center_slide(slide: SlideId) {
    let slide = crate::utils::window::document()
        .query_selector(&format!("{SONG_SLIDES} [data-slide-id=\"{slide}\"]"));
    let Some(slide) = slide.ok().flatten() else {
        return;
    };
    let Some(list) = slide.closest(SLIDES).ok().flatten() else {
        return;
    };
    let (slide, seen) = (
        slide.get_bounding_client_rect(),
        list.get_bounding_client_rect(),
    );
    let above = (seen.height() - slide.height()).max(0.0) / 2.0;
    let by = slide.top() - seen.top() - above;
    list.set_scroll_top(list.scroll_top() + by.round() as i32);
}

/// The slide that comes on the wall is in view, in Naživo only: in Úprava the
/// operator is where they write, and the stage moves every few seconds (#853).
/// The mode is read untracked, so switching it never scrolls.
pub(super) fn setup_scroll_on_stage_move(ctx: AppContext) {
    let song = ctx.on_now.song;
    Effect::new(move |before: Option<Option<SlideId>>| {
        let now = song.with(|stage| stage.as_ref().and_then(|stage| stage.current_slide_id));
        let is_live = ctx.mode.with_untracked(|mode| mode == "live");
        if let Some(slide) = now.filter(|_| is_live && now != before.flatten()) {
            show_slide_soon(slide);
        }
        now
    });
}

/// Scroll when a different song is SHOWN (its content arrived, not when the
/// selection id moves): to the top, so a new song starts at its first slide
/// (#271 concern 3) — or, for a song a Follow open just showed
/// (`AppContext::follow_landing`), to the stage's current slide when it is in
/// that song (#853).
/// Opening a song by hand, from search, a playlist or a reload always starts
/// at the top, Follow on or off. On a phone the song somebody asked for then
/// lies over the lists (`state::phone_song`).
pub(super) fn setup_scroll_on_song_shown(ctx: AppContext) {
    let selected_presentation = ctx.selected_presentation;
    let stage = ctx.on_now.song;
    let follow_landing = ctx.follow_landing;
    Effect::new(move |prev_id: Option<Option<PresentationId>>| {
        let current_id = selected_presentation.with(|p| p.as_ref().map(|p| p.id));
        // Consumed on every run, so a Follow open never marks a later one.
        let follow_opened =
            current_id.is_some() && follow_landing.with_value(|id| *id == current_id);
        follow_landing.set_value(None);
        if let Some(song) = current_id.filter(|_| current_id != prev_id.flatten()) {
            phone_song::song_shown(ctx, song);
            let stage_slide = if follow_opened {
                stage.with_untracked(|snapshot| {
                    snapshot
                        .as_ref()
                        .filter(|s| s.presentation_id == current_id)
                        .and_then(|s| s.current_slide_id)
                })
            } else {
                None
            };
            gloo_timers::callback::Timeout::new(0, move || match stage_slide {
                Some(slide_id) => scroll_slide_into_view(slide_id),
                None => scroll_slides_to_top(),
            })
            .forget();
        }
        current_id
    });
}

#[cfg(test)]
mod tests {
    use super::{cap_wheel_delta, parse_px};

    #[test]
    fn zero_delta_returns_zero() {
        assert_eq!(cap_wheel_delta(0.0, 90.0), 0.0);
    }

    #[test]
    fn small_positive_delta_passes_through() {
        assert_eq!(cap_wheel_delta(10.0, 90.0), 10.0);
    }

    #[test]
    fn small_negative_delta_passes_through() {
        assert_eq!(cap_wheel_delta(-10.0, 90.0), -10.0);
    }

    #[test]
    fn delta_exactly_at_step_passes_through() {
        assert_eq!(cap_wheel_delta(90.0, 90.0), 90.0);
    }

    #[test]
    fn negative_delta_exactly_at_step_passes_through() {
        assert_eq!(cap_wheel_delta(-90.0, 90.0), -90.0);
    }

    #[test]
    fn large_positive_delta_is_capped_at_step() {
        assert_eq!(cap_wheel_delta(500.0, 90.0), 90.0);
    }

    #[test]
    fn large_negative_delta_is_capped_at_negative_step() {
        assert_eq!(cap_wheel_delta(-500.0, 90.0), -90.0);
    }

    #[test]
    fn computed_px_values_parse_and_keywords_do_not() {
        assert_eq!(parse_px("10px"), Some(10.0));
        assert_eq!(parse_px(" 14.4px "), Some(14.4));
        assert_eq!(parse_px("normal"), None);
        assert_eq!(parse_px(""), None);
    }
}
