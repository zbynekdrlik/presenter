//! Operator slide-list scroll behavior. Extracted from `slide_list.rs` to
//! keep that file under the project's 1000-line cap.
//!
//! Issue #271: lookahead scroll, deterministic wheel scroll, scroll-to-top
//! on song open.

use leptos::prelude::*;
use presenter_core::{PresentationId, SlideId};
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::mode::Mode;
use crate::state::phone_over;

/// The grid of slides, also Biblia's (`pages/bible_deck.rs`).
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

/// Room between a slide and the edge of the grid; the ring of the live one is
/// drawn outside it.
const ROOM: f64 = 10.0;

/// Shows the slide and the next row of slides (#271 concern 1). One that is
/// above goes to the top of the grid; one on the last row is just shown.
pub(crate) fn show_with_next_row(grid: &web_sys::HtmlElement, slide: &web_sys::HtmlElement) {
    let (seen, at) = (
        grid.get_bounding_client_rect(),
        slide.get_bounding_client_rect(),
    );
    // How far it can go up and still be seen whole; less than nothing: it has
    // to come down, as far as the grid goes.
    let above = (at.top() - ROOM - seen.top()).max(-f64::from(grid.scroll_top()));
    if above < 0.0 {
        scroll_by(grid, above);
        return;
    }
    let last =
        next_row(grid, slide).map_or(at.bottom(), |next| next.get_bounding_client_rect().bottom());
    let below = last + ROOM - seen.bottom();
    if below > 0.0 {
        scroll_by(grid, below.min(above));
    }
}

/// The slide under this one: as many further on as there are in a row.
fn next_row(grid: &web_sys::HtmlElement, slide: &web_sys::HtmlElement) -> Option<web_sys::Element> {
    let all = grid.query_selector_all("[data-slide-id]").ok()?;
    let at = (0..all.length()).find(|at| {
        let one = all.item(*at);
        one.is_some_and(|one| one.is_same_node(Some(slide)))
    })?;
    let next = all.item(at + columns_per_row(grid) as u32)?;
    next.dyn_into().ok()
}

/// Puts the slide in the middle of the grid.
pub(crate) fn center(grid: &web_sys::HtmlElement, slide: &web_sys::HtmlElement) {
    let (seen, at) = (
        grid.get_bounding_client_rect(),
        slide.get_bounding_client_rect(),
    );
    let above = (seen.height() - at.height()).max(0.0) / 2.0;
    scroll_by(grid, at.top() - seen.top() - above);
}

fn scroll_by(grid: &web_sys::HtmlElement, by: f64) {
    grid.set_scroll_top((f64::from(grid.scroll_top()) + by).round() as i32);
}

/// A slide on the page, in the grid that `grid` selects.
pub(crate) fn find_slide(
    grid: &str,
    slide: impl std::fmt::Display,
) -> Option<(web_sys::HtmlElement, web_sys::HtmlElement)> {
    let grid = crate::utils::window::document().query_selector(grid);
    let grid: web_sys::HtmlElement = grid.ok().flatten()?.dyn_into().ok()?;
    let slide = grid.query_selector(&format!("[data-slide-id=\"{slide}\"]"));
    let slide = slide.ok().flatten()?.dyn_into().ok()?;
    Some((grid, slide))
}

fn scroll_slide_into_view(slide: SlideId) {
    if let Some((grid, slide)) = find_slide(SONG_SLIDES, slide) {
        show_with_next_row(&grid, &slide);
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
pub(crate) fn handle_wheel_event(ev: web_sys::WheelEvent) {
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

/// Scroll so that the slide of the song is in the middle of the list.
pub(super) fn center_slide(slide: SlideId) {
    if let Some((grid, slide)) = find_slide(SONG_SLIDES, slide) {
        center(&grid, &slide);
    }
}

/// The slide that comes on the wall is in view, in Naživo only: in Úprava the
/// operator is where they write, and the stage moves every few seconds (#853).
/// The mode is read untracked, so switching it never scrolls.
pub(super) fn setup_scroll_on_stage_move(ctx: AppContext) {
    let song = ctx.on_now.song;
    Effect::new(move |before: Option<Option<SlideId>>| {
        let now = song.with(|stage| stage.as_ref().and_then(|stage| stage.current_slide_id));
        let is_live = ctx.mode.get_untracked() == Mode::Live;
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
/// lies over the lists (`state::phone_over`).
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
            phone_over::song_shown(ctx, song);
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
