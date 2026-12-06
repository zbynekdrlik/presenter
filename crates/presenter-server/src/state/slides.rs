//! Slide composition and slide-edit operations for `AppState`.
//!
//! - [`compose`]: pure bible-slide composition (live mode + AI item stream).
//! - `edit_ops`: `AppState` slide CRUD (update/insert/duplicate/delete/reorder).
//!
//! Public composition symbols are re-exported here so external callers keep
//! their `crate::state::slides::{...}` paths.

mod compose;
mod edit_ops;
mod repack;
mod verse_split;
mod verse_text;

// `pub use` (not `pub(crate) use`) for exactly the three items the #680
// `ai_eval` Layer-1 scorer replays a captured `create_bible_presentation`
// call's items through, from a separate crate root (`src/bin/ai_eval/`) —
// see that binary's `scorer` module. `compose_bible_slides`/
// `PasteSlidesError` are NOT used there and stay `pub(crate)` — minimal
// widening only, per the #680 design comment's own enumerated surface.
#[cfg(test)]
pub(crate) use compose::compose_bible_slides;
pub use compose::{compose_bible_items_into_slides, BibleItem, ComposedBibleSlide};
pub(crate) use compose::{
    compose_bible_slides_labelled, compose_bible_slides_scoped, ReferenceScope, SlideLabels,
};
pub(crate) use edit_ops::PasteSlidesError;
pub(crate) use repack::repack_bible_slides;
pub(crate) use verse_text::{
    metadata_verse_numbers, read_verse_text, KnownVerses, VERSE_SEPARATOR,
};

#[cfg(test)]
mod repack_tests;
#[cfg(test)]
mod separator_tests;
#[cfg(test)]
mod tests;
