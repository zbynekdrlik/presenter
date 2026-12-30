//! The sermon to read (#1150): its places with their words, the preacher's own
//! words and the empty slides, as they follow each other on the wall. A tap on
//! a place opens the Bible there, "⋯" has what only the Bible can do with it:
//! one more verse, another translation, its own words again.

use leptos::prelude::*;
use presenter_api::bible::sermons::{ChangePlace, PlaceChange, PlaceEdit, SermonPlace};
use presenter_core::bible::is_remote;
use presenter_core::bible::running_text::{capitals, Side};
use presenter_core::bible::sermon::{Document, Place};
use presenter_core::BiblePresentationId;

use super::nav;
use super::place_text::shown_text;
use super::scroll::ScrollPlan;
use super::sermon_state::{run_write, Editor, WriteEnd, ANSWER_WITHIN_MS, CHANGED};
use crate::api::call::call_within;
use crate::api::ApiError;
use crate::components::icon::{self, icon};
use crate::state::sermon_edit::{known_places, pieces, Piece};
use crate::state::study::StudyRoute;

/// Asked before the preacher's own words go by a choice in a list.
const TEXT_GOES: &str = "Tvoj upravený text tejto pasáže sa zruší. Zmeniť preklad?";

/// What the server knows about a place, while its words are the stored ones.
type Known = Option<SermonPlace>;

fn rows(e: Editor) -> Vec<(Piece, Known)> {
    let document = e.text.with(|text| Document::read(text));
    let known = e.detail.with(|detail| {
        let Some(held) = detail.as_ref() else {
            return Vec::new();
        };
        known_places(&document, &Document::read(&held.text))
            .into_iter()
            .map(|index| held.places.get(index?).cloned())
            .collect()
    });
    let known = |piece: &Piece| match piece {
        Piece::Verses { index, .. } => known.get(*index).cloned().flatten(),
        _ => None,
    };
    pieces(&document)
        .into_iter()
        .map(|piece| {
            let known = known(&piece);
            (piece, known)
        })
        .collect()
}

/// A change of one place. It is named by its number, so the stored text must
/// still have this place there.
fn change(e: Editor, index: usize, place: Place, change: PlaceChange, told: Option<&'static str>) {
    let here = move || {
        e.text
            .with_untracked(|text| Document::read(text).places.get(index) == Some(&place))
    };
    let op = move |id: BiblePresentationId, expected_revision: i64| async move {
        if !here() {
            return Err(ApiError::Refused(409, CHANGED.to_string()));
        }
        let edit = PlaceEdit {
            expected_revision,
            change,
        };
        call_within(ChangePlace, (id, index), edit, ANSWER_WITHIN_MS).await
    };
    leptos::task::spawn_local(async move {
        if let (WriteEnd::Landed(done), Some(told)) = (run_write(e, op).await, told) {
            e.offer_undo(told.to_string(), done);
        }
    });
}

/// One place of the sermon, with everything its row does.
#[derive(Clone)]
struct PlaceRow {
    e: Editor,
    index: usize,
    place: Place,
    known: Known,
    empty: bool,
}

impl PlaceRow {
    fn label(&self) -> String {
        match &self.known {
            Some(known) if !self.empty => known.label.clone(),
            _ => self.place.line(),
        }
    }

    fn change(&self, what: PlaceChange, told: Option<&'static str>) {
        change(self.e, self.index, self.place.clone(), what, told);
    }

    fn bible_text(&self) {
        let what = PlaceChange::BibleText { translation: None };
        self.change(what, Some("Text je znova z Biblie"));
    }

    fn delete(&self) {
        let left = self
            .e
            .text
            .with_untracked(|text| Document::read(text).without_place(self.index).text());
        self.e.change(left, "Odstránené");
    }

