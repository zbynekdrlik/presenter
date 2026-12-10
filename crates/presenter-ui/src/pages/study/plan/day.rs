//! One day of the reading plan (#1067): ← all days, ◀ ▶ the day before and
//! after, "▶ Počúvať deň", then every passage under its heading (the Gospel's
//! name + reference as the plan names it, a tag when it is read in another
//! translation than the plan's), its verses below.
//!
//! Settle marker: `plan-day[data-day][data-state=loading|ready|error]` once
//! every chapter the day needs answered.
//!
//! While the day is read aloud the VERSE read is marked (`data-reading=now`)
//! and kept in view (#1067). A tap on a verse reads the day from that verse
//! on; a hold opens the verse sheet over that chapter in the reader, as a
//! hold on a reader verse does (owner 10.12.2026).

use std::collections::HashMap;

use leptos::prelude::*;
use presenter_core::bible::reading_plan::{BoundPassage, BoundPlan};
use presenter_core::bible::sermon::translation_short_code;
use wasm_bindgen::JsCast;

use super::super::audio::{
    follow_paused, play_day, play_day_from_verse, reading_passage, reading_verse,
    translation_unavailable,
};
use super::super::long_press::LongPress;
use super::super::scroll::ScrollPlan;
use super::super::{nav, study_error, Study};
use super::open;
use crate::api::study::load_chapter;
use crate::state::reading_plan::{day_title, find_day, play_items, step_day, week_of, PlayItem};
use crate::state::study::{chapter_key, StudyRoute, StudySheet, StudyVerse};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Text {
    Loading,
    Ready(Vec<StudyVerse>),
    Failed(String),
}

/// The day's chapters by `chapter_key`, the order they are needed in.
fn needed(plan: &BoundPlan, number: u16) -> Vec<(String, String, u16)> {
    let Some(day) = find_day(plan, number) else {
        return Vec::new();
    };
    let mut seen = Vec::new();
    for passage in &day.passages {
        let (Some(translation), Some(book)) = (&passage.translation, &passage.book_code) else {
            continue;
        };
        for range in &passage.chapters {
            let place = (translation.clone(), book.clone(), range.chapter);
            if !seen.contains(&place) {
                seen.push(place);
            }
        }
    }
    seen
}

fn fetch(s: Study, texts: RwSignal<HashMap<String, Text>>, place: (String, String, u16)) {
    let (translation, book, chapter) = place;
    let key = chapter_key(&translation, &book, chapter);
    if let Some(text) = s.cache.try_update_value(|cache| cache.get(&key)).flatten() {
        texts.update(|map| {
            map.insert(key, Text::Ready(text.verses));
        });
        return;
    }
    texts.update(|map| {
        map.insert(key.clone(), Text::Loading);
    });
    leptos::task::spawn_local(async move {
        let answer = load_chapter(&translation, &book, chapter).await;
        let text = match answer {
            Ok(text) => {
                if !text.verses.is_empty() {
                    s.cache
                        .update_value(|cache| cache.put(key.clone(), text.clone()));
                }
                Text::Ready(text.verses)
            }
            Err(err) => Text::Failed(study_error(&err)),
        };
        // The day may be gone (another day, another view): nothing to land on.
        let _ = texts.try_update(|map| map.insert(key, text));
    });
}

/// `<plan>:<day>`: names the day being read aloud.
pub(super) fn reading_key(plan: &BoundPlan, number: u16) -> String {
    format!("{}:{number}", plan.id)
}

/// ‹ Všetky dni · ◀ ▶ (the day before / after, if the plan has it).
#[component]
fn DayBar(s: Study, previous: Option<u16>, next: Option<u16>) -> impl IntoView {
    view! {
        <nav class="study-plan__bar">
            <button type="button" class="study-plan__nav" data-role="plan-all-days" on:click=move |_| open(s, None)>
                "\u{2039} Všetky dni"
            </button>
            <span class="study-plan__grow"></span>
            <button
                type="button"
                class="study-plan__nav"
                data-role="plan-day-prev"
                aria-label="Predchádzajúci deň"
                disabled=previous.is_none()
                on:click=move |_| open(s, previous)
            >
                "\u{25C0}"
            </button>
            <button
                type="button"
                class="study-plan__nav"
                data-role="plan-day-next"
                aria-label="Nasledujúci deň"
                disabled=next.is_none()
                on:click=move |_| open(s, next)
            >
                "\u{25B6}"
            </button>
        </nav>
    }
}

