//! What the slide editor writes: the texts of one slide, saved when its field
//! loses the focus, with the note "Ukladám… / Uložené ✓ / Uloženie zlyhalo" on
//! the slide (#313), and a change of the number or order of the slides, which
//! the server answers with all of them.
//!
//! Answers can come in another order than the changes were made.
//! `OperatorState::slide_edit_seq` rises with every change as it is sent; an
//! answer older than the newest change is not taken over as it is (#515, #552).

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::library::slides::{EditSlide, SlideTexts};
use presenter_api::library::songs::ReadSong;
use presenter_core::{
    Presentation, PresentationId, Slide, SlideContent, SlideGroup, SlideId, SlideText,
};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::api::ApiError;
use crate::state::operator::{await_saves_quiescent, OperatorState, SaveStatus};
use crate::state::AppContext;

/// Every save has its own number: a note fades only while it is still the note
/// of that save.
static SAVES: AtomicU64 = AtomicU64::new(0);

/// How long "Uložené ✓" stays.
const SAVED_SHOWN_MS: u32 = 2_000;

/// The note on a slide while something of it is being saved.
#[derive(Clone, Copy)]
pub(super) struct SaveNote {
    op: OperatorState,
    slide: SlideId,
    save: u64,
}

impl SaveNote {
    pub(super) fn saving(op: OperatorState, slide: SlideId) -> Self {
        let save = SAVES.fetch_add(1, Ordering::Relaxed) + 1;
        let note = Self { op, slide, save };
        note.shows(SaveStatus::Saving);
        note
    }

    fn shows(self, status: SaveStatus) {
        self.op.save_status.update(|notes| {
            notes.insert(self.slide, (status, self.save));
        });
    }

    pub(super) async fn saved(self) {
        self.shows(SaveStatus::Saved);
        TimeoutFuture::new(SAVED_SHOWN_MS).await;
        self.op.save_status.update(|notes| {
            if notes.get(&self.slide).map(|(_, save)| *save) == Some(self.save) {
                notes.remove(&self.slide);
            }
        });
    }

    /// Stays until the next save of the slide.
    pub(super) fn failed(self) {
        self.shows(SaveStatus::Failed);
    }
}

/// Saves the texts of the slide as they are in its fields, all of them: a
/// field left before the others were saved takes nothing back. Nothing is sent
/// when nothing changed, unless the last save of the slide failed.
pub(super) fn save_fields(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    slide: SlideId,
) {
    let texts = texts_in_fields(slide);
    let unchanged = ctx.selected_presentation.with_untracked(|shown| {
        let shown = shown.as_ref()?.slides.iter().find(|s| s.id == slide)?;
        Some(holds(&shown.content, &texts))
    });
    let failed = op.save_status.with_untracked(|notes| {
        let status = notes.get(&slide).map(|(status, _)| *status);
        status == Some(SaveStatus::Failed)
    });
    if unchanged == Some(true) && !failed {
        return;
    }

    // Raised now, not when the answer comes: a read of the song that is under
    // way is older than this text whichever of the two ends first (#515).
    op.slide_edit_seq.update(|seq| *seq += 1);
    let note = SaveNote::saving(op, slide);
    leptos::task::spawn_local(async move {
        if call(EditSlide, (song, slide), texts.clone()).await.is_err() {
            note.failed();
            return;
        }
        take_over(ctx.selected_presentation, slide, &texts);
        // The badges and the hints of the later slides follow the group; the
        // list itself is not built again for a saved text (#556).
        op.groups_version.update(|version| *version += 1);
        note.saved().await;
    });
}

fn texts_in_fields(slide: SlideId) -> SlideTexts {
    let group = field_value(slide, "group").trim().to_owned();
    SlideTexts {
        main: field_value(slide, "main"),
        translation: field_value(slide, "translation"),
        stage: field_value(slide, "stage"),
        group: Some(group).filter(|name| !name.is_empty()),
        metadata: None,
    }
}

fn holds(content: &SlideContent, texts: &SlideTexts) -> bool {
    content.main.value() == texts.main
        && content.translation.value() == texts.translation
        && content.stage.value() == texts.stage
        && content.group.as_ref().map(|group| group.name()) == texts.group.as_deref()
}

/// The saved texts in the song as the page has it, without telling it: a slide
/// list built again would throw away what is being typed (#515).
fn take_over(shown: RwSignal<Option<Presentation>>, slide: SlideId, texts: &SlideTexts) {
    // The server has already taken texts of this length.
    let (Ok(main), Ok(translation), Ok(stage)) = (
        SlideText::new(&texts.main),
        SlideText::new(&texts.translation),
        SlideText::new(&texts.stage),
    ) else {
        return;
    };
    let group = texts.group.as_deref().map(SlideGroup::new);
    shown.update_untracked(|shown| {
        let slides = shown.iter_mut().flat_map(|song| &mut song.slides);
        if let Some(shown) = slides.into_iter().find(|s| s.id == slide) {
            shown.content = SlideContent::new(main, translation, stage, group);
        }
    });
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

/// Before the list is built again: what is being typed is saved, and stands in
/// the new list although its save was not answered yet.
pub(super) fn save_what_is_typed(ctx: AppContext, op: OperatorState, song: PresentationId) {
    if let Some(typing) = Typing::now() {
        save_fields(ctx, op, song, typing.slide);
        let texts = texts_in_fields(typing.slide);
        take_over(ctx.selected_presentation, typing.slide, &texts);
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
    save_what_is_typed(ctx, op, song);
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
        if let Some(shown) = shown {
            shown.slides = slides;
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
    if !await_saves_quiescent(op.save_status, 3_000).await {
        return false;
    }
    let read_at = op.slide_edit_seq.get_untracked();
    let Ok(read) = call(ReadSong, song, ()).await else {
        return false;
    };
    let newest = is_shown(ctx, song) && op.slide_edit_seq.get_untracked() == read_at;
    if newest {
        ctx.selected_presentation.set(Some(read.presentation));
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

    #[test]
    fn a_group_that_was_emptied_is_a_change() {
        let mut texts = SlideTexts {
            main: "a".to_owned(),
            ..SlideTexts::default()
        };
        let mut content = slide("a").content;
        assert!(holds(&content, &texts));
        content.group = Some(SlideGroup::new("Verse 1"));
        assert!(!holds(&content, &texts));
        texts.group = Some("Verse 1".to_owned());
        assert!(holds(&content, &texts));
    }
}
