//! The interpreter's Bible area (#852 spec §8.4, right column below the
//! tips): the reference large and the Slovak verse text from the database in
//! the wall's MAIN translation, auto-fit (`bible_text_px`), the cited range.
//!
//! Sources, by priority (`state::interpreter_view::takes_place`):
//! 1. the verse ON THE WALL — `BibleSlide` (its `main_text` / `main_reference`
//!    are the main translation read from the DB by the server), and
//!    `GET /bible/active-slide` on load and after every (re)connect (the hub
//!    never replays; an answer that a live event overtook is dropped);
//! 2. the latest DETECTED reference — [`BibleAreaModel::show_detected`], the
//!    seam the verse detection (#852 C4, lane T4) plugs into once it exposes
//!    its event; it brings the resolved reference + main-translation text.
//!
//! A verse stays until replaced or 5 min (a 10 s tick re-checks); a cleared
//! wall keeps its verse but lets a detected reference replace it.

use crate::api;
use crate::state::interpreter::FetchGuard;
use crate::state::interpreter_view::{
    bible_text_px, fetched_shown_at, takes_place, verse_is_current, BibleAreaVerse, VerseSource,
};
use gloo_timers::callback::Interval;
use leptos::prelude::*;
use presenter_core::BibleSlideOutput;

const TICK_MS: u32 = 10_000;

/// Client state of the Bible area. `Copy` (signals only).
#[derive(Clone, Copy)]
pub struct BibleAreaModel {
    verse: RwSignal<Option<BibleAreaVerse>>,
    /// The client clock (ms), refreshed by the area's tick.
    now_ms: RwSignal<f64>,
    guard: StoredValue<FetchGuard>,
}

impl BibleAreaModel {
    pub fn new() -> Self {
        Self {
            verse: RwSignal::new(None),
            now_ms: RwSignal::new(js_sys::Date::now()),
            guard: StoredValue::new(FetchGuard::default()),
        }
    }

    fn offer(self, verse: BibleAreaVerse) {
        let now = js_sys::Date::now();
        self.now_ms.set(now);
        let takes = self
            .verse
            .with_untracked(|held| takes_place(held.as_ref(), verse.source, now));
        if takes {
            self.verse.set(Some(verse));
        }
    }

    /// A live `BibleSlide`: the verse on the wall now.
    pub fn apply_wall(self, output: BibleSlideOutput) {
        self.guard.update_value(FetchGuard::note_newer);
        if let Some(verse) = wall_verse(&output, js_sys::Date::now()) {
            self.offer(verse);
        }
    }

    /// A live `BibleCleared`: the verse stays, but no longer beats a
    /// detected reference.
    pub fn wall_cleared(self) {
        self.guard.update_value(FetchGuard::note_newer);
        self.verse.update(|held| {
            if let Some(verse) = held.as_mut().filter(|v| v.source == VerseSource::Wall) {
                verse.source = VerseSource::WallCleared;
            }
        });
    }

    /// THE SEAM for the detected reference (#852 C4 / lane T4): call it with
    /// the resolved reference label ("Rimanom 8:37 (SEB)") and its text in
    /// the wall's main translation. It shows unless a verse is on the wall.
    pub fn show_detected(self, reference: String, text: String) {
        self.offer(BibleAreaVerse {
            reference,
            text,
            source: VerseSource::Detected,
            shown_at_ms: js_sys::Date::now(),
        });
    }

    /// `GET /bible/active-slide` on load and after every (re)connect.
    pub fn resync(self) {
        let ticket = self
            .guard
            .try_update_value(FetchGuard::begin)
            .unwrap_or_default();
        leptos::task::spawn_local(async move {
            match api::bible::get_active_slide_output().await {
                Ok(Some(output)) => {
                    if self.guard.with_value(|guard| guard.accepts(ticket)) {
                        let now = js_sys::Date::now();
                        let at =
                            fetched_shown_at(output.triggered_at.timestamp_millis() as f64, now);
                        let same = self.verse.with_untracked(|held| {
                            held.as_ref().is_some_and(|v| {
                                v.source == VerseSource::Wall
                                    && v.reference == output.main_reference
                            })
                        });
                        if !same {
                            if let Some(verse) = wall_verse(&output, at) {
                                self.offer(verse);
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => leptos::logging::log!("interpreter: active slide read failed: {err}"),
            }
        });
    }

    /// The verse to show now, if any.
    fn current(self) -> Memo<Option<BibleAreaVerse>> {
        Memo::new(move |_| {
            let now = self.now_ms.get();
            self.verse
                .get()
                .filter(|verse| verse_is_current(verse, now))
        })
    }
}

impl Default for BibleAreaModel {
    fn default() -> Self {
        Self::new()
    }
}

fn wall_verse(output: &BibleSlideOutput, shown_at_ms: f64) -> Option<BibleAreaVerse> {
    let text = output.main_text.trim();
    (!text.is_empty()).then(|| BibleAreaVerse {
        reference: output.main_reference.trim().to_string(),
        text: text.to_string(),
        source: VerseSource::Wall,
        shown_at_ms,
    })
}

/// The area itself; renders only while a verse is current (spec §8.1).
#[component]
pub fn BibleArea(model: BibleAreaModel) -> impl IntoView {
    let tick = Interval::new(TICK_MS, move || {
        let _ = model.now_ms.try_set(js_sys::Date::now());
    });
    let tick = StoredValue::new_local(Some(tick));
    on_cleanup(move || {
        if let Some(tick) = tick.try_update_value(Option::take).flatten() {
            tick.cancel();
        }
    });
    let current = model.current();
    view! {
        <Show when=move || current.with(Option::is_some)>
            <section class="interpreter-bible" data-role="interpreter-bible"
                data-source=move || current.with(|v| v.as_ref().map(|v| v.source.as_str()))>
                <h2 class="interpreter-bible__title">"BIBLIA"</h2>
                <p class="interpreter-bible__reference" data-role="interpreter-bible-reference">
                    {move || current.with(|v| v.as_ref().map(|v| v.reference.clone()).unwrap_or_default())}
                </p>
                <p class="interpreter-bible__text" data-role="interpreter-bible-text"
                    style=move || current.with(|v| {
                        let chars = v.as_ref().map_or(0, |v| v.text.chars().count());
                        format!("--interpreter-bible-px: {}px", bible_text_px(chars))
                    })>
                    {move || current.with(|v| v.as_ref().map(|v| v.text.clone()).unwrap_or_default())}
                </p>
            </section>
        </Show>
    }
}
