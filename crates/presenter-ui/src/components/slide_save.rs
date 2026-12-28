//! What the slide editor writes: the texts of one slide, saved when its field
//! loses the focus or the page is closed over it (`state/slide_saves.rs`), and a
//! change of the number or order of the slides, which the server answers with
//! all of them.
//!
//! Answers can come in another order than the changes were made.
//! `OperatorState::slide_edit_seq` rises with every change as it is sent; an
//! answer older than the newest change is not taken over as it is (#515, #552).

use std::collections::HashMap;
use std::future::Future;

use leptos::prelude::*;
use presenter_api::library::slides::SlideTexts;
use presenter_api::library::songs::ReadSong;
use presenter_core::{PresentationId, Slide, SlideId};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::api::ApiError;
use crate::state::operator::OperatorState;
use crate::state::saves::page::look_after;
use crate::state::slide_saves::{with_unsent, SlideAt, SlideSaves};
use crate::state::AppContext;

/// Saves the texts of the slide as they are in its fields, all of them: a
/// field left before the others were saved takes nothing back.
pub(super) fn save_fields(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    slide: SlideId,
) {
    SlideSaves { ctx, op }.commit(SlideAt { song, slide }, texts_in_fields(slide));
}

/// The slides' texts go out also when the page is closed over them, and again
/// when the network is back.
pub(crate) fn look_after_the_texts(ctx: AppContext, op: OperatorState) {
    look_after(SlideSaves { ctx, op }, move || save_what_is_typed(ctx, op));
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
    let document = crate::utils::window::document();
    document.query_selector(&selector).ok().flatten()
}

/// A field of a slide that has the focus.
struct Typing {
    slide: SlideId,
    field: String,
}

impl Typing {
    /// Read from the page: `OperatorState::focused_slide_id` stays set after
    /// the field is left.
    fn now() -> Option<Self> {
        let active = crate::utils::window::document().active_element()?;
        let field = active.get_attribute("data-field")?;
        let card = active.closest("[data-slide-id]").ok().flatten()?;
        let slide = card.get_attribute("data-slide-id")?.parse().ok()?;
        Some(Self { slide, field })
    }

    /// The focus back in the field once the list is built again; a slide that
    /// is gone has nothing to focus.
    fn go_back(self) {
        gloo_timers::callback::Timeout::new(0, move || {
            let field = field_element(self.slide, &self.field);
            if let Some(field) = field.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = field.focus();
            }
        })
        .forget();
    }
}

/// Before the list is built again, or the page goes: what is being typed is
/// saved, and stands in the new list although its save was not answered yet.
pub(super) fn save_what_is_typed(ctx: AppContext, op: OperatorState) {
    let song = ctx
        .selected_presentation
        .with_untracked(|song| song.as_ref().map(|song| song.id));
    if let (Some(song), Some(typing)) = (song, Typing::now()) {
        save_fields(ctx, op, song, typing.slide);
    }
}

/// `song` is the one the slide list shows.
pub(super) fn is_shown(ctx: AppContext, song: PresentationId) -> bool {
    let shown = ctx.selected_presentation;
    shown.with_untracked(|shown| shown.as_ref().is_some_and(|shown| shown.id == song))
}

/// Sends a change of the number or order of the slides and shows its answer.
/// `Err` holds what the server said.
pub(super) async fn change_slides(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    change: impl Future<Output = Result<Vec<Slide>, ApiError>>,
) -> Result<(), ApiError> {
    op.slide_edit_seq.update(|seq| *seq += 1);
    let sent_at = op.slide_edit_seq.get_untracked();
    let slides = change.await?;
    // Another song may be open by now; these slides are not its (#558, #853).
    if !is_shown(ctx, song) {
        return Ok(());
    }
    save_what_is_typed(ctx, op);
    let typing = Typing::now();
    if op.slide_edit_seq.get_untracked() == sent_at {
        show_slides(ctx, slides);
    } else {
        show_older_answer(ctx, op, song, slides).await;
    }
    if let Some(typing) = typing {
        typing.go_back();
    }
    Ok(())
}

fn show_slides(ctx: AppContext, slides: Vec<Slide>) {
    ctx.selected_presentation.update(|shown| {
        if let Some(mut song) = shown.take() {
            song.slides = slides;
            *shown = Some(with_unsent(ctx.slide_saves, song));
        }
    });
}

/// An answer from before the newest change (#556). The same slides: only their
/// order is taken over, their texts here are newer. Other slides: the song is
/// read again, after what is being saved is saved.
async fn show_older_answer(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    answered: Vec<Slide>,
) {
    let shown = ctx.selected_presentation.with_untracked(|shown| {
        let slides = shown.as_ref().map(|shown| shown.slides.clone());
        slides.unwrap_or_default()
    });
    match in_order_of(shown, &answered) {
        Some(slides) => show_slides(ctx, slides),
        None => {
            read_again(ctx, op, song).await;
        }
    }
}

/// The open song as the server has it now, unless something was changed
/// meanwhile or another song was opened. Answers whether it is shown.
pub(super) async fn read_again(ctx: AppContext, op: OperatorState, song: PresentationId) -> bool {
    // A read made at once could be answered from before a save (#515).
    if !(SlideSaves { ctx, op }).no_save_on_its_way(3_000).await {
        return false;
    }
    let read_at = op.slide_edit_seq.get_untracked();
    let Ok(read) = call(ReadSong, song, ()).await else {
        return false;
    };
    let newest = is_shown(ctx, song) && op.slide_edit_seq.get_untracked() == read_at;
    if newest {
        let song = with_unsent(ctx.slide_saves, read.presentation);
        ctx.selected_presentation.set(Some(song));
    }
    newest
}

/// `slides` in the order of `answered`; `None` when the two are not the same
/// slides.
fn in_order_of(slides: Vec<Slide>, answered: &[Slide]) -> Option<Vec<Slide>> {
    if slides.len() != answered.len() {
        return None;
    }
    let mut by_id: HashMap<SlideId, Slide> = slides.into_iter().map(|s| (s.id, s)).collect();
    answered.iter().map(|s| by_id.remove(&s.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{SlideContent, SlideText};

    fn slide(main: &str) -> Slide {
        let empty = || SlideText::new("").unwrap();
        let main = SlideText::new(main).unwrap();
        Slide::new(0, SlideContent::new(main, empty(), empty(), None))
    }

    #[test]
    fn an_older_answer_gives_the_order_and_the_texts_stay() {
        let (a, b) = (slide("a, práve prepísané"), slide("b"));
        let answered = [b.clone(), slide("a").with_id(a.id)];
        let shown = in_order_of(vec![a.clone(), b.clone()], &answered).unwrap();
        assert_eq!(shown, [b, a]);
    }

    #[test]
    fn an_older_answer_with_other_slides_is_not_taken_over() {
        let (a, b) = (slide("a"), slide("b"));
        let added = [a.clone(), b.clone(), slide("c")];
        assert_eq!(in_order_of(vec![a.clone(), b.clone()], &added), None);
        assert_eq!(in_order_of(vec![a.clone(), b], &[a, slide("c")]), None);
    }
}
