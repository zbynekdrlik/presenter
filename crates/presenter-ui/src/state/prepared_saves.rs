//! The slides of the open prepared presentation and the texts somebody wrote on
//! them, on their way to the server. As with a song (`slide_saves.rs`) the page
//! has the texts as they were left: whatever is read from the server gets those
//! it does not have yet laid over ([`with_unsent`]). A slide goes to the wall by
//! its id, with the text the server has: one with a text on its way waits for it
//! ([`PreparedSaves::show`]).

use std::fmt;
use std::future::Future;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::{EditSlide, Prepared, PreparedRow, ReadPrepared, SlideText};
use presenter_api::bible::wall::{ShowPreparedSlide, TapAsk};
use presenter_core::{BiblePresentationId, BibleSlideId};

use super::app_context::AppContext;
use super::bible::BibleState;
use super::bible_console::{not_shown, SHOW_WITHIN_MS};
use super::newest::Newest;
use super::phone_over;
use super::save_note::{SaveNote, SaveStatus};
use super::saves::run::{self, Kept, Looked, SavesOf, LOOK_WITHIN_MS};
use super::saves::{End, Saves, Step};
use crate::api::call::{call_within, send};
use crate::api::ApiError;

const OVERTAKEN: &str = "Text slajdu medzitým zmenil niekto iný. Váš ostal v poli; uloží sa, \
                         keď v ňom niečo zmeníte.";
const DELETED: &str = "Slajd medzitým niekto zmazal, jeho text sa neuložil.";
const NOT_YET: &str = "Slajd sa nezobrazil: jeho text server ešte neuložil.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PreparedAt {
    pub presentation: BiblePresentationId,
    pub slide: BibleSlideId,
}

impl fmt::Display for PreparedAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} of the presentation {}",
            self.slide, self.presentation
        )
    }
}

/// The controller of these texts.
pub type Unsent = StoredValue<Saves<PreparedAt, SlideText>>;

/// Where the slides and their texts are kept.
#[derive(Clone, Copy)]
pub struct PreparedSaves {
    pub ctx: AppContext,
    pub bs: BibleState,
}

impl Kept for PreparedSaves {
    type Key = PreparedAt;
    type Text = SlideText;
    type Answer = BibleSlide;

    const WHAT: &'static str = "prepared slide";
    const MAY_GO_BESIDE: bool = true;

    fn saves(self) -> SavesOf<Self> {
        self.bs.prepared_saves
    }

    fn send(
        self,
        at: PreparedAt,
        text: SlideText,
    ) -> impl Future<Output = Result<BibleSlide, ApiError>> + 'static {
        send(EditSlide, (at.presentation, at.slide), text)
    }

    fn look(self, at: PreparedAt) -> Option<impl Future<Output = Looked<SlideText>> + 'static> {
        Some(async move {
            let read = call_within(ReadPrepared, at.presentation, (), LOOK_WITHIN_MS).await?;
            let is_sermon = read.sermon_date.is_some();
            let mut slides = read.slides.iter();
            let slide = slides.find(|slide| slide.id == at.slide);
            Ok(slide.map(|slide| written(text_of(slide), is_sermon)))
        })
    }

    fn changed(self, at: PreparedAt, step: &Step<SlideText>, error: Option<&ApiError>) {
        let is_refused = matches!(step.end, Some(End::Refused(_)));
        if step.is_overtaken {
            self.ctx.show_toast(OVERTAKEN, "error");
        } else if matches!(step.end, Some(End::Gone)) {
            self.ctx.show_toast(DELETED, "error");
        } else if let Some(error) = error.filter(|_| is_refused) {
            let text = error.user_text("Uloženie slajdu");
            self.ctx.show_toast(&text, "error");
        }
        self.note(at, step.end.as_ref());
        if step.end.is_some() {
            // A sermon may have made more slides of it, and has new references;
            // of a refused text the server has the one from before.
            let answers = self.bs.active_slides_answers;
            let _ = answers.try_update_untracked(Newest::outdate);
            self.read_again(at.presentation);
        }
        let is_stored = matches!(step.end, Some(End::Stored(_)));
        let has_failed = step.waits_after_failure || step.is_overtaken;
        if self.waits_for(at) && (has_failed || step.end.is_some()) {
            self.stop_waiting();
            if is_stored {
                leptos::logging::log!("prepared slide {at}: stored; shown now");
                self.show_now(at);
            } else {
                self.ctx.show_toast(NOT_YET, "error");
            }
        }
    }
}