    fn open_in_bible(&self) {
        let own = self
            .known
            .as_ref()
            .and_then(|known| known.translation.clone());
        let sermons = self.e.detail.with_untracked(|detail| {
            let held = detail.as_ref()?;
            Some(held.default_translation.clone())
        });
        let Some(translation) = own.or(sermons) else {
            return;
        };
        let (book, chapter, verses) = (self.place.book_code, self.place.chapter, self.place.verses);
        let route = StudyRoute::reader(&translation, book, chapter).with_verses(Some(verses));
        nav::go(self.e.s, route, ScrollPlan::Verse(verses.0));
    }

    /// The preacher's own words go only with his yes.
    fn translate(&self, select: &web_sys::HtmlSelectElement) {
        let own_words = self.known.as_ref().is_some_and(|known| !known.bible_text) && !self.empty;
        let row = self.clone();
        let translation = Some(select.value());
        let change = move || {
            let translation = translation.clone();
            row.change(
                PlaceChange::BibleText { translation },
                Some("Preklad zmenený"),
            );
        };
        if own_words {
            // Until the answer the list says what holds.
            select.set_value(&self.translation());
            self.e.s.talk.ask(TEXT_GOES, "Zmeniť preklad", change);
        } else {
            change();
        }
    }

    fn translation(&self) -> String {
        let known = self.known.as_ref();
        known
            .and_then(|known| known.translation.clone())
            .unwrap_or_default()
    }
}

#[component]
fn TranslationChoice(row: PlaceRow) -> impl IntoView {
    let e = row.e;
    let held = row.translation();
    // A code of the text that names no translation here.
    let unknown = held.is_empty().then(|| {
        let code = row.place.translation.clone();
        view! { <option value="">{code.unwrap_or_else(|| "Preklad".to_string())}</option> }
    });
    let options = {
        let held = held.clone();
        move || {
            e.s.translations.with(|all| {
                all.iter()
                    .filter(|t| !is_remote(&t.code))
                    .map(|t| {
                        view! {
                            <option value=t.code.clone() prop:selected=t.code == held>
                                {t.name.clone()}
                            </option>
                        }
                    })
                    .collect_view()
            })
        }
    };
    let select = NodeRef::<leptos::html::Select>::new();
    // A refused change leaves the row as it was: the list goes back by hand.
    Effect::new(move |_| {
        e.detail.track();
        if let Some(select) = select.get() {
            select.set_value(&held);
        }
    });
    view! {
        <select
            class="sermon-item__translation"
            data-role="sermon-item-translation"
            aria-label="Preklad pasáže"
            node_ref=select
            on:change=move |ev| row.translate(&event_target::<web_sys::HtmlSelectElement>(&ev))
        >
            {unknown}
            {options}
        </select>
    }
}

/// What "⋯" opens under the place.
fn actions(row: &PlaceRow) -> impl IntoView {
    let grow = |verse: Option<u16>, side: Side| {
        let (role, name) = match side {
            Side::Before => ("sermon-verse-before", "pred"),
            Side::After => ("sermon-verse-after", "za"),
        };
        let row = row.clone();
        verse.map(|verse| {
            view! {
                <button
                    type="button"
                    class="ws-button ws-quiet study-link"
                    data-role=role
                    on:click=move |_| row.change(PlaceChange::OneMoreVerse(side), None)
                >
                    {format!("+ verš {verse} {name}")}
                </button>
            }
        })
    };
    // Until the text is stored the server knows nothing about its place.
    let known = row.known.as_ref().map(|known| {
        let original = row.clone();
        view! {
            {grow(known.verse_before, Side::Before)}
            {grow(known.verse_after, Side::After)}
            {(!known.bible_text)
                .then(|| {
                    view! {
                        <button
                            type="button"
                            class="ws-button ws-quiet study-link"
                            data-role="sermon-original"
                            on:click=move |_| original.bible_text()
                        >
                            {icon(icon::UNDO)}
                            <span>"Text z Biblie"</span>
                        </button>
                    }
                })}
            <TranslationChoice row=row.clone() />
        }
    });
    let delete = row.clone();
    view! {
        <div class="saved-place__more" data-role="sermon-item-actions">
            {known}
            <button
                type="button"
                class="ws-button ws-quiet study-link study-link--delete"
                data-role="sermon-item-delete"
                on:click=move |_| delete.delete()
            >
                {icon(icon::BIN)}
                <span>"Zmazať"</span>
            </button>
        </div>
    }
}