/// "▶ Počúvať deň", disabled with its reason when the day cannot be read aloud
/// (no dead button).
#[component]
fn ListenButton(s: Study, key: String, items: Vec<PlayItem>) -> impl IntoView {
    let codes: Vec<String> = items.iter().map(|item| item.translation.clone()).collect();
    let why = move || {
        if codes.is_empty() {
            return Some("Tento deň sa nedá čítať nahlas".to_string());
        }
        codes
            .iter()
            .find_map(|code| translation_unavailable(s, code))
    };
    let blocked = why.clone();
    view! {
        <button
            type="button"
            class="study-button study-plan__listen"
            data-role="plan-listen"
            disabled=move || blocked().is_some()
            on:click=move |_| {
                play_day(s, key.clone(), items.clone());
            }
        >
            "\u{25B6} Počúvať deň"
        </button>
        {move || {
            why().map(|why| view! { <p class="study-plan__note" data-role="plan-listen-why">{why}</p> })
        }}
    }
}

/// The day's chapters, all asked at once; `ready` once every one answered.
fn day_texts(
    s: Study,
    plan: &BoundPlan,
    number: u16,
) -> (
    RwSignal<HashMap<String, Text>>,
    Memo<&'static str>,
    Vec<(String, String, u16)>,
) {
    let texts = RwSignal::new(HashMap::<String, Text>::new());
    let places = needed(plan, number);
    for place in places.clone() {
        fetch(s, texts, place);
    }
    let keys: Vec<String> = places
        .iter()
        .map(|(translation, book, chapter)| chapter_key(translation, book, *chapter))
        .collect();
    let state = Memo::new(move |_| {
        texts.with(|map| {
            let states: Vec<_> = keys.iter().map(|key| map.get(key)).collect();
            if states
                .iter()
                .any(|text| matches!(text, Some(Text::Failed(_))))
            {
                "error"
            } else if states
                .iter()
                .all(|text| matches!(text, Some(Text::Ready(_))))
            {
                "ready"
            } else {
                "loading"
            }
        })
    });
    (texts, state, places)
}

