//! The texts of the songs' slides on their way to the server, and the note
//! "Ukladám… / Uložené ✓ / Uloženie zlyhalo" on a slide (#313).
//!
//! The open song has the texts as somebody left them, also while the server
//! does not have them yet: whatever is read from the server gets them laid over
//! ([`with_unsent`]). So a text that could not be saved is there when its song
//! is opened again.

use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::library::slides::{EditSlide, SlideTexts};
use presenter_core::{
    Presentation, PresentationId, Slide, SlideContent, SlideGroup, SlideId, SlideText,
};

use super::operator::{OperatorState, SaveStatus};
use super::saves::run::{self, Kept, SavesOf};
use super::saves::{End, SaveOutcome, Saves, Sending, Step};
use super::AppContext;
use crate::api::call::send;
use crate::api::ApiError;

/// Every save has its own number: a note fades only while it is still the note
/// of that save.
static NOTES: AtomicU64 = AtomicU64::new(0);

/// How long "Uložené ✓" stays.
const SAVED_SHOWN_MS: u32 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlideAt {
    pub song: PresentationId,
    pub slide: SlideId,
}

impl fmt::Display for SlideAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of the song {}", self.slide, self.song)
    }
}

/// The controller of the slides' texts.
pub type Unsent = StoredValue<Saves<SlideAt, SlideTexts>>;

/// Where the texts of the slides are kept.
#[derive(Clone, Copy)]
pub struct SlideSaves {
    pub ctx: AppContext,
    pub op: OperatorState,
}

impl Kept for SlideSaves {
    type Key = SlideAt;
    type Text = SlideTexts;
    type Answer = Slide;

    const WHAT: &'static str = "slide";
    const MAY_GO_BESIDE: bool = true;

    fn saves(self) -> SavesOf<Self> {
        self.ctx.slide_saves
    }

    fn send(
        self,
        at: SlideAt,
        texts: SlideTexts,
    ) -> impl Future<Output = Result<Slide, ApiError>> + 'static {
        // Raised now, not when the answer comes: a read of the song that is
        // under way is older than this text whichever of the two ends first
        // (#515).
        self.op.slide_edit_seq.update(|seq| *seq += 1);
        send(EditSlide, (at.song, at.slide), texts)
    }

    fn taken(self, at: SlideAt, sent: Sending<SlideTexts>, _: Slide) -> Option<Step<SlideTexts>> {
        let saves = self.saves();
        let finish = |saves: &mut Saves<SlideAt, SlideTexts>| {
            saves.finish(at, sent.token, SaveOutcome::Saved, true)
        };
        saves.try_update_value(finish).flatten()
    }

    fn changed(self, at: SlideAt, step: &Step<SlideTexts>, _: Option<&ApiError>) {
        let note = |status| SaveNote::new(self.op, at.slide, status);
        let failures = self.saves().try_with_value(|saves| saves.failures(at));
        match &step.end {
            Some(End::Stored(_)) => {
                leptos::task::spawn_local(note(SaveStatus::Saving).saved());
            }
            Some(End::Refused(_) | End::Gone | End::Lost) => {
                note(SaveStatus::Failed);
            }
            // Until the server has the text, also while it goes again.
            None if failures.unwrap_or_default() > 0 => {
                note(SaveStatus::Failed);
            }
            None => {
                note(SaveStatus::Saving);
            }
        }
    }
}

impl SlideSaves {
    /// Somebody left the slide with `texts`. Nothing is sent when nothing
    /// changed, unless they are not stored: then they go again now.
    pub fn commit(self, at: SlideAt, texts: SlideTexts) {
        let shown = self.ctx.selected_presentation.with_untracked(|shown| {
            let song = shown.as_ref().filter(|song| song.id == at.song)?;
            let slide = song.slides.iter().find(|slide| slide.id == at.slide)?;
            Some(texts_of(&slide.content))
        });
        let is_unsent = self.saves().with_value(|saves| saves.is_busy(at));
        let Some(shown) = shown.filter(|shown| is_unsent || *shown != texts) else {
            return;
        };
        // The song is not told: a slide list built again would throw away what
        // is being typed (#515).
        self.ctx.selected_presentation.update_untracked(|song| {
            let slides = song.iter_mut().flat_map(|song| &mut song.slides);
            if let Some(slide) = slides.into_iter().find(|slide| slide.id == at.slide) {
                lay_over(slide, &texts);
            }
        });
        // The badges and the hints of the later slides follow the group; the
        // list itself is not built again for a text (#556).
        self.op.groups_version.update(|version| *version += 1);
        run::commit(self, at, texts, shown);
    }