fn place_row(row: PlaceRow, first: bool, text: String, open: RwSignal<Option<usize>>) -> AnyView {
    let (index, verses) = (row.index, row.place.verses);
    let label = row.label();
    let (name, tag) = match label.rsplit_once(" (") {
        Some((name, tag)) => (name.to_string(), tag.trim_end_matches(')').to_string()),
        None => (label.clone(), String::new()),
    };
    let is_open = move || open.get() == Some(index);
    let head = first.then(|| {
        view! {
            <span class="saved-place__place">
                <span class="saved-place__label">{name}</span>
                <span class="saved-place__tag">{tag}</span>
            </span>
        }
    });
    let more = first.then(|| {
        let menu = row.clone();
        view! {
            <button
                type="button"
                class="ws-button ws-icon sermon-item__menu"
                data-role="sermon-item-menu"
                aria-label=format!("Možnosti: {}", row.place.line())
                aria-expanded=move || is_open().to_string()
                on:click=move |_| open.update(|held| {
                    *held = (*held != Some(index)).then_some(index);
                })
            >
                {icon(icon::DOTS)}
            </button>
            {move || is_open().then(|| actions(&menu))}
        }
    });
    let empty = row.empty.then(|| {
        let fill = row.clone();
        view! {
            <p class="sermon-item__warning" data-role="sermon-item-empty">
                "Text je prázdny, na stene sa nezobrazí"
                <button
                    type="button"
                    class="ws-button ws-quiet study-link"
                    data-role="sermon-item-fill"
                    on:click=move |_| fill.bible_text()
                >
                    "Doplniť text z Biblie"
                </button>
            </p>
        }
    });
    let bible = row.clone();
    view! {
        <article
            class="sermon-item"
            data-role="sermon-item"
            data-place=first.then_some(index)
            data-label=first.then_some(label)
            data-translation=row.known.as_ref().and_then(|known| known.translation.clone())
        >
            <button
                type="button"
                class="saved-place__open"
                data-role="sermon-item-open"
                on:click=move |_| bible.open_in_bible()
            >
                {head}
                <span class="saved-place__text" data-role="sermon-item-text">
                    {shown_text(&text, verses)}
                </span>
            </button>
            {empty}
            {more}
        </article>
    }
    .into_any()
}

fn own_row(text: &str) -> AnyView {
    let lines = text.lines().map(|line| view! { <p>{capitals(line)}</p> });
    view! {
        <div class="sermon-own" data-role="sermon-own">
            {lines.collect_view()}
        </div>
    }
    .into_any()
}

#[component]
pub(super) fn SermonReading(e: Editor) -> impl IntoView {
    let rows = Memo::new(move |_| rows(e));
    // The place whose "⋯" is open: a save draws the rows again, and it stays.
    let open = RwSignal::new(None);
    let shown = move || {
        rows.get()
            .into_iter()
            .map(|(piece, known)| match piece {
                Piece::Empty => {
                    view! { <p class="sermon-gap" data-role="sermon-gap">"prázdny slajd"</p> }
                        .into_any()
                }
                Piece::Own(text) => own_row(&text),
                Piece::Verses {
                    index,
                    first,
                    place,
                    text,
                } => {
                    let row = PlaceRow {
                        e,
                        index,
                        place,
                        known,
                        empty: text.is_empty(),
                    };
                    place_row(row, first, text, open)
                }
            })
            .collect_view()
    };
    view! {
        <div class="sermon-items" data-role="sermon-items">
            {shown}
        </div>
    }
}