#[component]
pub(super) fn PlanDayView(s: Study, plan: BoundPlan, number: u16) -> impl IntoView {
    let Some(day) = find_day(&plan, number).cloned() else {
        return view! {
            <p class="study-plan__note" data-role="plan-day-missing">
                "Taký deň plán nemá."
            </p>
            <button type="button" class="study-button" data-role="plan-all-days" on:click=move |_| open(s, None)>
                "Všetky dni"
            </button>
        }
        .into_any();
    };
    let (texts, state, places) = day_texts(s, &plan, number);
    let retry = move |_| {
        for place in places.clone() {
            let key = chapter_key(&place.0, &place.1, place.2);
            if texts.with_untracked(|map| matches!(map.get(&key), Some(Text::Failed(_)))) {
                fetch(s, texts, place);
            }
        }
    };
    let week =
        week_of(&plan, number).map(|week| format!("Týždeň {} · {}", week.week, week.speaker));
    let key = reading_key(&plan, number);
    let plan_translation = plan.translation.clone();
    let view_ref = NodeRef::<leptos::html::Div>::new();
    follow_reading(s, key.clone(), view_ref);
    let title = day_title(&day);
    let items = play_items(&day);
    let day_items = StoredValue::new(items.clone());
    let passages = day
        .passages
        .into_iter()
        .enumerate()
        .map(|(index, passage)| {
            let place = PassagePlace {
                s,
                key: key.clone(),
                index,
                items: day_items,
            };
            view! {
                <Passage passage=passage texts=texts plan_translation=plan_translation.clone() place=place />
            }
        })
        .collect_view();
    view! {
        <div class="study-plan__day-view" data-role="plan-day" data-day=number data-state=state node_ref=view_ref>
            <DayBar s=s previous=step_day(&plan, number, -1) next=step_day(&plan, number, 1) />
            <h1 class="study-plan__title" data-role="plan-day-title">{title}</h1>
            {week.map(|text| view! { <p class="study-plan__week-topic">{text}</p> })}
            <ListenButton s=s key=key items=items />
            {move || {
                (state.get() == "error")
                    .then(|| {
                        view! {
                            <div class="study-error" role="alert">
                                <p>"Text sa nepodarilo načítať."</p>
                                <button type="button" class="study-button" data-role="plan-day-retry" on:click=retry.clone()>
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
            {passages}
        </div>
    }
    .into_any()
}

/// The verse being read comes into view (#1067: a long passage read on
/// below the screen), unless it is on screen already or the reader touched or
/// scrolled the page in the last 10 s.
fn follow_reading(s: Study, key: String, view: NodeRef<leptos::html::Div>) {
    Effect::new(move |_| {
        let Some((passage, chapter, verse)) = reading_verse(s, &key) else {
            return;
        };
        if follow_paused(s) {
            return;
        }
        let Some(view) = view.get_untracked() else {
            return;
        };
        let Some(found) = verse_node(&view, passage, chapter, verse) else {
            return;
        };
        let frame = view
            .closest("[data-role=\"study-plan\"]")
            .ok()
            .flatten()
            .map(|scroller| scroller.get_bounding_client_rect());
        let rect = found.get_bounding_client_rect();
        let (top, bottom) = frame.map_or_else(
            || {
                let height = web_sys::window()
                    .and_then(|window| window.inner_height().ok())
                    .and_then(|value| value.as_f64())
                    .unwrap_or(0.0);
                (0.0, height)
            },
            |frame| (frame.top(), frame.bottom()),
        );
        if rect.top() >= top && rect.bottom() <= bottom - 24.0 {
            return;
        }
        let options = web_sys::ScrollIntoViewOptions::new();
        options.set_block(web_sys::ScrollLogicalPosition::Center);
        options.set_behavior(web_sys::ScrollBehavior::Smooth);
        found.scroll_into_view_with_scroll_into_view_options(&options);
    });
}

/// A verse of the day's `passage` (the same verse may sit in two passages).
fn verse_node(
    view: &web_sys::HtmlDivElement,
    passage: usize,
    chapter: u16,
    verse: u16,
) -> Option<web_sys::Element> {
    let sections = view
        .query_selector_all("[data-role=\"plan-passage\"]")
        .ok()?;
    let section = sections
        .item(u32::try_from(passage).ok()?)?
        .dyn_into::<web_sys::Element>()
        .ok()?;
    let selector =
        format!("[data-role=\"plan-verse\"][data-chapter=\"{chapter}\"][data-verse=\"{verse}\"]");
    section.query_selector(&selector).ok().flatten()
}

/// Which passage of which day a verse belongs to: what its mark, tap and
/// hold need.
#[derive(Clone)]
struct PassagePlace {
    s: Study,
    key: String,
    index: usize,
    items: StoredValue<Vec<PlayItem>>,
}

impl PassagePlace {
    /// The day from this verse on (inside the tap: the element unlocks here).
    fn read_from(&self, translation: &str, chapter: u16, verse: u16) {
        if translation_unavailable(self.s, translation).is_some() {
            return;
        }
        let items = self.items.get_value();
        play_day_from_verse(self.s, self.key.clone(), items, self.index, chapter, verse);
    }
}

/// A hold on a plan verse: the verse sheet over that verse in the reader
/// (its actions all work on the reader's chapter); Back closes it, Back again
/// returns to the day. The day's reading goes on.
fn open_verse_sheet(s: Study, translation: &str, book: &str, chapter: u16, verse: u16) {
    let route = StudyRoute::reader(translation, book, chapter).with_verses(Some((verse, verse)));
    super::super::reader::long_press_opened();
    nav::go(s, route, ScrollPlan::Verse(verse));
    let shown = s.route.get_untracked();
    nav::open_sheet(s, shown.with_sheet(Some(StudySheet::Actions)));
}

/// One verse of a plan passage: number + text (the plan view hosts no word or
/// place sheet), marked while read; a tap reads from it, a hold opens its sheet.
#[component]
fn PlanVerse(
    place: PassagePlace,
    translation: String,
    book: String,
    chapter: u16,
    verse: StudyVerse,
) -> impl IntoView {
    let number = verse.verse;
    let s = place.s;
    let press = LongPress::new();
    let index = place.index;
    let mark_key = place.key.clone();
    let marked =
        move || (reading_verse(s, &mark_key) == Some((index, chapter, number))).then_some("now");
    let (hold_translation, hold_book) = (translation.clone(), book.clone());
    let hold = move || open_verse_sheet(s, &hold_translation, &hold_book, chapter, number);
    let hold_menu = hold.clone();
    view! {
        <p
            class="study-plan__verse"
            data-role="plan-verse"
            data-chapter=chapter
            data-verse=number
            data-reading=marked
            on:pointerdown=move |ev| press.begin(&ev, hold.clone())
            on:pointermove=move |ev| press.moved(&ev)
            on:pointerup=move |_| press.cancel()
            on:pointercancel=move |_| press.cancel()
            on:contextmenu=move |ev| press.context_menu(&ev, hold_menu.clone())
            on:click=move |_| {
                if press.take_fired() {
                    return;
                }
                place.read_from(&translation, chapter, number);
            }
        >
            <b>{number}</b>
            " "
            {verse.text}
        </p>
    }
}

#[component]
fn Passage(
    passage: BoundPassage,
    texts: RwSignal<HashMap<String, Text>>,
    plan_translation: String,
    place: PassagePlace,
) -> impl IntoView {
    let (s, index) = (place.s, place.index);
    let passage_key = place.key.clone();
    let reading = move || (reading_passage(s, &passage_key) == Some(index)).then_some("now");
    let tag = passage
        .translation
        .as_deref()
        .filter(|code| *code != plan_translation)
        .map(|code| translation_short_code(code).to_string());
    let many_chapters = passage
        .chapters
        .windows(2)
        .any(|pair| pair[0].chapter != pair[1].chapter);
    let body = match (passage.translation.clone(), passage.book_code.clone()) {
        (Some(translation), Some(book)) => passage
            .chapters
            .iter()
            .enumerate()
            .map(|(index, range)| {
                let key = chapter_key(&translation, &book, range.chapter);
                let range = *range;
                let new_chapter = many_chapters
                    && (index == 0 || passage.chapters[index - 1].chapter != range.chapter);
                let (place, translation, book) = (place.clone(), translation.clone(), book.clone());
                let verses = move || {
                    texts.with(|map| match map.get(&key) {
                        Some(Text::Ready(verses)) => verses
                            .iter()
                            .filter(|v| (range.verse_start..=range.verse_end).contains(&v.verse))
                            .map(|v| {
                                view! {
                                    <PlanVerse
                                        place=place.clone()
                                        translation=translation.clone()
                                        book=book.clone()
                                        chapter=range.chapter
                                        verse=v.clone()
                                    />
                                }
                            })
                            .collect_view()
                            .into_any(),
                        Some(Text::Failed(_)) => ().into_any(),
                        _ => view! { <p class="study-plan__note">"Načítavam…"</p> }.into_any(),
                    })
                };
                view! {
                    {new_chapter.then(|| view! { <h3 class="study-plan__chapter">{format!("Kapitola {}", range.chapter)}</h3> })}
                    {verses}
                }
            })
            .collect_view()
            .into_any(),
        _ => view! {
            <p class="study-plan__note" data-role="plan-passage-missing">
                "Tento text nie je v nainštalovaných prekladoch."
            </p>
        }
        .into_any(),
    };
    view! {
        <section class="study-plan__passage" data-role="plan-passage" data-reading=reading>
            <h2 class="study-plan__passage-title">
                <span data-role="plan-passage-title">{passage.label.clone()}</span>
                {tag.map(|tag| view! { <span class="study-plan__tag" data-role="plan-passage-translation">{tag}</span> })}
            </h2>
            {body}
        </section>
    }
}
