//! The verses naming a person (#1102) or a thing (#1129), book by book, and
//! what of such a sheet was unfolded.

use std::collections::BTreeSet;

use leptos::prelude::*;
use presenter_core::bible::chronology::{span, years_label};
use presenter_core::bible::places::PlaceVerse;

use super::sheet_left::{book_label, open_verse, SheetLeft};
use super::Study;
use crate::state::study_people::{by_book, shown_of_book, BookVerses};
use crate::state::study_places::{place_verse_spot, spot_label};

pub(super) fn reader_translation(s: Study) -> String {
    s.route
        .with_untracked(|route| route.translation.clone())
        .unwrap_or_default()
}

/// What of the sheet was unfolded, and how it is left.
#[derive(Clone, Copy)]
pub(super) struct Opened(RwSignal<BTreeSet<String>>);

impl Opened {
    pub(super) fn new() -> Self {
        Self(RwSignal::new(BTreeSet::new()))
    }

    pub(super) fn restore(self, left: SheetLeft) {
        self.0.set(left.opened);
    }

    pub(super) fn has(self, key: &str) -> bool {
        self.0.with(|opened| opened.contains(key))
    }

    pub(super) fn toggle(self, key: String) {
        self.0.update(|opened| {
            if !opened.remove(&key) {
                opened.insert(key);
            }
        });
    }

    pub(super) fn left(self) -> SheetLeft {
        let mut left = SheetLeft::here();
        left.opened = self.0.get_untracked();
        left
    }
}

/// The verses, a book under its name and years. `role` = whose sheet
/// (`person`, `thing`), the first word of every `data-role`.
pub(super) fn books_view(
    s: Study,
    verses: &[PlaceVerse],
    opened: Opened,
    role: &'static str,
) -> impl IntoView {
    by_book(verses)
        .into_iter()
        .map(|held| book_view(s, held, verses.len(), opened, role))
        .collect_view()
}

fn book_view(
    s: Study,
    held: BookVerses,
    total: usize,
    opened: Opened,
    role: &'static str,
) -> AnyView {
    let BookVerses { book, verses } = held;
    let years = span(verses.iter().map(|v| (v.book_code.as_str(), v.chapter)))
        .map(|years| format!(" · {}", years_label(years)));
    let name = {
        let book = book.clone();
        move || book_label(s, &reader_translation(s), &book)
    };
    let key = format!("book-{book}");
    let chips = move || {
        let shown = if opened.has(&key) {
            verses.len()
        } else {
            shown_of_book(verses.len(), total)
        };
        let chips = verses
            .iter()
            .take(shown)
            .map(|verse| {
                let (book, at) = (verse.book_code.clone(), place_verse_spot(verse));
                view! {
                    <button
                        type="button"
                        class="study-place__verse"
                        data-role=format!("{role}-verse")
                        on:click=move |_| open_verse(s, opened.left(), &book, at)
                    >
                        {spot_label(at)}
                    </button>
                }
            })
            .collect_view();
        let hidden = verses.len() - shown;
        let key = key.clone();
        let more = (hidden > 0).then(|| {
            view! {
                <button
                    type="button"
                    class="study-place__verse"
                    data-role=format!("{role}-verses-more")
                    on:click=move |_| opened.toggle(key.clone())
                >
                    {format!("+ {hidden}")}
                </button>
            }
        });
        view! { {chips} {more} }
    };
    view! {
        <div class="study-person__book" data-role=format!("{role}-book") data-book=book>
            <h4>{name} <span>{years}</span></h4>
            <div class="study-place__verses">{chips}</div>
        </div>
    }
    .into_any()
}
