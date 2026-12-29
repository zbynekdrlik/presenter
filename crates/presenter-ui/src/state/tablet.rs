use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::PreparedRow;
use presenter_core::{BibleBroadcast, BiblePresentationId, BibleSlideId, TimersOverview};
use std::collections::HashMap;
use wasm_bindgen::{JsCast, UnwrapThrowExt};

use crate::state::session;
use crate::state::tap_shield::TapShield;
use crate::state::wall_tap::TapAction;

/// Where the name of the open presentation is, while none is.
pub const NOTHING_OPEN: &str = "Vyber prezentáciu";

const DEFAULT_SCALE: u32 = 100;
const SCALE_KEY: &str = "tablet-scale";

/// How the reading of something ended that is empty on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Underway,
    Done,
    /// The page asks again every 10 s.
    Failed,
}

/// The slide that a tap of this page put on the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnSlide {
    pub id: BibleSlideId,
    /// It took the verse away (#1150). Kept here, because the slide need not be
    /// among the open ones any more.
    pub is_empty: bool,
}

#[derive(Clone)]
pub struct TabletContext {
    pub presentations: RwSignal<Vec<PreparedRow>>,
    pub list_read: RwSignal<Reading>,
    pub current_presentation_id: RwSignal<Option<BiblePresentationId>>,
    pub current_presentation_name: RwSignal<String>,
    pub slides: RwSignal<Vec<BibleSlide>>,
    pub slides_read: RwSignal<Reading>,
    pub slides_cache: RwSignal<HashMap<BiblePresentationId, Vec<BibleSlide>>>,
    pub active_broadcast: RwSignal<Option<BibleBroadcast>>,
    pub sidebar_open: RwSignal<bool>,
    pub text_scale: RwSignal<u32>,
    pub toast_message: RwSignal<Option<String>>,
    pub toast_variant: RwSignal<String>,
    pub toast_timer_handle: RwSignal<Option<i32>>,
    /// What is on the wall when a tap of this page put it there. It knows more
    /// than `active_broadcast`: it is told also without a line, and it is one
    /// slide, not every slide with the same place.
    pub own_slide: RwSignal<Option<OwnSlide>>,
    /// #1009: tapped, not confirmed yet. Never a sign of what is on the wall.
    pub pending_tap: RwSignal<Option<TapAction>>,
    /// #1009: the last tap when it failed; kept until the next tap.
    pub failed_tap: RwSignal<Option<TapAction>>,
    /// Without a line to the server for so long that it is no short outage.
    pub is_cut_off: RwSignal<bool>,
    pub timers: RwSignal<Option<TimersOverview>>,
    /// Up for a moment when the list or "Viac" went away under a finger: the
    /// second tap of a double one would send the verse that lies there.
    pub shield: TapShield,
}

impl Default for TabletContext {
    fn default() -> Self {
        Self::new()
    }
}

impl TabletContext {
    pub fn new() -> Self {
        let saved_scale = session::get_persistent(SCALE_KEY)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| (50..=200).contains(&v))
            .unwrap_or(DEFAULT_SCALE);

        Self {
            presentations: RwSignal::new(Vec::new()),
            list_read: RwSignal::new(Reading::Underway),
            current_presentation_id: RwSignal::new(None),
            current_presentation_name: RwSignal::new(NOTHING_OPEN.to_string()),
            slides: RwSignal::new(Vec::new()),
            slides_read: RwSignal::new(Reading::Underway),
            slides_cache: RwSignal::new(HashMap::new()),
            active_broadcast: RwSignal::new(None),
            own_slide: RwSignal::new(None),
            pending_tap: RwSignal::new(None),
            failed_tap: RwSignal::new(None),
            sidebar_open: RwSignal::new(true),
            text_scale: RwSignal::new(saved_scale),
            toast_message: RwSignal::new(None),
            toast_variant: RwSignal::new("info".to_string()),
            toast_timer_handle: RwSignal::new(None),
            is_cut_off: RwSignal::new(false),
            timers: RwSignal::new(None),
            shield: TapShield::default(),
        }
    }

    /// Whether this slide is the one on the wall.
    pub fn is_on_wall(&self, id: BibleSlideId) -> bool {
        self.own_slide.get().map_or_else(
            || {
                self.active_broadcast.with(|on_wall| {
                    self.slides.with(|slides| {
                        slides
                            .iter()
                            .any(|slide| slide.id == id && shows(slide, on_wall.as_ref()))
                    })
                })
            },
            |own| own.id == id,
        )
    }

    /// Whether there is a verse on the wall, so something to take away.
    pub fn is_verse_on_wall(&self) -> bool {
        self.own_slide.get().map_or_else(
            || self.active_broadcast.with(Option::is_some),
            |own| !own.is_empty,
        )
    }

    /// Opens a presentation; its slides are still to be read.
    pub fn open(&self, id: BiblePresentationId, name: String) {
        self.slides_read.set(Reading::Underway);
        self.current_presentation_id.set(Some(id));
        self.current_presentation_name.set(name);
    }

    /// Show a message until [`Self::hide_toast`] or the next one (#1009).
    pub fn show_lasting_toast(&self, msg: &str, variant: &str) {
        self.hide_toast();
        self.toast_variant.set(variant.to_string());
        self.toast_message.set(Some(msg.to_string()));
    }

    pub fn hide_toast(&self) {
        if let Some(handle) = self.toast_timer_handle.get_untracked() {
            let window = web_sys::window().expect_throw("no window");
            window.clear_timeout_with_handle(handle);
            self.toast_timer_handle.set(None);
        }
        self.toast_message.set(None);
    }

    /// Show a message for 2.5 s.
    pub fn show_toast(&self, msg: &str, variant: &str) {
        self.show_lasting_toast(msg, variant);

        let toast = self.toast_message;
        let timer_handle_sig = self.toast_timer_handle;
        let closure = wasm_bindgen::closure::Closure::once_into_js(move || {
            toast.set(None);
            timer_handle_sig.set(None);
        });
        let window = web_sys::window().expect_throw("no window");
        if let Ok(handle) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            closure.as_ref().unchecked_ref(),
            2_500,
        ) {
            self.toast_timer_handle.set(Some(handle));
        }
    }

    pub fn persist_scale(&self) {
        let scale = self.text_scale.get_untracked();
        session::set_persistent(SCALE_KEY, &scale.to_string());
    }
}

/// The verses of the slide are the ones on the wall.
fn shows(slide: &BibleSlide, on_wall: Option<&BibleBroadcast>) -> bool {
    let place = slide.metadata.as_ref().and_then(|m| m.bible.as_ref());
    let (Some(place), Some(BibleBroadcast { passage, .. })) = (place, on_wall) else {
        return false;
    };
    let shown = &passage.reference;
    place.translation_code == passage.translation.code.as_str()
        && place.book == shown.book
        && place.chapter == shown.chapter
        && place.verse_span() == Some((shown.verse_start, shown.verse_end))
}
