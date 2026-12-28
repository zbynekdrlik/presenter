//! The fields of the slide editor, as they stand on the page. Their texts are
//! saved when a field is left, before the list of the slides is built again,
//! and when the page is closed over them (`slide_saves.rs`).

use leptos::ev::FocusEvent;
use leptos::prelude::*;
use presenter_api::library::slides::SlideTexts;
use presenter_core::{Presentation, PresentationId, SlideId};
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::app_context::AppContext;
use super::operator::OperatorState;
use super::saves::page::look_after;
use super::slide_saves::{with_unsent, SlideAt, SlideSaves};
use crate::utils::window::document;

/// A field of the slide was left: saves the texts as they are in its fields,
/// all of them, so that a field left before the others were saved takes nothing
/// back.
///
/// They are read from the card of the field that was left. While the list is
/// built again another card may have the slide's id already and the texts of
/// the slide it showed before: Leptos writes `prop:value` a microtask later,
/// and the browser fires `blur` in between, as the focused card goes.
pub fn save_fields(ctx: AppContext, op: OperatorState, at: SlideAt, left: &FocusEvent) {
    let field = left.target().and_then(|target| target.dyn_into().ok());
    match field.as_ref().and_then(card_of) {
        Some(card) => SlideSaves { ctx, op }.commit(at, texts_in(&card)),
        None => leptos::logging::warn!("slides: a field that was left stands in no card"),
    }
}

/// Somebody types in a field of the slide.
pub fn typing(ctx: AppContext, op: OperatorState, song: PresentationId, slide: SlideId) {
    SlideSaves { ctx, op }.touched(SlideAt { song, slide });
}

/// The slides' texts go out also when the page is closed over them, and again
/// when the network is back.
pub fn look_after_the_texts(ctx: AppContext, op: OperatorState) {
    let saves = SlideSaves { ctx, op };
    look_after(saves, move || {
        if let Some((at, card)) = typed_in(ctx) {
            saves.hand_over(at, texts_in(&card));
        }
    });
}

/// Before the list is built again: what is being typed is saved, and stands in
/// the new list although its save was not answered yet.
pub fn save_what_is_typed(ctx: AppContext, op: OperatorState) {
    if let Some((at, card)) = typed_in(ctx) {
        SlideSaves { ctx, op }.commit(at, texts_in(&card));
    }
}

/// Shows `song`, just read from the server, with the texts the server does not
/// have yet. What was typed meanwhile in the song on the page is saved first.
pub fn show_song(ctx: AppContext, op: OperatorState, song: Presentation) {
    save_what_is_typed(ctx, op);
    let song = with_unsent(ctx.slide_saves, song);
    ctx.selected_presentation.set(Some(song));
}

/// The slide of the song on the page whose field has the focus, and its card.
fn typed_in(ctx: AppContext) -> Option<(SlideAt, Element)> {
    let Typing { slide, card, .. } = Typing::now()?;
    let shown = ctx.selected_presentation;
    let song = shown.with_untracked(|song| song.as_ref().map(|song| song.id))?;
    Some((SlideAt { song, slide }, card))
}

/// The card of a slide `field` stands in.
fn card_of(field: &Element) -> Option<Element> {
    field.closest("[data-slide-id]").ok().flatten()
}

fn texts_in(card: &Element) -> SlideTexts {
    let group = field_value(card, "group").trim().to_owned();
    SlideTexts {
        main: field_value(card, "main"),
        translation: field_value(card, "translation"),
        stage: field_value(card, "stage"),
        group: Some(group).filter(|name| !name.is_empty()),
    }
}

fn field_value(card: &Element, field: &str) -> String {
    let field = card.query_selector(&format!("[data-field=\"{field}\"]"));
    let Some(element) = field.ok().flatten() else {
        return String::new();
    };
    match element.dyn_into::<web_sys::HtmlTextAreaElement>() {
        Ok(area) => area.value(),
        Err(other) => other
            .dyn_into::<web_sys::HtmlInputElement>()
            .map_or_else(|_| String::new(), |input| input.value()),
    }
}

/// A field of a slide that has the focus.
pub struct Typing {
    slide: SlideId,
    card: Element,
    field: String,
}

impl Typing {
    /// Read from the page: `OperatorState::focused_slide_id` stays set after
    /// the field is left.
    pub fn now() -> Option<Self> {
        let active = document().active_element()?;
        let field = active.get_attribute("data-field")?;
        let card = card_of(&active)?;
        let slide = card.get_attribute("data-slide-id")?.parse().ok()?;
        Some(Self { slide, card, field })
    }

    /// The focus back in the field once the list is built again; a slide that
    /// is gone has nothing to focus.
    pub fn go_back(self) {
        gloo_timers::callback::Timeout::new(0, move || {
            let Self { slide, field, .. } = self;
            let selector = format!("[data-slide-id=\"{slide}\"] [data-field=\"{field}\"]");
            let field = document().query_selector(&selector).ok().flatten();
            if let Some(field) = field.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = field.focus();
            }
        })
        .forget();
    }
}
