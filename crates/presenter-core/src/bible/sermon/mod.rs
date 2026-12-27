//! Sermon preparation core (#851), shared by the server (slide generation) and
//! the WASM editor (instant display), so the two never disagree. A sermon is
//! ONE text (#1150, [`document`]): places of the Bible, the preacher's own
//! words and empty slides. Everything that reaches the wall derives from
//! [`Document::shown`], and the reference label (`16a`, `16b-18a`, `5-7, 9`) is
//! computed, never typed.
//!
//! Consumers import `presenter_core::bible::sermon::…` (no root re-export).

mod dates;
mod document;
mod label;
mod marks;
mod merge;
mod place;
mod render;
mod slides;

pub use dates::{default_sermon_title, default_service_date};
pub use document::{
    empty_slide_after, rows, source_text, Block, Document, Row, ShownBlock, ShownDocument, OWN_TEXT,
};
pub use label::{item_label, translation_short_code, verse_suffix, VerseMark};
pub use marks::{text_of_marks, VerseMarks, WordMarks};
pub use merge::merged;
pub use place::Place;
pub use render::{render_place, RenderedBlock, RenderedPlace, RenderedVerse};
pub use slides::{SermonSlides, NO_WORDS};

use serde::{Deserialize, Serialize};

/// The most verses one passage added at once may hold (spec §7.1).
pub const MAX_ITEM_VERSES: u16 = 60;

/// One verse of the Bible's own text of a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceVerse {
    pub verse: u16,
    pub text: String,
}

#[cfg(test)]
mod tests;
