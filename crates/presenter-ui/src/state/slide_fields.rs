//! The fields of the slide editor, as they stand on the page. Their texts are
//! saved when a field is left, before the list of the slides is built again,
//! and when the page is closed over them (`slide_saves.rs`).

use leptos::prelude::*;
use presenter_api::library::slides::SlideTexts;
use presenter_core::{Presentation, PresentationId, SlideId};
use wasm_bindgen::JsCast;

use super::operator::OperatorState;
use super::saves::page::look_after;
use super::slide_saves::{with_unsent, SlideAt, SlideSaves};
use super::AppContext;
use crate::utils::window::document;

/// Saves the texts of the slide as they are in its fields, all of them: a
/// field left before the others were saved takes nothing back.
pub fn save_fields(ctx: AppContext, op: OperatorState, song: PresentationId, slide: SlideId) {
    SlideSaves { ctx, op }.commit(SlideAt { song, slide }, texts_in_fields(slide));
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
        if let Some(at) = typed_in(ctx) {
            saves.hand_over(at, texts_in_fields(at.slide));
        }
    });
}

/// Before the list is built again: what is being typed is saved, and stands in
/// the new list although its save was not answered yet.
pub fn save_what_is_typed(ctx: AppContext, op: OperatorState) {
    if let Some(SlideAt { song, slide }) = typed_in(ctx) {
        save_fields(ctx, op, song, slide);
    }
}

/// Shows `song`, just read from the server, with the texts the server does not
/// have yet. What was typed meanwhile in the song on the page is saved first.
pub fn show_song(ctx: AppContext, op: OperatorState, song: Presentation) {
    save_what_is_typed(ctx, op);
    let song = with_unsent(ctx.slide_saves, song);
    ctx.selected_presentation.set(Some(song));
}

/// The slide of the song on the page whose field has the focus.
fn typed_in(ctx: AppContext) -> Option<SlideAt> {
    let slide = Typing::now()?.slide;
    let shown = ctx.selected_presentation;
    let song = shown.with_untracked(|song| song.as_ref().map(|song| song.id))?;
    Some(SlideAt { song, slide })
}

fn texts_in_fields(slide: SlideId) -> SlideTexts {
    let group = field_value(slide, "group").trim().to_owned();
    SlideTexts {
        main: field_value(slide, "main"),
        translation: field_value(slide, "translation"),
        stage: field_value(slide, "stage"),
        group: Some(group).filter(|name| !name.is_empty()),
    }
}

fn field_value(slide: SlideId, field: &str) -> String {
    let Some(element) = field_element(slide, field) else {
        return String::new();
    };
    match element.dyn_into::<web_sys::HtmlTextAreaElement>() {
        Ok(area) => area.value(),
        Err(other) => other
            .dyn_into::<web_sys::HtmlInputElement>()
            .map_or_else(|_| String::new(), |input| input.value()),
    }
}

fn field_element(slide: SlideId, field: &str) -> Option<web_sys::Element> {
    let selector = format!("[data-slide-id=\"{slide}\"] [data-field=\"{field}\"]");
    document().query_selector(&selector).ok().flatten()
}

/// A field of a slide that has the focus.
pub struct Typing {
    slide: SlideId,
    field: String,
}

impl Typing {
    /// Read from the page: `OperatorState::focused_slide_id` stays set after
    /// the field is left.
    pub fn now() -> Option<Self> {
        let active = document().active_element()?;
        let field = active.get_attribute("data-field")?;
        let card = active.closest("[data-slide-id]").ok().flatten()?;
        let slide = card.get_attribute("data-slide-id")?.parse().ok()?;
        Some(Self { slide, field })
    }

    /// The focus back in the field once the list is built again; a slide that
    /// is gone has nothing to focus.
    pub fn go_back(self) {
        gloo_timers::callback::Timeout::new(0, move || {
            let field = field_element(self.slide, &self.field);
            if let Some(field) = field.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = field.focus();
            }
        })
        .forget();
    }
}