    /// Wait (bounded) until no slide's save is on its way (#556 F6, #515).
    ///
    /// A song that was read while a slide was being saved may have the text
    /// from before. It is read once more, and that reading is newer than the
    /// save only when the save was answered first.
    ///
    /// Answers `false` when something is still on its way after `max_wait_ms`.
    pub async fn no_save_on_its_way(self, max_wait_ms: u32) -> bool {
        const LOOK_MS: u32 = 50;
        for _ in 0..=max_wait_ms / LOOK_MS {
            let is_moved = |(status, _): &(SaveStatus, u64)| *status == SaveStatus::Saving;
            let any_moved = self
                .op
                .save_status
                .with_untracked(|notes| notes.values().any(is_moved));
            if !any_moved && !self.saves().with_value(Saves::is_any_in_flight) {
                return true;
            }
            TimeoutFuture::new(LOOK_MS).await;
        }
        false
    }
}

/// `song` as the server has it, with the texts it does not have yet.
pub fn with_unsent(unsent: Unsent, mut song: Presentation) -> Presentation {
    unsent.with_value(|saves| {
        for slide in &mut song.slides {
            let at = SlideAt {
                song: song.id,
                slide: slide.id,
            };
            if let Some(texts) = saves.newest(at) {
                lay_over(slide, texts);
            }
        }
    });
    song
}

fn texts_of(content: &SlideContent) -> SlideTexts {
    let group = content.group.as_ref().map(|group| group.name().to_owned());
    SlideTexts {
        main: content.main.value().to_owned(),
        translation: content.translation.value().to_owned(),
        stage: content.stage.value().to_owned(),
        group,
    }
}

/// Texts longer than a slide takes stay only in their fields; the server
/// refuses them.
fn lay_over(slide: &mut Slide, texts: &SlideTexts) {
    let (Ok(main), Ok(translation), Ok(stage)) = (
        SlideText::new(&texts.main),
        SlideText::new(&texts.translation),
        SlideText::new(&texts.stage),
    ) else {
        return;
    };
    let group = texts.group.as_deref().map(SlideGroup::new);
    slide.content = SlideContent::new(main, translation, stage, group);
}

/// The note on a slide while something of it is being saved.
#[derive(Clone, Copy)]
pub struct SaveNote {
    op: OperatorState,
    slide: SlideId,
    number: u64,
}

impl SaveNote {
    pub fn new(op: OperatorState, slide: SlideId, status: SaveStatus) -> Self {
        let number = NOTES.fetch_add(1, Ordering::Relaxed) + 1;
        let note = Self { op, slide, number };
        note.shows(status);
        note
    }

    fn shows(self, status: SaveStatus) {
        let _ = self.op.save_status.try_update(|notes| {
            notes.insert(self.slide, (status, self.number));
        });
    }

    pub async fn saved(self) {
        self.shows(SaveStatus::Saved);
        TimeoutFuture::new(SAVED_SHOWN_MS).await;
        let _ = self.op.save_status.try_update(|notes| {
            if notes.get(&self.slide).map(|(_, number)| *number) == Some(self.number) {
                notes.remove(&self.slide);
            }
        });
    }

    /// Stays until the next save of the slide.
    pub fn failed(self) {
        self.shows(SaveStatus::Failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(texts: [&str; 2]) -> Presentation {
        let empty = || SlideText::new("").unwrap();
        let slide = |main| {
            let main = SlideText::new(main).unwrap();
            Slide::new(0, SlideContent::new(main, empty(), empty(), None))
        };
        Presentation::new("Pieseň", texts.map(slide).to_vec()).unwrap()
    }

    fn main_of(song: &Presentation) -> Vec<&str> {
        let texts = song.slides.iter().map(|slide| slide.content.main.value());
        texts.collect()
    }

    #[test]
    fn a_song_that_was_read_has_the_texts_the_server_does_not_have() {
        let read = song(["a", "b"]);
        let at = SlideAt {
            song: read.id,
            slide: read.slides[1].id,
        };
        let mut texts = texts_of(&read.slides[1].content);
        let stored = texts.clone();
        texts.main = "b, prepísané".to_owned();
        texts.group = Some("Verse 1".to_owned());
        let mut saves = Saves::default();
        saves.commit(at, texts.clone(), stored, false);
        let shown = with_unsent(StoredValue::new(saves), read);
        assert_eq!(main_of(&shown), ["a", "b, prepísané"]);
        assert_eq!(texts_of(&shown.slides[1].content), texts);
    }

    #[test]
    fn the_texts_of_another_song_are_not_laid_over() {
        let (read, other) = (song(["a", "b"]), song(["c", "d"]));
        let at = SlideAt {
            song: other.id,
            slide: other.slides[0].id,
        };
        let mut saves = Saves::default();
        let texts = SlideTexts {
            main: "c, prepísané".to_owned(),
            ..SlideTexts::default()
        };
        saves.commit(at, texts, SlideTexts::default(), false);
        let shown = with_unsent(StoredValue::new(saves), read.clone());
        assert_eq!(shown, read);
    }
}
