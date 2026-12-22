//! Leaving a sheet for a passage or a person it names, and finding it as it
//! was on the way Back (#1100, #1102). Shared by the place and the person.

use std::collections::BTreeSet;

use leptos::prelude::*;

use super::scroll::ScrollPlan;
use super::{nav, Study};
use crate::state::study::StudyRoute;
use crate::state::study_history::StudyHistory;
use crate::state::study_places::{spot_label, Spot};

/// How a sheet was left, so Back shows it as it was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SheetLeft {
    offset: i32,
    /// The "+ N" and folds that were open, by the sheet's own keys.
    pub(super) opened: BTreeSet<String>,
    /// The unsent question and whether the older ones were open (#1101).
    pub(super) questions: (String, bool),
}

impl SheetLeft {
    /// The open sheet at its present offset.
    pub(super) fn here() -> Self {
        Self {
            offset: sheet_body().map_or(0, |body| body.scroll_top()),
            ..Self::default()
        }
    }
}

fn sheet_body() -> Option<web_sys::Element> {
    document()
        .query_selector(".study-sheet__body")
        .ok()
        .flatten()
}

/// A passage named in the sheet, for reading; Back returns to the sheet.
pub(super) fn open_verse(s: Study, left: SheetLeft, book: &str, (chapter, first, last): Spot) {
    let translation = s
        .route
        .with_untracked(|route| route.translation.clone())
        .unwrap_or_default();
    nav::go_from_sheet(
        s,
        StudyRoute::reader(&translation, book, chapter).with_verses(Some((first, last))),
        ScrollPlan::Verse(first),
        left,
    );
}

/// How the sheet Back returned to was left. Its offset comes back once
/// `settled`: the stored text gives the sheet its height.
pub(super) fn restore(s: Study, settled: impl Fn() -> bool + 'static) -> Option<SheetLeft> {
    let at = s.history.with_untracked(StudyHistory::position);
    // Kept, not taken: Forward and Back again returns here once more.
    let left = s
        .sheets_left
        .with_value(|sheets| sheets.get(&at).cloned())?;
    let offset = left.offset;
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) || !settled() {
            return done.unwrap_or(false);
        }
        request_animation_frame(move || {
            if let Some(body) = sheet_body() {
                body.set_scroll_top(offset);
            }
        });
        true
    });
    Some(left)
}

/// "2 Samuelova 8:1", as the reader's translation names the book (#1052).
pub(super) fn verse_label(s: Study, translation: &str, book: &str, at: Spot) -> String {
    format!("{} {}", book_label(s, translation, book), spot_label(at))
}

pub(super) fn chapter_label(s: Study, translation: &str, book: &str, chapter: u16) -> String {
    format!("{} {chapter}", book_label(s, translation, book))
}

pub(super) fn book_label(s: Study, translation: &str, book: &str) -> String {
    s.structures
        .with(|map| {
            map.get(translation)
                .and_then(|structure| structure.book(book))
                .map(|found| found.name.clone())
        })
        .unwrap_or_else(|| book.to_string())
}
