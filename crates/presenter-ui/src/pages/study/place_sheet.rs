//! The Bible place sheet (#1048, mockup `docs/mockups/study-places-v1.html`): a
//! place name tapped in the text opens its map, how sure its location is, the
//! dataset's facts in Slovak, a Wikimedia photo with its author and the other
//! verses naming it. URL `s=miesto-a0a52ec`, so Back closes it and a link
//! opens it again. Nothing here is written by an AI: every line is the
//! OpenBible.info data, put into Slovak by the generator's fixed templates.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::place_map::{MapPlace, PlaceMap};
use super::scroll::ScrollPlan;
use super::sheet::Sheet;
use super::{nav, reader, study_error, Study};
use crate::api::sermons::is_not_found;
use crate::api::study::{load_place, PlaceDetail};
use crate::state::study::{place_id, place_number, StudyRoute, StudySheet};
use crate::state::study_places::{
    hidden_place_verses, place_subtitle, place_verse_spot, spot_label, Spot, FIRST_PLACE_VERSES,
};

const PLACE: &str = "[data-role=\"bible-place\"]";

#[derive(Debug, Clone, PartialEq)]
enum Loaded {
    Loading,
    Ready(Box<PlaceDetail>),
    Missing,
    Failed(String),
}

impl Loaded {
    fn marker(&self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Ready(_) => "ready",
            Self::Missing => "missing",
            Self::Failed(_) => "error",
        }
    }
}

/// The place an event landed on.
pub(super) fn tapped_place(ev: &web_sys::Event) -> Option<u32> {
    let target = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let place = target.closest(PLACE).ok()??;
    place_number(&place.get_attribute("data-place")?)
}

/// A tap on a place name. The sheet in the way goes, or Back would land on it.
pub(super) fn open(s: Study, number: u32) {
    let reading = untrack(|| s.place().is_some());
    if reading && !reader::chapter_settled_untracked(s) {
        return;
    }
    let route = s.route.get_untracked();
    let next = route.clone().with_sheet(Some(StudySheet::Place(number)));
    if route.sheet.is_some() {
        nav::replace(s, next.with_verses(None));
    } else {
        nav::open_sheet(s, next);
    }
}

/// The place sheet open on the route, for the marks' highlight.
pub(super) fn open_place(s: Study) -> Memo<Option<u32>> {
    Memo::new(move |_| {
        s.route.with(|route| match route.sheet {
            Some(StudySheet::Place(number)) => Some(number),
            _ => None,
        })
    })
}

/// "2 Samuelova 8:1" (a psalm's title: "Žalmy 60:1-3"), as the reader's
/// translation names the book. The server already numbered the verse as this
/// translation does (#1052).
fn verse_label(s: Study, translation: &str, book: &str, at: Spot) -> String {
    let name = s
        .structures
        .with(|map| {
            map.get(translation)
                .and_then(|structure| structure.book(book))
                .map(|found| found.name.clone())
        })
        .unwrap_or_else(|| book.to_string());
    format!("{name} {}", spot_label(at))
}

fn open_verse(s: Study, translation: &str, book: &str, (chapter, first, last): Spot) {
    nav::go(
        s,
        StudyRoute::reader(translation, book, chapter).with_verses(Some((first, last))),
        ScrollPlan::Verse(first),
    );
}

fn verses_view(s: Study, detail: &PlaceDetail, everything: RwSignal<bool>) -> impl IntoView {
    let translation = s
        .route
        .with(|route| route.translation.clone())
        .unwrap_or_default();
    let total = detail.verses.len();
    let verses = detail.verses.clone();
    move || {
        let shown = if everything.get() {
            total
        } else {
            FIRST_PLACE_VERSES
        };
        let hidden = hidden_place_verses(total, shown);
        let chips = verses
            .iter()
            .take(shown)
            .map(|verse| {
                let (book, at) = (verse.book_code.clone(), place_verse_spot(verse));
                let label = verse_label(s, &translation, &book, at);
                let translation = translation.clone();
                view! {
                    <button
                        type="button"
                        class="study-place__verse"
                        data-role="place-verse"
                        on:click=move |_| open_verse(s, &translation, &book, at)
                    >
                        {label}
                    </button>
                }
            })
            .collect_view();
        let more = (hidden > 0).then(|| {
            view! {
                <button
                    type="button"
                    class="study-place__verse"
                    data-role="place-verses-more"
                    on:click=move |_| everything.set(true)
                >
                    {format!("+ {hidden}")}
                </button>
            }
        });
        view! {
            {chips}
            {more}
        }
    }
}

