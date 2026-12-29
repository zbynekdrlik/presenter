//! A list of passages read and listened to like a reading-plan day (#1067),
//! shared by the plan's day and a bookmark folder (#1070): every passage under
//! its heading (its label + a translation tag), its verses below, and
//! "▶ Počúvať …", which reads the passages' ranges one after another over the
//! #1051 chapter recordings (`audio/playlist.rs`, one player).
//!
//! The text comes through the ONE chapter read (`load_chapter`) and the page's
//! `ChapterCache`. While the list is read aloud the VERSE read is marked
//! (`data-reading=now`) and kept in view. A tap on a verse reads the list from
//! that verse on; a hold opens the verse sheet over that chapter in the reader,
//! as a hold on a reader verse does (owner 10.12.2026).
//!
//! The roles carry the list's prefix (`plan-verse`, `folder-verse`), so
//! `/ui/usage` counts each list's controls on their own.

use presenter_api::study::reading::Verse;
use std::collections::HashMap;

use leptos::prelude::*;
use presenter_core::bible::reading_plan::BoundPassage;
use presenter_core::bible::sermon::translation_short_code;
use wasm_bindgen::JsCast;

use super::audio::{
    follow_paused, play_day, play_day_from_verse, reading_passage, reading_verse,
    translation_unavailable,
};
use super::long_press::LongPress;
use super::scroll::ScrollPlan;
use super::{nav, study_error, Study};
use crate::api::chapter::load_chapter;
use crate::components::icon::{self, icon};
use crate::state::bible_translations::REMOTE;
use crate::state::reading_plan::{readable_items, PlayItem};
use crate::state::study::{chapter_key, StudyRoute, StudySheet};

/// What differs between the lists: the roles' prefix and the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ListCopy {
    /// `plan` / `folder`: every role is `<prefix>-…`.
    pub prefix: &'static str,
    /// The listen button: "▶ Počúvať deň".
    pub listen: &'static str,
    /// Why nothing of the list can be read aloud (no readable passage).
    pub nothing: &'static str,
}