/// The slides of the open presentation.
impl PreparedSaves {
    pub fn is_open(self, id: BiblePresentationId) -> bool {
        self.bs.active_presentation_id.try_get_untracked().flatten() == Some(id)
    }

    /// The number of a question about the slides that is sent now.
    pub fn ask(self) -> u64 {
        let answers = self.bs.active_slides_answers;
        answers.try_update_untracked(Newest::ask).unwrap_or(0)
    }

    /// Show the answer to question `number`, unless a newer one is shown.
    pub fn take(self, number: u64, answer: Prepared) {
        let answers = self.bs.active_slides_answers;
        let newest = answers.try_update_untracked(|answers| answers.is_newest(number));
        let id = answer.id;
        if !self.is_open(id) || newest != Some(true) {
            return;
        }
        let slides = self.saves().with_value(|saves| with_unsent(saves, answer));
        self.bs.active_slides_failed.set(None);
        self.bs.active_presentation_slides.set(slides);
        phone_over::prepared_shown(self.ctx, id);
    }

    /// Another presentation is open, or none: what stands in a field is stored,
    /// and the cards of the one before are not shown under the new name.
    pub fn leave(self) {
        self.save_what_is_typed();
        self.ctx.prepared_shown.set(None);
        self.bs.active_slides_failed.set(None);
        self.bs.active_presentation_slides.set(Vec::new());
    }

    /// Read `id`, if it is open. A failure is told only while the page has
    /// nothing of it: what is shown stays.
    pub fn read_again(self, id: BiblePresentationId) {
        if !self.is_open(id) {
            return;
        }
        let number = self.ask();
        self.bs.active_slides_failed.set(None);
        leptos::task::spawn_local(async move {
            match call_within(ReadPrepared, id, (), LOOK_WITHIN_MS).await {
                Ok(answer) => self.take(number, answer),
                Err(error) => {
                    let has_none = self.ctx.prepared_shown.try_get_untracked() == Some(None);
                    if self.is_open(id) && has_none {
                        let failed = self.bs.active_slides_failed;
                        failed.set(Some(error.to_string()));
                    }
                }
            }
        });
    }
}

/// The texts written on them.
impl PreparedSaves {
    /// Of a sermon's slide only the main text is written.
    pub fn is_sermon(self, id: BiblePresentationId) -> bool {
        let is_it = |all: RwSignal<Vec<PreparedRow>>| {
            all.with(|all| {
                let mut all = all.iter();
                all.any(|row| row.id == id && row.sermon_date.is_some())
            })
        };
        is_it(self.bs.presentations) || is_it(self.bs.archived_presentations)
    }

    /// Somebody types; `text` is what stands in the fields of the slide now.
    pub fn typed(self, at: PreparedAt, text: SlideText) {
        self.bs.prepared_typed.set_value(Some((at, text)));
        run::touched(self, at);
    }

    /// Somebody left a field of the slide. Nothing is sent when nothing changed,
    /// unless it is not stored: then it goes again now.
    pub fn commit(self, at: PreparedAt, text: SlideText) {
        self.bs.prepared_typed.set_value(None);
        let text = written(text, untrack(|| self.is_sermon(at.presentation)));
        match self.write(at, &text) {
            Some(shown) => run::commit(self, at, text, Some(shown)),
            // Put back as it was: a refused text before it is no news any more.
            None => self.forget_note(at),
        }
    }

    /// Before the cards go away.
    fn save_what_is_typed(self) {
        let typed = self.bs.prepared_typed.try_update_value(Option::take);
        if let Some((at, text)) = typed.flatten() {
            self.commit(at, text);
        }
    }

    /// The page is being hidden or closed over a field somebody writes in.
    pub fn hand_over(self) {
        let Some((at, text)) = self.bs.prepared_typed.try_get_value().flatten() else {
            return;
        };
        let text = written(text, untrack(|| self.is_sermon(at.presentation)));
        if let Some(shown) = self.write(at, &text) {
            run::hand_over(self, at, text, Some(shown));
        }
    }