fn detail_view(s: Study, detail: &PlaceDetail) -> impl IntoView {
    let everything = RwSignal::new(false);
    let map = detail.lonlat.map(|[lon, lat]| MapPlace {
        name: detail.name.clone(),
        lat,
        lon,
        sure: detail.sure == Some(true),
        radius: detail.radius,
    });
    let located = map.is_some();
    let confidence = detail.sure.map(|sure| {
        let (class, text) = if sure {
            (
                "study-place__conf study-place__conf--sure",
                "\u{25cf} poloha istá",
            )
        } else {
            (
                "study-place__conf study-place__conf--unsure",
                "\u{25cf} poloha neistá",
            )
        };
        view! {
            <span class=class data-role="place-confidence" data-sure=sure.to_string()>
                {text}
            </span>
        }
    });
    let facts = detail
        .facts
        .iter()
        .map(|fact| view! { <li data-sure=fact.sure.to_string()>{fact.text.clone()}</li> })
        .collect_view();
    let photo = detail.photos.first().cloned().map(|photo| {
        let today = detail.today.clone();
        view! {
            <div class="study-place__photo" data-role="place-photo">
                <img src=photo.url alt=photo.caption.clone() loading="lazy" />
                <div>
                    {today.map(|today| view! { <p>"Dnes: " <b>{today}</b></p> })}
                    <a
                        class="study-place__credit"
                        data-role="place-photo-credit"
                        href=photo.page
                        target="_blank"
                        rel="noopener"
                    >
                        {format!("Foto: {}, Wikimedia Commons", photo.credit)}
                    </a>
                </div>
            </div>
        }
    });
    view! {
        <p class="study-place__kind" data-role="place-kind">
            {place_subtitle(&detail.kind, detail.verses.len())}
        </p>
        {map.map(|place| view! { <PlaceMap place=place /> })}
        {(!located).then(|| view! {
            <p class="study-sheet__hint" data-role="place-unknown">"Poloha miesta nie je známa."</p>
        })}
        {confidence}
        <ul class="study-place__facts" data-role="place-facts">{facts}</ul>
        {photo}
        <div class="study-place__verses" data-role="place-verses">
            {verses_view(s, detail, everything)}
        </div>
        <p class="study-place__source" data-role="place-source">
            {format!("Zdroj polohy: {}", detail.source)}
        </p>
    }
}

#[component]
pub(super) fn PlaceSheet(s: Study, number: u32) -> impl IntoView {
    let loaded = RwSignal::new(Loaded::Loading);
    let id = place_id(number);
    // The verses come numbered as the translation being read does (#1052):
    // another translation asks again, another verse does not.
    let translation = Memo::new(move |_| {
        s.route
            .with(|route| route.translation.clone())
            .unwrap_or_default()
    });
    Effect::new({
        let id = id.clone();
        move |_| {
            s.retry.track();
            let asked = translation.get();
            // Chips numbered for another translation never stay on screen.
            loaded.set(Loaded::Loading);
            let id = id.clone();
            leptos::task::spawn_local(async move {
                let answer = match load_place(&id, &asked).await {
                    Ok(detail) => Loaded::Ready(Box::new(detail)),
                    Err(err) if is_not_found(&err) => Loaded::Missing,
                    Err(err) => Loaded::Failed(study_error(&err)),
                };
                // The sheet may be gone (Back during the read), and only the
                // translation still read may land.
                if translation.try_get_untracked().as_deref() == Some(asked.as_str()) {
                    let _ = loaded.try_set(answer);
                }
            });
        }
    });
    let title = Signal::derive(move || {
        loaded.with(|held| match held {
            Loaded::Ready(detail) => detail.name.clone(),
            _ => "Miesto".to_string(),
        })
    });
    let state = Signal::derive(move || loaded.with(Loaded::marker));
    let body = move || {
        loaded.with(|held| match held {
            Loaded::Loading => view! {
                <p class="study-sheet__hint" data-role="place-loading">"Načítava sa\u{2026}"</p>
            }
            .into_any(),
            Loaded::Missing => view! {
                <p class="study-sheet__hint" data-role="place-missing">"Toto miesto sa nenašlo."</p>
            }
            .into_any(),
            Loaded::Failed(message) => {
                let message = message.clone();
                view! {
                    <div class="study-error" data-role="place-error" role="alert">
                        <p>{message}</p>
                        <button
                            type="button"
                            class="study-button"
                            data-role="study-retry"
                            on:click=move |_| s.retry.update(|n| *n = n.wrapping_add(1))
                        >
                            "Skúsiť znova"
                        </button>
                    </div>
                }
                .into_any()
            }
            Loaded::Ready(detail) => detail_view(s, detail).into_any(),
        })
    };
    view! {
        <Sheet s=s role="place-sheet" title=title modal=true state=state>
            <div class="study-place" data-place=id>{body}</div>
        </Sheet>
    }
}
