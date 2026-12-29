//! From verses to slides: how many fit on one, and what each says it is. Pure;
//! whoever asks has read the verses already.

mod draft;
mod items;
mod passage;
mod repack;
mod verse_split;

pub use items::{compose_bible_items_into_slides, BibleItem, ComposedBibleSlide};
pub(crate) use passage::{compose_each_verse, compose_passage, Labels, Named, Verses};
pub(crate) use repack::repack_bible_slides;

#[cfg(test)]
mod repack_tests;
#[cfg(test)]
mod separator_tests;
#[cfg(test)]
mod tests;