impl ListCopy {
    fn role(self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Text {
    Loading,
    Ready(Vec<Verse>),
    Failed(String),
}

type Place = (String, String, u16);

/// The chapters the passages need, in the order they are needed.
fn needed(passages: &[BoundPassage]) -> Vec<Place> {
    let mut seen = Vec::new();
    for passage in passages {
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

/// The list's chapter texts, all asked at once; `state` is `ready` once every
/// one answered (`error` when one failed — [`Texts::retry`] asks it again).
#[derive(Clone, Copy)]
pub(super) struct Texts {
    map: RwSignal<HashMap<String, Text>>,
    pub state: Memo<&'static str>,
    places: StoredValue<Vec<Place>>,
}

impl Texts {
    pub(super) fn load(s: Study, passages: &[BoundPassage]) -> Self {
        let map = RwSignal::new(HashMap::<String, Text>::new());
        let places = needed(passages);
        for place in places.clone() {
            fetch(s, map, place);
        }
        let keys: Vec<String> = places
            .iter()
            .map(|(translation, book, chapter)| chapter_key(translation, book, *chapter))
            .collect();
        let state = Memo::new(move |_| {
            map.with(|map| {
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
        Self {
            map,
            state,
            places: StoredValue::new(places),
        }
    }

    /// Asks again every chapter that failed.
    pub(super) fn retry(self, s: Study) {
        for place in self.places.get_value() {
            let key = chapter_key(&place.0, &place.1, place.2);
            if self
                .map
                .with_untracked(|map| matches!(map.get(&key), Some(Text::Failed(_))))
            {
                fetch(s, self.map, place);
            }
        }
    }
}

fn fetch(s: Study, texts: RwSignal<HashMap<String, Text>>, place: Place) {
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
        // The list may be gone (another day, another view): nothing to land on.
        let _ = texts.try_update(|map| map.insert(key, text));
    });
}

/// The items the page can read aloud: a translation it cannot read (the NLT,
/// no key) is left out; `Err` = the reason when nothing is left.
pub(super) fn listenable(
    s: Study,
    items: &[PlayItem],
    nothing: &str,
) -> Result<Vec<PlayItem>, String> {
    if items.is_empty() {
        return Err(nothing.to_string());
    }
    // The reason shown names what blocks the page first (no key, the settings
    // still loading), not the NLT that is never read anyway.
    let mut reason: Option<String> = None;
    let kept = readable_items(items, |code| {
        let why = translation_unavailable(s, code);
        let readable = why.is_none();
        if why.is_some() && (reason.is_none() || !REMOTE.contains(&code)) {
            reason = why;
        }
        readable
    });
    if kept.is_empty() {
        Err(reason.unwrap_or_else(|| nothing.to_string()))
    } else {
        Ok(kept)
    }
}

/// "▶ Počúvať …", off with its reason when nothing of the list can be read
/// aloud (no dead button); a note when some passages are left out.
/// `plan_day` = the reading-plan day the list is (none for a folder).
#[component]
pub(super) fn ListenButton(
    s: Study,
    copy: ListCopy,
    key: String,
    items: Vec<PlayItem>,
    #[prop(optional)] plan_day: Option<u16>,
) -> impl IntoView {
    let items = StoredValue::new(items);
    let readable = move || items.with_value(|items| listenable(s, items, copy.nothing));
    let skipped = move || {
        let all = items.with_value(Vec::len);
        readable().is_ok_and(|kept| kept.len() < all)
    };
    let blocked = readable;
    view! {
        <button
            type="button"
            class="ws-button ws-main study-plan__listen"
            data-role=copy.role("listen")
            disabled=move || blocked().is_err()
            on:click=move |_| {
                if let Ok(kept) = readable() {
                    play_day(s, key.clone(), kept, plan_day);
                }
            }
        >
            {icon(icon::PLAY)}
            <span>{copy.listen}</span>
        </button>
        {move || {
            readable()
                .err()
                .map(|why| {
                    view! { <p class="study-plan__note" data-role=copy.role("listen-why")>{why}</p> }
                })
        }}
        {move || {
            skipped()
                .then(|| {
                    view! {
                        <p class="study-plan__note" data-role=copy.role("listen-skipped")>
                            "Niektoré miesta sa nedajú čítať nahlas — preskočia sa."
                        </p>
                    }
                })
        }}
    }
}

/// The verse being read comes into view (#1067: a long passage read on
/// below the screen), unless it is on screen already or the reader touched or
/// scrolled the page in the last 10 s.
pub(super) fn follow_reading(
    s: Study,
    copy: ListCopy,
    key: String,
    view: NodeRef<leptos::html::Div>,
) {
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
        let Some(found) = verse_node(&view, copy, passage, chapter, verse) else {
            return;
        };
        let frame = view
            .closest(".study-plan")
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

/// A verse of the list's `passage` (the same verse may sit in two passages).
fn verse_node(
    view: &web_sys::HtmlDivElement,
    copy: ListCopy,
    passage: usize,
    chapter: u16,
    verse: u16,
) -> Option<web_sys::Element> {
    let sections = view
        .query_selector_all(&format!("[data-role=\"{}\"]", copy.role("passage")))
        .ok()?;
    let section = sections
        .item(u32::try_from(passage).ok()?)?
        .dyn_into::<web_sys::Element>()
        .ok()?;
    let selector = format!(
        "[data-role=\"{}\"][data-chapter=\"{chapter}\"][data-verse=\"{verse}\"]",
        copy.role("verse")
    );
    section.query_selector(&selector).ok().flatten()
}

/// Which passage of which list a verse belongs to: what its mark, tap and
/// hold need.
#[derive(Clone)]
struct PassagePlace {
    s: Study,
    copy: ListCopy,
    key: String,
    index: usize,
    items: StoredValue<Vec<PlayItem>>,
    /// The reading-plan day the list is (none for a folder).
    plan_day: Option<u16>,
}

impl PassagePlace {
    /// The list from this verse on (inside the tap: the element unlocks here).
    fn read_from(&self, translation: &str, chapter: u16, verse: u16) {
        // A tap that cannot read says why (no silent dead tap).
        if let Some(why) = translation_unavailable(self.s, translation) {
            self.s.tell(why);
            return;
        }
        let items = match self
            .items
            .with_value(|items| listenable(self.s, items, self.copy.nothing))
        {
            Ok(items) => items,
            Err(why) => {
                self.s.tell(why);
                return;
            }
        };
        play_day_from_verse(
            self.s,
            self.key.clone(),
            items,
            self.index,
            chapter,
            verse,
            self.plan_day,
        );
    }
}

/// A hold on a list verse: the verse sheet over that verse in the reader
/// (its actions all work on the reader's chapter); Back closes it, Back again
/// returns to the list. The reading goes on.
fn open_verse_sheet(s: Study, translation: &str, book: &str, chapter: u16, verse: u16) {
    let route = StudyRoute::reader(translation, book, chapter).with_verses(Some((verse, verse)));
    super::reader::long_press_opened();
    nav::go(s, route, ScrollPlan::Verse(verse));
    let shown = s.route.get_untracked();
    nav::open_sheet(s, shown.with_sheet(Some(StudySheet::Actions)));
}

/// One verse of a passage: number + text (no word or place sheet here),
/// marked while read; a tap reads from it, a hold opens its sheet.
#[component]
fn ListVerse(
    place: PassagePlace,
    translation: String,
    book: String,
    chapter: u16,
    verse: Verse,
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
            data-role=place.copy.role("verse")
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

/// One passage: its heading (label + a tag when its translation is not the
/// list's `home` one; every passage is tagged without a `home`) and verses.
#[component]
fn Passage(
    passage: BoundPassage,
    texts: Texts,
    home: Option<String>,
    place: PassagePlace,
) -> impl IntoView {
    let (s, index, copy) = (place.s, place.index, place.copy);
    let passage_key = place.key.clone();
    let reading = move || (reading_passage(s, &passage_key) == Some(index)).then_some("now");
    let tag = passage
        .translation
        .as_deref()
        .filter(|code| home.as_deref() != Some(*code))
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
                    texts.map.with(|map| match map.get(&key) {
                        Some(Text::Ready(verses)) => verses
                            .iter()
                            .filter(|v| (range.verse_start..=range.verse_end).contains(&v.verse))
                            .map(|v| {
                                view! {
                                    <ListVerse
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
            <p class="study-plan__note" data-role=copy.role("passage-missing")>
                "Tento text nie je v nainštalovaných prekladoch."
            </p>
        }
        .into_any(),
    };
    view! {
        <section class="study-plan__passage" data-role=copy.role("passage") data-reading=reading>
            <h2 class="study-plan__passage-title">
                <span data-role=copy.role("passage-title")>{passage.label.clone()}</span>
                {tag.map(|tag| view! { <span class="study-plan__tag" data-role=copy.role("passage-translation")>{tag}</span> })}
            </h2>
            {body}
        </section>
    }
}

/// The passages in order. `key` names the list being read aloud (the
/// playlist's), `items` its ranges (`reading_plan::play_items`), `plan_day`
/// the reading-plan day it is (none for a folder: it never goes on).
#[component]
pub(super) fn PassageList(
    s: Study,
    copy: ListCopy,
    key: String,
    passages: Vec<BoundPassage>,
    items: Vec<PlayItem>,
    texts: Texts,
    home: Option<String>,
    #[prop(optional)] plan_day: Option<u16>,
) -> impl IntoView {
    let items = StoredValue::new(items);
    passages
        .into_iter()
        .enumerate()
        .map(|(index, passage)| {
            let place = PassagePlace {
                s,
                copy,
                key: key.clone(),
                index,
                items,
                plan_day,
            };
            view! { <Passage passage=passage texts=texts home=home.clone() place=place /> }
        })
        .collect_view()
}
