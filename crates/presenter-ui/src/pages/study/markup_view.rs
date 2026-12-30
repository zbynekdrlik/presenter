//! A verse's text (spec §5.2, §6.3), the ONE renderer of the reader and compare:
//! headings, italics, notes and the tagged words of the KJV. A verse with no
//! markup is its plain text. Words are spans inside the line, so a tap is read
//! here, once, for the whole verse: a chapter has hundreds of them.

use leptos::prelude::*;
use presenter_api::study::reading::Verse;
use presenter_core::bible::{MarkupSegment, SegmentKind};
use wasm_bindgen::JsCast;

use super::{person_sheet, place_sheet, thing_sheet, word_sheet, Study};
use crate::state::session;
use crate::state::study::place_number;
use crate::state::study_measures::{chapter_place, line_pieces, verse_measures, LinePiece};
use crate::state::study_people::TableId;
use crate::state::study_places::{place_pieces, PlacePiece};
use crate::state::study_word::{WordPlace, KEY_NUMBERS};
use presenter_core::bible::measures::Measure;
use presenter_core::bible::people::PersonMention;
use presenter_core::bible::places::PlaceMention;
use presenter_core::bible::things::ThingMention;

const WORD: &str = "[data-role=\"study-word\"]";
const BADGE: &str = "[data-role=\"study-strongs-badge\"]";
const MEASURE: &str = "[data-role=\"bible-measure\"]";
const NOTE: &str = "[data-role=\"study-note\"], [data-role=\"study-note-text\"]";

/// The word an event landed on; on a badge, that badge's number. With Čísla
/// off there is none: a word is plain text then (owner, 2026-11-07, #913).
fn tapped_word(s: Study, ev: &web_sys::Event) -> Option<WordPlace> {
    if !s.numbers.get_untracked() {
        return None;
    }
    let target = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let word = target.closest(WORD).ok()??;
    let badge = target.closest(BADGE).ok()?;
    let strongs = badge
        .unwrap_or_else(|| word.clone())
        .get_attribute("data-strongs")?;
    Some(WordPlace {
        strongs,
        verse: word.get_attribute("data-verse")?.parse().ok()?,
        token: word.get_attribute("data-token")?.parse().ok()?,
    })
}

/// Whether an event landed on (or in) `what`: a † or its opened text, where a
/// tap belongs to the note and not to the verse, or a length (#1129).
fn tapped(ev: &web_sys::Event, what: &str) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|target| target.closest(what).ok().flatten())
        .is_some()
}

/// Text dragged over with a mouse: the click that ends it is no tap.
fn text_selected() -> bool {
    crate::utils::window::window()
        .get_selection()
        .ok()
        .flatten()
        .is_some_and(|selection| !selection.is_collapsed())
}

/// A verse's place names (#1048), the people (#1102) and the things it names
/// (#1129), those whose sheet is open, and its lengths, `metric` when they read in metres (#1129).
#[derive(Clone, Copy)]
struct Marks<'a> {
    places: &'a [PlaceMention],
    people: &'a [PersonMention],
    things: &'a [ThingMention],
    open: Memo<Option<u32>>,
    open_person: Memo<Option<TableId>>,
    open_thing: Memo<Option<TableId>>,
    lengths: &'a [Measure],
    metric: bool,
}

/// `text`, which begins at byte `from` of the verse, with its lengths and names
/// as tappable spans.
fn marked(text: &str, from: usize, marks: Marks<'_>) -> AnyView {
    if marks.lengths.is_empty() {
        return named(text, marks);
    }
    line_pieces(text, from, marks.lengths)
        .into_iter()
        .map(|piece| match piece {
            LinePiece::Text(text) => named(text, marks),
            LinePiece::Length { own, metric } => {
                let shown = if marks.metric { metric } else { own };
                view! {
                    <span
                        class="study-bmeasure"
                        data-role="bible-measure"
                        data-metric=marks.metric.then_some("true")
                        role="button"
                        tabindex="0"
                    >
                        {shown.to_string()}
                    </span>
                }
                .into_any()
            }
        })
        .collect_view()
        .into_any()
}