    /// The slide was deleted here: its text has nowhere to go.
    pub fn forget(self, at: PreparedAt) {
        self.saves().update_value(|saves| saves.forget(at));
        self.forget_note(at);
        if self.waits_for(at) {
            self.stop_waiting();
        }
    }

    /// The slide on the page has `text` from now on. Answers with what it had;
    /// `None` when there is nothing to store.
    fn write(self, at: PreparedAt, text: &SlideText) -> Option<SlideText> {
        if self.ctx.prepared_shown.get_untracked() != Some(at.presentation) {
            return None;
        }
        let is_sermon = untrack(|| self.is_sermon(at.presentation));
        let slides = self.bs.active_presentation_slides;
        let shown = slides.with_untracked(|slides| {
            let slide = slides.iter().find(|slide| slide.id == at.slide)?;
            Some(written(text_of(slide), is_sermon))
        });
        let is_unsent = self.saves().with_value(|saves| saves.is_busy(at));
        let shown = shown.filter(|shown| is_unsent || shown != text)?;
        slides.update(|slides| {
            if let Some(slide) = slides.iter_mut().find(|slide| slide.id == at.slide) {
                lay_over(slide, text, is_sermon);
            }
        });
        Some(shown)
    }

    fn note(self, at: PreparedAt, end: Option<&End<SlideText>>) {
        let new = |status| SaveNote::new(self.bs.prepared_notes, at.slide, status);
        match end {
            Some(End::Stored(_)) => {
                leptos::task::spawn_local(new(SaveStatus::Saving).saved());
            }
            Some(_) => {
                new(SaveStatus::Failed);
            }
            None => {
                let failures = self.saves().with_value(|saves| saves.failures(at));
                new(if failures == 0 {
                    SaveStatus::Saving
                } else {
                    SaveStatus::Failed
                });
            }
        }
    }

    fn forget_note(self, at: PreparedAt) {
        let notes = self.bs.prepared_notes;
        notes.maybe_update(|notes| notes.remove(&at.slide).is_some());
    }

    /// The text in the field was not taken: the card's own does not replace it.
    pub fn has_failed(self, slide: BibleSlideId) -> bool {
        let notes = self.bs.prepared_notes;
        notes.with_untracked(|notes| {
            let status = notes.get(&slide).map(|(status, _)| *status);
            status == Some(SaveStatus::Failed)
        })
    }
}

/// Their way to the wall.
impl PreparedSaves {
    /// A tap on the slide. The latest tap wins: one that waits is dropped.
    pub fn show(self, at: PreparedAt) {
        self.stop_waiting();
        if !self.saves().with_value(|saves| saves.is_busy(at)) {
            self.show_now(at);
            return;
        }
        leptos::logging::log!("prepared slide {at}: goes to the wall once its text is stored");
        self.bs.prepared_waits.set(Some(at));
        // Later nobody expects the wall to change any more.
        let give_up = move || {
            self.stop_waiting();
            self.ctx.show_toast(NOT_YET, "error");
        };
        let until = Timeout::new(SHOW_WITHIN_MS, give_up);
        self.bs.prepared_waits_until.set_value(Some(until));
        run::go(self, at);
    }

    /// The slide is on its way to the wall, or waits for its text (tracked).
    pub fn is_on_its_way(self, at: PreparedAt) -> bool {
        self.bs.prepared_showing.get() == Some(at) || self.bs.prepared_waits.get() == Some(at)
    }

    fn waits_for(self, at: PreparedAt) -> bool {
        self.bs.prepared_waits.try_get_untracked().flatten() == Some(at)
    }

    fn stop_waiting(self) {
        self.bs
            .prepared_waits
            .maybe_update(|at| at.take().is_some());
        // Dropped, the timer does not end the next waiting.
        self.bs.prepared_waits_until.set_value(None);
    }

    fn show_now(self, at: PreparedAt) {
        let showing = self.bs.prepared_showing;
        if showing.get_untracked() == Some(at) {
            return;
        }
        showing.set(Some(at));
        leptos::task::spawn_local(async move {
            let ids = (at.presentation, at.slide);
            let ask = TapAsk::default();
            let answer = call_within(ShowPreparedSlide, ids, ask, SHOW_WITHIN_MS).await;
            let _ = showing.try_maybe_update(|now| {
                let is_it = *now == Some(at);
                if is_it {
                    *now = None;
                }
                (is_it, ())
            });
            // What is on the wall the card says itself.
            if let Err(error) = answer {
                self.ctx.show_toast(&not_shown(&error), "error");
            }
        });
    }
}

