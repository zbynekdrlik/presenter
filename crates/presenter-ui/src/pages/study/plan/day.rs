//! One day of the reading plan (#1067): ← all days, ◀ ▶ the day before and
//! after, "▶ Počúvať deň", then every passage under its heading (the Gospel's
//! name + reference as the plan names it, a tag when it is read in another
//! translation than the plan's), its verses below.
//!
//! Settle marker: `plan-day[data-day][data-state=loading|ready|error]` once
//! every chapter the day needs answered.

use std::collections::HashMap;

use leptos::prelude::*;
use presenter_core::bible::reading_plan::{BoundPassage, BoundPlan};
use presenter_core::bible::sermon::translation_short_code;
use wasm_bindgen::JsCast;

use super::super::audio::{follow_paused, play_day, reading_passage, translation_unavailable};
use super::super::{study_error, Study};
use super::open;
use crate::api::study::load_chapter;
use crate::state::reading_plan::{day_title, find_day, play_items, step_day, week_of, PlayItem};
use crate::state::study::{chapter_key, StudyVerse};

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
    let passages = day
        .passages
        .into_iter()
        .enumerate()
        .map(|(index, passage)| {
            let key = key.clone();
            let reading = move || (reading_passage(s, &key) == Some(index)).then_some("now");
            view! {
                <Passage passage=passage texts=texts plan_translation=plan_translation.clone() reading=Signal::derive(reading) />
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

/// The passage being read comes into view when it starts, unless it is on
/// screen already (the reader may be looking further on).
fn follow_reading(s: Study, key: String, view: NodeRef<leptos::html::Div>) {
    Effect::new(move |_| {
        let Some(index) = reading_passage(s, &key) else {
            return;
        };
        if follow_paused(s) {
            return;
        }
        let Some(view) = view.get_untracked() else {
            return;
        };
        let Ok(found) = view.query_selector_all("[data-role=\"plan-passage\"]") else {
            return;
        };
        let Some(section) = found
            .item(u32::try_from(index).unwrap_or(u32::MAX))
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let rect = section.get_bounding_client_rect();
        let height = web_sys::window()
            .and_then(|window| window.inner_height().ok())
            .and_then(|value| value.as_f64())
            .unwrap_or(0.0);
        if rect.top() >= 0.0 && rect.top() < height * 0.6 {
            return;
        }
        let options = web_sys::ScrollIntoViewOptions::new();
        options.set_block(web_sys::ScrollLogicalPosition::Start);
        options.set_behavior(web_sys::ScrollBehavior::Smooth);
        section.scroll_into_view_with_scroll_into_view_options(&options);
    });
}

#[component]
fn Passage(
    passage: BoundPassage,
    texts: RwSignal<HashMap<String, Text>>,
    plan_translation: String,
    reading: Signal<Option<&'static str>>,
) -> impl IntoView {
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
                let verses = move || {
                    texts.with(|map| match map.get(&key) {
                        Some(Text::Ready(verses)) => verses
                            .iter()
                            .filter(|v| (range.verse_start..=range.verse_end).contains(&v.verse))
                            .map(|v| {
                                view! {
                                    <p class="study-plan__verse" data-role="plan-verse" data-verse=v.verse>
                                        <b>{v.verse}</b>
                                        " "
                                        {v.text.clone()}
                                    </p>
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
