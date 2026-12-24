//! Sermon preparation core (#851 spec §7.2–§7.3), shared by the server (slide
//! generation) and the WASM editor (instant display), so the two never
//! disagree. A sermon item is one contiguous verse range of one chapter; its
//! text is the database text snapshotted when the item was added
//! ([`SourceVerse`]). The preacher may rewrite it as one running text (#1111,
//! the rules of [`super::running_text`]): any word, `#text#` = capitals, an
//! empty line = a slide of its own. Everything that reaches the wall derives
//! from [`render_item`], and the reference label (`16a`, `16b-18a`, `5-7, 9`)
//! is computed, never typed.
//!
//! Consumers import `presenter_core::bible::sermon::…` (no root re-export).

mod dates;
mod label;
mod marks;
mod render;

pub use dates::{default_sermon_title, default_service_date};
pub use label::{item_label, translation_short_code, verse_suffix, VerseMark};
pub use marks::{text_of_marks, VerseMarks, WordMarks};
pub use render::{
    render_item, source_range, source_text, RenderedBlock, RenderedItem, RenderedVerse,
};

use serde::{Deserialize, Serialize};

/// The most verses one sermon item may hold (spec §7.1, decided default 13).
pub const MAX_ITEM_VERSES: u16 = 60;

/// One verse of an item's snapshot (`source_json`: `[{"verse":1,"text":"…"}]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceVerse {
    pub verse: u16,
    pub text: String,
}

#[cfg(test)]
mod tests;