/// `text` with every place, person and thing it names a tappable span.
fn named(text: &str, marks: Marks<'_>) -> AnyView {
    if marks.places.is_empty() && marks.people.is_empty() && marks.things.is_empty() {
        return text.to_string().into_any();
    }
    place_pieces(text, marks.places, marks.people, marks.things)
        .into_iter()
        .map(|piece| match piece {
            PlacePiece::Text(text) => text.to_string().into_any(),
            PlacePiece::Place { word, id } => {
                let number = place_number(id);
                let open = marks.open;
                view! {
                    <span
                        class="study-bplace"
                        data-role="bible-place"
                        data-place=id.to_string()
                        role="button"
                        tabindex="0"
                        data-active=move || {
                            (number.is_some() && open.get() == number).then_some("true")
                        }
                    >
                        {word.to_string()}
                    </span>
                }
                .into_any()
            }
            PlacePiece::Thing { word, id } => {
                let own = TableId::parse(id);
                let open = marks.open_thing;
                view! {
                    <span
                        class="study-bthing"
                        data-role="bible-thing"
                        data-thing=id.to_string()
                        role="button"
                        tabindex="0"
                        data-active=move || (own.is_some() && open.get() == own).then_some("true")
                    >
                        {word.to_string()}
                    </span>
                }
                .into_any()
            }
            PlacePiece::Person { word, id } => {
                let own = TableId::parse(id);
                let open = marks.open_person;
                view! {
                    <span
                        class="study-bperson"
                        data-role="bible-person"
                        data-person=id.to_string()
                        role="button"
                        tabindex="0"
                        data-active=move || (own.is_some() && open.get() == own).then_some("true")
                    >
                        {word.to_string()}
                    </span>
                }
                .into_any()
            }
        })
        .collect_view()
        .into_any()
}

fn word_view(
    verse: u16,
    token: usize,
    (segment, from): (&MarkupSegment, usize),
    (numbers, marks): (bool, Marks<'_>),
    active: Memo<Option<usize>>,
) -> AnyView {
    let text = marked(&segment.text, from, marks);
    let printed = if segment.italic {
        view! { <i>{text}</i> }.into_any()
    } else {
        text
    };
    let badges = numbers.then(|| {
        segment
            .strongs
            .iter()
            .map(|number| {
                view! {
                    <sup
                        class="study-strongs-badge"
                        data-role="study-strongs-badge"
                        data-strongs=number.clone()
                    >
                        {number.clone()}
                    </sup>
                }
            })
            .collect_view()
    });
    view! {
        <span
            class="study-word"
            data-role="study-word"
            role=numbers.then_some("button")
            tabindex=numbers.then_some("0")
            data-strongs=segment.strongs.first().cloned()
            data-verse=verse
            data-token=token
            data-active=move || (active.get() == Some(token)).then_some("true")
        >
            {printed}
            {badges}
        </span>
    }
    .into_any()
}

/// A † in the line, its text under it when opened: no state worth a URL.
#[component]
fn Note(text: String) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <button
            type="button"
            class="study-note"
            data-role="study-note"
            aria-label="Poznámka"
            aria-expanded=move || if open.get() { "true" } else { "false" }
            on:click=move |_| open.update(|open| *open = !*open)
        >
            "\u{2020}"
        </button>
        <Show when=move || open.get()>
            <span class="study-note__text" data-role="study-note-text" role="note">
                {text.clone()}
            </span>
        </Show>
    }
}

