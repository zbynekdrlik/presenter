use std::collections::HashMap;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::bible::console::{BibleSlide, Book};
use presenter_api::bible::prepared::{PreparedRow, SlideText};
use presenter_core::{BiblePresentationId, BibleSlideId, BibleTranslation};

use crate::state::newest::Newest;
use crate::state::prepared_saves::{PreparedAt, Unsent};
use crate::state::read::Read;
use crate::state::save_note::Notes;
use crate::state::saves::Saves;

/// What the left side of Biblia holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BibleTab {
    #[default]
    Verses,
    Prepared,
    Settings,
}

impl BibleTab {
    pub const ALL: [Self; 3] = [Self::Verses, Self::Prepared, Self::Settings];

    /// For the styles and the tests.
    pub fn word(self) -> &'static str {
        match self {
            Self::Verses => "live",
            Self::Prepared => "prepared",
            Self::Settings => "settings",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Verses => "Verše",
            Self::Prepared => "Pripravené",
            Self::Settings => "Nastavenie",
        }
    }
}

/// Bible page specific state.
#[derive(Clone, Copy)]
pub struct BibleState {
    // -- Translations --
    pub translations: RwSignal<Vec<BibleTranslation>>,
    pub selected_translation: RwSignal<Option<String>>,
    pub secondary_translation: RwSignal<Option<String>>,
    /// The translations with a chip in the console's main / second row
    /// (#921, Biblia → Nastavenie; the server's shared default).
    pub preferred_main: RwSignal<Vec<String>>,
    pub preferred_secondary: RwSignal<Vec<String>>,
    /// The translation code whose books are currently loaded into `books`.
    /// Set by the books effect as its LAST write, once the async
    /// `list_books` round-trip has resolved, so observers (and E2E) can await
    /// switch completion instead of racing the re-render
    /// (`[data-role=bible-console]` `data-books-translation`). `None` until
    /// the first book list loads.
    pub books_translation: RwSignal<Option<String>>,

    /// The main translation's books: the console's versification.
    pub books: RwSignal<Vec<Book>>,

    // -- Tabs --
    pub bible_tab: RwSignal<BibleTab>,

    // -- Presentations --
    pub presentations: RwSignal<Vec<PreparedRow>>,
    /// The archive under the active list (#874), most recently archived first.
    pub archived_presentations: RwSignal<Vec<PreparedRow>>,
    /// Goes up when both lists were read again: something changed.
    pub presentation_lists_read: RwSignal<u64>,
    /// A presentation card being dragged to a new place (#874).
    pub presentation_drag: RwSignal<Option<PresentationDrag>>,
    /// Bumped by every list request and every local order change: a list
    /// answer applies only while its number is the newest (#874).
    pub presentation_list_gen: RwSignal<u64>,
    /// A reorder PUT is on its way; list answers wait until the queue drains.
    pub presentation_order_sending: RwSignal<bool>,
    /// The newest order chosen while a PUT was on its way (sent next).
    pub presentation_order_waiting: RwSignal<Option<Vec<BiblePresentationId>>>,
    pub active_presentation_id: RwSignal<Option<BiblePresentationId>>,
    pub active_presentation_slides: RwSignal<Vec<BibleSlide>>,
    pub active_slides_answers: RwSignal<Newest>,
    /// Why the slides of the open presentation could not be read, while the
    /// page has none of it.
    pub active_slides_failed: RwSignal<Option<String>>,

    // -- What is written on the prepared slides (`prepared_saves.rs`) --
    pub prepared_saves: Unsent,
    pub prepared_notes: Notes<BibleSlideId>,
    /// The slide whose field has the caret, and its texts as they stand there.
    pub prepared_typed: StoredValue<Option<(PreparedAt, SlideText)>>,
    /// The slide on its way to the wall.
    pub prepared_showing: RwSignal<Option<PreparedAt>>,
    /// The slide that goes to the wall once the server has its text, and the
    /// timer that ends the waiting.
    pub prepared_waits: RwSignal<Option<PreparedAt>>,
    pub prepared_waits_until: StoredValue<Option<Timeout>, LocalStorage>,

    // -- Preferences --
    /// None until the server has said it. A question without it is answered with
    /// the stored one.
    pub character_limit: RwSignal<Option<u32>>,
    /// The translations to choose from and the books of the main one.
    pub choice_read: RwSignal<Read<()>>,
    /// Asked for them again.
    pub choice_asked: RwSignal<u32>,
    /// The prepared presentations, and those in the archive.
    pub prepared_read: RwSignal<Read<()>>,
    pub archive_read: RwSignal<Read<()>>,
}

/// One presentation-card drag in progress (#874): the dragged card and the
/// slot it would drop into now (`order::drop_slot`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentationDrag {
    pub id: BiblePresentationId,
    pub slot: usize,
}

impl BibleState {
    pub fn new() -> Self {
        Self {
            translations: RwSignal::new(Vec::new()),
            selected_translation: RwSignal::new(None),
            secondary_translation: RwSignal::new(None),
            preferred_main: RwSignal::new(
                presenter_core::BiblePreferences::default().preferred_main_or_default(),
            ),
            preferred_secondary: RwSignal::new(
                presenter_core::BiblePreferences::default().preferred_secondary_or_default(),
            ),
            books_translation: RwSignal::new(None),

            books: RwSignal::new(Vec::new()),

            bible_tab: RwSignal::new(BibleTab::default()),

            presentations: RwSignal::new(Vec::new()),
            archived_presentations: RwSignal::new(Vec::new()),
            presentation_lists_read: RwSignal::new(0),
            presentation_drag: RwSignal::new(None),
            presentation_list_gen: RwSignal::new(0),
            presentation_order_sending: RwSignal::new(false),
            presentation_order_waiting: RwSignal::new(None),
            active_presentation_id: RwSignal::new(None),
            active_presentation_slides: RwSignal::new(Vec::new()),
            active_slides_answers: RwSignal::new(Newest::default()),
            active_slides_failed: RwSignal::new(None),

            prepared_saves: StoredValue::new(Saves::default()),
            prepared_notes: RwSignal::new(HashMap::new()),
            prepared_typed: StoredValue::new(None),
            prepared_showing: RwSignal::new(None),
            prepared_waits: RwSignal::new(None),
            prepared_waits_until: StoredValue::new_local(None),

            character_limit: RwSignal::new(None),
            choice_read: RwSignal::new(Read::Underway),
            choice_asked: RwSignal::new(0),
            prepared_read: RwSignal::new(Read::Underway),
            archive_read: RwSignal::new(Read::Underway),
        }
    }
}

impl Default for BibleState {
    fn default() -> Self {
        Self::new()
    }
}

/// #828: a slide text's character count (never bytes — a Slovak diacritic is
/// one character, as the server's split counts it) and whether it is over the
/// Bible character limit. Drives the slide card's count badge.
pub fn slide_char_count(text: &str, limit: Option<u32>) -> (usize, bool) {
    let count = text.chars().count();
    (count, limit.is_some_and(|limit| count > limit as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_char_count_counts_characters_not_bytes() {
        // #828: "čšž" is 3 characters but 6 UTF-8 bytes.
        assert_eq!(slide_char_count("čšž", Some(320)), (3, false));
        assert_eq!(slide_char_count("", Some(320)), (0, false));
    }

    #[test]
    fn slide_char_count_flags_only_a_count_over_the_limit() {
        assert_eq!(slide_char_count("abcd", Some(4)), (4, false));
        assert_eq!(slide_char_count("abcde", Some(4)), (5, true));
        assert_eq!(slide_char_count("abcde", None), (5, false), "not known yet");
    }
}
