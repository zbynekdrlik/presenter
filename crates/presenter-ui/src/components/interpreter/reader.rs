//! The interpreter's OWN reader (#1042, mockup v1 screen 2, ROZHODNUTÉ
//! 6.12.2026: in the right column, never the wall). The whole chapter of a
//! place the guest named, in the main translation until he picks another
//! for himself, the cited verses marked and brought into view; ◀ / ▶ walk
//! the chapters across book bounds (the server's `prev` / `next`). A teal
//! frame and "Len pre teba · na stene sa nič nemení" say it is his alone.
//!
//! State is this device's ([`PlacesModel::reading`]): the wall, the operator
//! and a new place never move it. A newer place shows as a yellow bar with
//! "Otvoriť"; "‹ Miesta" goes back to the list and remembers the verse at the
//! top for "Späť". Nothing here calls a wall route (pinned by the E2E).
//!
//! Settle marker: `data-loaded-for="<translation>:<BOOK>.<chapter>"` +
//! `data-state=loading|ready|missing|error` on `interpreter-reader-text`;
//! only the newest read lands.

use super::places::{place_name, PlacesModel};
use super::show;
use crate::api;
use crate::api::call::call;
use crate::components::icon::{icon, BACK, FORWARD};
use crate::state::interpreter_places::{
    main_first, new_place_banner, newest_key, reader_subtitle, translation_chip, verse_at_top,
    Reading,
};
use leptos::html::Div;
use leptos::prelude::*;
use presenter_api::bible::console::ListTranslations;
use presenter_api::study::reading::{Chapter as ChapterText, ChapterPlace};
use presenter_core::BibleTranslation;
use wasm_bindgen::JsCast;

/// A gap above a landed verse, so it never sits flush on the frame.
const LAND_GAP_PX: i32 = 8;

#[derive(Debug, Clone, PartialEq)]
enum Chapter {
    Loading,
    Ready(ChapterText),
    /// The translation has no such chapter (an empty answer).
    Missing,
    Failed(String),
}

impl Chapter {
    fn state(&self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Ready(_) => "ready",
            Self::Missing => "missing",
            Self::Failed(_) => "error",
        }
    }
}

/// The reader's own signals.
#[derive(Clone, Copy)]
struct ReaderView {
    chapter: RwSignal<Chapter>,
    /// The key of the chapter on screen / being read.
    loaded_for: RwSignal<String>,
    /// Only the newest read may land.
    pending: StoredValue<String>,
    translations: RwSignal<Vec<BibleTranslation>>,
    body: NodeRef<Div>,
}