fn inline_view(
    verse: u16,
    token: usize,
    (segment, from): (&MarkupSegment, usize),
    (numbers, marks): (bool, Marks<'_>),
    active: Memo<Option<usize>>,
) -> AnyView {
    match segment.kind {
        SegmentKind::Heading => ().into_any(),
        SegmentKind::Note => view! { <Note text=segment.text.clone() /> }.into_any(),
        SegmentKind::Text if !segment.strongs.is_empty() => {
            word_view(verse, token, (segment, from), (numbers, marks), active)
        }
        SegmentKind::Text if segment.italic => {
            view! { <i>{marked(&segment.text, from, marks)}</i> }.into_any()
        }
        SegmentKind::Text => marked(&segment.text, from, marks),
    }
}

/// The verse's line without its headings and notes, and the byte of it each
/// segment begins at.
fn line_of(segments: &[MarkupSegment]) -> (String, Vec<usize>) {
    let mut line = String::new();
    let from = segments
        .iter()
        .map(|segment| {
            let at = line.len();
            if segment.kind == SegmentKind::Text {
                line.push_str(&segment.text);
            }
            at
        })
        .collect();
    (line, from)
}

/// `chapter` = its `chapter_key`; `class` = the reader's or compare's; `kind` = compare's `data-kind`;
/// `on_tap` = the reader's: a tap on the text, told whether it hit a word
/// (that word's sheet opens after it); `lead` = the reader's verse number, the
/// first thing on the verse's line (#932: on a phone the line runs to the
/// screen's edge under it, no number column).
#[component]
pub(super) fn VerseBody(
    s: Study,
    chapter: String,
    verse: Verse,
    class: &'static str,
    #[prop(optional)] kind: Option<&'static str>,
    #[prop(optional)] on_tap: Option<Callback<bool>>,
    #[prop(optional)] lead: Option<Children>,
) -> impl IntoView {
    let number = verse.verse;
    let active = Memo::new(move |_| {
        s.route.with(|route| {
            let word = route.word.as_ref()?;
            (word.verse == number).then_some(word.token)
        })
    });
    let markup = verse.markup.unwrap_or_default();
    let heading = |text: String| {
        view! { <h3 class="study-heading" data-role="study-heading">{text}</h3> }
    };
    let (before, after) = markup.headings();
    let (before, after) = (
        before.into_iter().map(heading).collect_view(),
        after.into_iter().map(heading).collect_view(),
    );
    let segments = markup.0;
    let text = verse.text;
    let (joined, from) = line_of(&segments);
    let own = if segments.is_empty() { &text } else { &joined };
    let lengths = verse_measures(&chapter, own);
    let place = StoredValue::new(chapter_place(&chapter).to_string());
    let metric = Memo::new(move |_| {
        place.with_value(|place| s.metres.with(|metres| metres.as_ref() == Some(place)))
    });
    let turn_lengths = move || {
        s.metres
            .set((!metric.get_untracked()).then(|| place.get_value()));
    };
    let (places, people, things) = (verse.places, verse.people, verse.things);
    let open = place_sheet::open_place(s);
    let open_person = person_sheet::open_person(s);
    let open_thing = thing_sheet::open_thing(s);
    // A verse renders again when the chip turns or, if it has a length, when
    // the lengths do: one closure per verse.
    let line = move || {
        // With Čísla on a word belongs to its number.
        let numbers = !segments.is_empty() && s.numbers.get();
        let lengths: &[Measure] = if numbers { &[] } else { &lengths };
        let marks = Marks {
            places: &places,
            people: &people,
            things: if numbers { &[] } else { &things },
            open,
            open_person,
            open_thing,
            lengths,
            metric: !lengths.is_empty() && metric.get(),
        };
        if segments.is_empty() {
            return marked(&text, 0, marks);
        }
        segments
            .iter()
            .zip(&from)
            .enumerate()
            .map(|(token, (segment, from))| {
                inline_view(number, token, (segment, *from), (numbers, marks), active)
            })
            .collect_view()
            .into_any()
    };
    let on_click = move |ev: web_sys::MouseEvent| {
        if text_selected() || tapped(&ev, NOTE) {
            return;
        }
        // A place name opens its sheet, never a word's or the verse's (#1048).
        if let Some(number) = place_sheet::tapped_place(&ev) {
            ev.stop_propagation();
            place_sheet::open(s, number);
            return;
        }
        if let Some(person) = person_sheet::tapped_person(&ev) {
            ev.stop_propagation();
            person_sheet::open(s, person);
            return;
        }
        if let Some(thing) = thing_sheet::tapped_thing(&ev) {
            ev.stop_propagation();
            thing_sheet::open(s, thing);
            return;
        }
        if tapped(&ev, MEASURE) {
            ev.stop_propagation();
            turn_lengths();
            return;
        }
        let word = tapped_word(s, &ev);
        if let Some(on_tap) = on_tap {
            on_tap.run(word.is_some());
        }
        if let Some(word) = word {
            ev.stop_propagation();
            word_sheet::open(s, word);
        }
    };
    let on_key = move |ev: web_sys::KeyboardEvent| {
        if !matches!(ev.key().as_str(), "Enter" | " ") {
            return;
        }
        if let Some(number) = place_sheet::tapped_place(&ev) {
            ev.prevent_default();
            place_sheet::open(s, number);
            return;
        }
        if let Some(person) = person_sheet::tapped_person(&ev) {
            ev.prevent_default();
            person_sheet::open(s, person);
            return;
        }
        if let Some(thing) = thing_sheet::tapped_thing(&ev) {
            ev.prevent_default();
            thing_sheet::open(s, thing);
            return;
        }
        if tapped(&ev, MEASURE) {
            ev.prevent_default();
            turn_lengths();
            return;
        }
        if let Some(word) = tapped_word(s, &ev) {
            ev.prevent_default();
            word_sheet::open(s, word);
        }
    };
    view! {
        <div class=class data-kind=kind on:click=on_click on:keydown=on_key>
            {before}
            <p class="study-line">{lead.map(|lead| lead())}{line}</p>
            {after}
        </div>
    }
}

/// "Čísla": the numbers after the words, kept per device. Only while the text
/// on screen has some.
#[component]
pub(super) fn NumbersChip(s: Study, shown: Memo<bool>) -> impl IntoView {
    let toggle = move |_| {
        let on = !s.numbers.get_untracked();
        session::set_persistent(KEY_NUMBERS, if on { "1" } else { "0" });
        s.numbers.set(on);
    };
    view! {
        <Show when=move || shown.get()>
            <button
                type="button"
                class="ws-button study-chip"
                data-role="study-numbers"
                aria-pressed=move || if s.numbers.get() { "true" } else { "false" }
                on:click=toggle
            >
                "Čísla"
            </button>
        </Show>
    }
}