pub fn text_of(slide: &BibleSlide) -> SlideText {
    SlideText {
        bible_main: slide.bible_main.clone(),
        bible_translation: slide.bible_translation.clone(),
        bible_main_reference: slide.bible_main_reference.clone(),
        bible_translation_reference: slide.bible_translation_reference.clone(),
    }
}

/// What somebody can write of `text`: of a sermon's slide only the main one, the
/// others are computed from it.
pub fn written(text: SlideText, is_sermon: bool) -> SlideText {
    if !is_sermon {
        return text;
    }
    SlideText {
        bible_main: text.bible_main,
        ..SlideText::default()
    }
}

/// The slides as the server has them, with the texts it does not have yet.
pub fn with_unsent(unsent: &Saves<PreparedAt, SlideText>, read: Prepared) -> Vec<BibleSlide> {
    let is_sermon = read.sermon_date.is_some();
    let mut slides = read.slides;
    for slide in &mut slides {
        let at = PreparedAt {
            presentation: read.id,
            slide: slide.id,
        };
        if let Some(text) = unsent.newest(at) {
            lay_over(slide, text, is_sermon);
        }
    }
    slides
}

/// A text longer than a slide takes stays only in its field; the server refuses
/// it.
pub fn lay_over(slide: &mut BibleSlide, text: &SlideText, is_sermon: bool) {
    let fits = |text: &str| presenter_core::SlideText::new(text).is_ok();
    if !fits(&text.bible_main) || !fits(&text.bible_translation) {
        return;
    }
    slide.bible_main.clone_from(&text.bible_main);
    if is_sermon {
        return;
    }
    slide.bible_translation.clone_from(&text.bible_translation);
    slide
        .bible_main_reference
        .clone_from(&text.bible_main_reference);
    slide
        .bible_translation_reference
        .clone_from(&text.bible_translation_reference);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide(main: &str) -> BibleSlide {
        BibleSlide {
            id: BibleSlideId::new(),
            order: 0,
            bible_main: main.to_owned(),
            bible_translation: "preklad".to_owned(),
            metadata: None,
            bible_main_reference: "Test 1 (SEB)".to_owned(),
            bible_translation_reference: "Test 1 (KJV)".to_owned(),
        }
    }

    fn read(sermon: bool) -> Prepared {
        Prepared {
            id: BiblePresentationId::new(),
            name: "Pripravená".to_owned(),
            slides: vec![slide("a"), slide("b")],
            sermon_date: sermon.then(chrono::NaiveDate::default),
        }
    }

    /// What is shown once `text` was written on the second slide.
    fn shown(read: &Prepared, text: SlideText) -> Vec<BibleSlide> {
        let at = PreparedAt {
            presentation: read.id,
            slide: read.slides[1].id,
        };
        let mut unsent = Saves::default();
        let stored = text_of(&read.slides[1]);
        unsent.commit(at, text, Some(stored));
        with_unsent(&unsent, read.clone())
    }

    #[test]
    fn slides_that_were_read_have_the_texts_the_server_does_not_have() {
        let read = read(false);
        let text = SlideText {
            bible_main: "b, prepísané".to_owned(),
            ..SlideText::default()
        };
        let slides = shown(&read, text.clone());
        assert_eq!(slides[0], read.slides[0]);
        assert_eq!(text_of(&slides[1]), text);
    }

    #[test]
    fn of_a_sermon_only_the_main_text_is_written() {
        let read = read(true);
        let text = SlideText {
            bible_main: "b, prepísané".to_owned(),
            ..text_of(&read.slides[1])
        };
        let slides = shown(&read, written(text.clone(), true));
        assert_eq!(text_of(&slides[1]), text, "the computed ones stay");
    }

    #[test]
    fn a_text_too_long_for_a_slide_is_not_shown_as_the_slides_own() {
        let read = read(false);
        let text = SlideText {
            bible_main: "a".repeat(5_000),
            ..SlideText::default()
        };
        assert_eq!(shown(&read, text), read.slides);
    }
}