/// `(verse, offsetTop)` of every verse on screen, in order.
fn verse_offsets(body: &web_sys::HtmlElement) -> Vec<(u16, f64)> {
    let Ok(nodes) = body.query_selector_all("[data-verse]") else {
        return Vec::new();
    };
    (0..nodes.length())
        .filter_map(|index| nodes.item(index))
        .filter_map(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
        .filter_map(|el| {
            let verse = el.get_attribute("data-verse")?.parse::<u16>().ok()?;
            Some((verse, f64::from(el.offset_top())))
        })
        .collect()
}

impl ReaderView {
    fn verse_in_view(self) -> Option<u16> {
        let body = self.body.get_untracked()?;
        verse_at_top(&verse_offsets(&body), f64::from(body.scroll_top()))
    }

    /// Bring `verse` to the top once the chapter is on screen; no verse =
    /// the chapter's top.
    fn land(self, verse: Option<u16>) {
        let body = self.body;
        request_animation_frame(move || {
            let Some(body) = body.try_get_untracked().flatten() else {
                return;
            };
            let top = verse
                .and_then(|verse| {
                    body.query_selector(&format!("[data-verse=\"{verse}\"]"))
                        .ok()
                        .flatten()
                })
                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
                .map_or(0, |el| (el.offset_top() - LAND_GAP_PX).max(0));
            body.set_scroll_top(top);
        });
    }

    fn load(self, reading: Reading) {
        let key = reading.key();
        if self.loaded_for.get_untracked() == key
            && matches!(self.chapter.get_untracked(), Chapter::Ready(_))
        {
            self.land(reading.land_on);
            return;
        }
        self.pending.set_value(key.clone());
        self.loaded_for.set(key.clone());
        self.chapter.set(Chapter::Loading);
        leptos::task::spawn_local(async move {
            let answer = api::chapter::load_chapter(
                &reading.translation,
                &reading.book_code,
                reading.chapter,
            )
            .await;
            if self.pending.try_get_value().as_deref() != Some(key.as_str()) {
                return;
            }
            let chapter = match answer {
                Ok(chapter) if chapter.verses.is_empty() => Chapter::Missing,
                Ok(chapter) => Chapter::Ready(chapter),
                Err(err) => Chapter::Failed(err.to_string()),
            };
            let ready = matches!(chapter, Chapter::Ready(_));
            let _ = self.chapter.try_set(chapter);
            if ready {
                self.land(reading.land_on);
            }
        });
    }
}

/// The book of a neighbouring chapter as this chapter names its own, else the
/// book code (another book: the translation's name is not read just for a
/// button).
fn neighbour_book(place: &ChapterPlace, reading: &Reading, book: &str) -> String {
    if place.book_code == reading.book_code {
        book.to_string()
    } else {
        place.book_code.clone()
    }
}

#[component]
pub fn PlaceReader(model: PlacesModel) -> impl IntoView {
    let view_state = ReaderView {
        chapter: RwSignal::new(Chapter::Loading),
        loaded_for: RwSignal::new(String::new()),
        pending: StoredValue::new(String::new()),
        translations: RwSignal::new(Vec::new()),
        body: NodeRef::new(),
    };
    leptos::task::spawn_local(async move {
        match call(ListTranslations, (), ()).await {
            Ok(list) => {
                let _ = view_state.translations.try_set(list);
            }
            Err(err) => leptos::logging::log!("interpreter: translations read failed: {err:?}"),
        }
    });
    // A new key (place, chapter, translation) reads its chapter.
    // A new target (chapter, translation, verse to land on) reads / lands;
    // "‹ Miesta" storing `left_at` is none.
    Effect::new(move |previous: Option<Option<(String, Option<u16>)>>| {
        let reading = model.reading.get();
        let target = reading.as_ref().map(Reading::target);
        if let Some(reading) = reading {
            if previous.flatten() != target {
                view_state.load(reading);
            }
        }
        target
    });
    let reader = NodeRef::new();
    show(reader);
    let back = move |_| model.close(view_state.verse_in_view());
    view! {
        <section class="interpreter-reader" data-role="interpreter-reader" node_ref=reader>
            <p class="interpreter-reader__own" data-role="interpreter-reader-own">
                <span>"Len pre teba · na stene sa nič nemení"</span>
                <small>"operátor ťa neprepne"</small>
            </p>
            <NewPlaceBar model=model />
            <header class="interpreter-reader__head">
                <button type="button" class="ws-button interpreter-key" data-role="interpreter-reader-back"
                    on:click=back>{icon(BACK)} <span>"Miesta"</span></button>
                <ReaderTitle model=model view_state=view_state />
            </header>
            <TranslationChips model=model view_state=view_state />
            <ReaderText model=model view_state=view_state />
            <ChapterBar model=model view_state=view_state />
        </section>
    }
}

/// "Nové miesto: Rimanom 5:8 · Otvoriť" while he reads another place.
#[component]
fn NewPlaceBar(model: PlacesModel) -> impl IntoView {
    let banner = Memo::new(move |_| {
        let reading = model.reading.get().map_or(0, |r| r.place_id);
        let seen = model.seen.get();
        model
            .items
            .with(|items| new_place_banner(items, reading, seen).cloned())
    });
    view! {
        <Show when=move || banner.with(Option::is_some)>
            <p class="interpreter-reader__new" data-role="interpreter-reader-new">
                <span>"Nové miesto: "<b>{move || banner.with(|p| p.as_ref().map(|p| place_name(&p.label)))}</b></span>
                <button type="button" class="ws-button interpreter-key interpreter-reader__new-open" data-role="interpreter-reader-new-open"
                    on:click=move |_| {
                        if let Some(place) = banner.get_untracked() {
                            model.open_place(&place);
                        } else {
                            model.seen.set(model.items.with_untracked(|items| newest_key(items)));
                        }
                    }>"Otvoriť"</button>
            </p>
        </Show>
    }
}

#[component]
fn ReaderTitle(model: PlacesModel, view_state: ReaderView) -> impl IntoView {
    let title = move || {
        let reading = model.reading.get()?;
        let book = view_state.chapter.with(|chapter| match chapter {
            Chapter::Ready(text) => Some(text.book.clone()),
            _ => None,
        });
        Some(match book {
            Some(book) => format!("{book} {}", reading.chapter),
            None => reading.place_label.clone(),
        })
    };
    let subtitle = move || {
        model.reading.get().map(|r| {
            reader_subtitle(
                r.place_chapter,
                r.chapter,
                r.cited,
                r.guest_translation.as_deref(),
            )
        })
    };
    view! {
        <p class="interpreter-reader__title">
            <span data-role="interpreter-reader-title">{title}</span>
            <small data-role="interpreter-reader-subtitle">{subtitle}</small>
        </p>
    }
}

/// His translation, for him only (every installed one; the main first).
#[component]
fn TranslationChips(model: PlacesModel, view_state: ReaderView) -> impl IntoView {
    let switch = move |code: String| {
        let verse = view_state.verse_in_view();
        model
            .reading
            .update(|r| *r = r.as_ref().map(|r| r.in_translation(&code, verse)));
    };
    view! {
        <div class="interpreter-reader__translations" data-role="interpreter-reader-translations">
            {move || {
                let (current, main) = model
                    .reading
                    .get()
                    .map(|r| (r.translation, r.main_translation))
                    .unwrap_or_default();
                main_first(view_state.translations.get(), &main).into_iter().map(|t| {
                    let code = t.code.clone();
                    let on = code == current;
                    view! {
                        <button type="button" class="ws-button interpreter-key"
                            data-role="interpreter-reader-translation" data-code=code.clone()
                            aria-pressed=on.to_string() title=t.name.clone()
                            on:click=move |_| switch(code.clone())>{translation_chip(&t.code)}</button>
                    }
                }).collect_view()
            }}
        </div>
    }
}

#[component]
fn ReaderText(model: PlacesModel, view_state: ReaderView) -> impl IntoView {
    let verses = move || {
        let reading = model.reading.get()?;
        view_state.chapter.with(|chapter| match chapter {
            Chapter::Ready(text) => Some(
                text.verses
                    .iter()
                    .map(|verse| {
                        let cited = reading.is_cited(verse.verse);
                        view! {
                            <p class="interpreter-reader__verse" data-role="interpreter-reader-verse"
                                data-verse=verse.verse.to_string() data-cited=cited.to_string()>
                                <b class="interpreter-reader__num">{verse.verse}</b>" "{verse.text.clone()}
                            </p>
                        }
                    })
                    .collect_view()
                    .into_any(),
            ),
            Chapter::Loading => Some(view! { <p class="interpreter-reader__note">"Načítavam…"</p> }.into_any()),
            Chapter::Missing => Some(view! {
                <p class="interpreter-reader__note">"Tento preklad túto kapitolu nemá."</p>
            }.into_any()),
            Chapter::Failed(message) => Some(view! {
                <p class="interpreter-reader__note">{format!("Kapitolu sa nepodarilo načítať: {message}")}</p>
            }.into_any()),
        })
    };
    view! {
        <div class="interpreter-reader__text" data-role="interpreter-reader-text" node_ref=view_state.body
            data-loaded-for=move || view_state.loaded_for.get()
            data-state=move || view_state.chapter.with(Chapter::state)>
            {verses}
        </div>
    }
}

/// ◀ the chapter before · ▶ the chapter after (across books).
#[component]
fn ChapterBar(model: PlacesModel, view_state: ReaderView) -> impl IntoView {
    let neighbours = Memo::new(move |_| {
        view_state.chapter.with(|chapter| match chapter {
            Chapter::Ready(text) => (text.prev.clone(), text.next.clone(), text.book.clone()),
            _ => (None, None, String::new()),
        })
    });
    let go = move |place: Option<ChapterPlace>| {
        if let Some(place) = place {
            model.reading.update(|r| {
                *r = r
                    .as_ref()
                    .map(|r| r.at_chapter(&place.book_code, place.chapter))
            });
        }
    };
    // A long name of a book is cut, the number of the chapter never.
    let label = move |prev: bool| {
        let reading = model.reading.get()?;
        neighbours.with(|(before, after, book)| {
            let place = if prev { before } else { after };
            place.as_ref().map(|place| {
                view! {
                    <span class="interpreter-reader__book">{neighbour_book(place, &reading, book)}</span>
                    " "
                    <span>{place.chapter}</span>
                }
            })
        })
    };
    view! {
        <footer class="interpreter-reader__bar">
            <button type="button" class="ws-button ws-quiet interpreter-key" data-role="interpreter-reader-prev"
                prop:disabled=move || neighbours.with(|n| n.0.is_none())
                on:click=move |_| go(neighbours.get_untracked().0)>
                {icon(BACK)} {move || label(true)}
            </button>
            <button type="button" class="ws-button ws-quiet interpreter-key" data-role="interpreter-reader-next"
                prop:disabled=move || neighbours.with(|n| n.1.is_none())
                on:click=move |_| go(neighbours.get_untracked().1)>
                {move || label(false)} {icon(FORWARD)}
            </button>
        </footer>
    }
}
