//! Verše, the right side: which passage is ready, the bar of its chapter and the
//! chapter's slides. A tap on a slide puts it on the wall and the next one is
//! ready; in Úprava it is written in before it goes. The slides of a sermon are
//! written on Pripravené, where they are stored. A phone has no room for the
//! chapter: there `ConsolePreview` holds the one slide that is ready.

use leptos::prelude::*;
use presenter_api::bible::prepared::SlideText;
use wasm_bindgen::JsCast;

use super::bible_card::{counts, face, is_live, live_tag, CardFields};
use super::bible_console::{aim, aim_verse, tap, Console, ConsolePreview, Preview};
use super::bible_prepared_list::open_presentation;
use super::bible_put::PutVersesKey;
use crate::components::slide_columns::SlideColumnsControl;
use crate::components::slide_list_scroll::{find_slide, handle_wheel_event, show_with_next_row};
use crate::state::app_context::AppContext;
use crate::state::bible::{BibleState, BibleTab};
use crate::state::bible_corrections::ChapterAt;
use crate::state::bible_deck::{deck, keyed, pieces, Card, CardKey, Piece};
use crate::state::bible_grid::{slide_verse_label, translation_codes};
use crate::state::mode::Mode;
use crate::state::prepared_saves::text_of;
use crate::state::tap_shield::DOUBLE_TAP_MS;
use crate::utils::caret;
use crate::utils::dom_attr::bool_attr;
use crate::utils::tap::{is_on_control, is_repeated};

#[component]
pub(super) fn VerseDeck() -> impl IntoView {
    let c = use_ctx!(Console);
    let bs = use_ctx!(BibleState);
    let phone = use_ctx!(AppContext).phone_shell;
    let name = Memo::new(move |_| {
        let sermon = c
            .prepared
            .with(|picked| Some(picked.as_ref()?.sermon.title.clone()));
        sermon.or_else(|| c.target.with(|target| Some(target.as_ref()?.label.clone())))
    });
    let codes = Memo::new(move |_| {
        let (main, second) = (bs.books_translation.get(), bs.secondary_translation.get());
        c.preview.with(|preview| {
            let slides = match preview {
                Preview::Ready { slides, .. } => slides.as_slice(),
                _ => &[],
            };
            translation_codes(slides, main.as_deref(), second.as_deref())
        })
    });
    view! {
        <header class="song-head" hidden=move || name.with(Option::is_none)>
            <div class="song-title">
                <h1>
                    <span data-role="bible-worktop-title">{name}</span>
                    " "
                    <i data-role="bible-worktop-codes">{codes}</i>
                </h1>
                <Show when=move || !phone.get()>
                    <SlideColumnsControl />
                    <PutVersesKey />
                </Show>
            </div>
            <ChapterBar />
            <OfSermon />
        </header>
        <ConsolePreview />
        <Show when=move || !phone.get()>
            <Chapter />
        </Show>
    }
}

/// In Úprava, over a preacher's slides: where they are written.
#[component]
fn OfSermon() -> impl IntoView {
    let c = use_ctx!(Console);
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let sermon = Memo::new(move |_| {
        let editing = ctx.mode.get() == Mode::Edit;
        let picked = c.prepared;
        picked.with(|picked| Some(picked.as_ref().filter(|_| editing)?.sermon.id))
    });
    move || {
        let sermon = sermon.get()?;
        Some(view! {
            <p class="sermon-of">
                <span>"Slajdy kázne sa upravujú v Pripravených."</span>
                <button
                    type="button"
                    class="ws-button ws-quiet"
                    data-role="sermon-open-prepared"
                    on:click=move |_| {
                        bs.bible_tab.set(BibleTab::Prepared);
                        open_presentation(bs, ctx, sermon);
                    }
                >
                    "Otvoriť tam"
                </button>
            </p>
        })
    }
}

/// A piece for each verse of the chapter; a tap makes the verse ready.
#[component]
fn ChapterBar() -> impl IntoView {
    let c = use_ctx!(Console);
    let passage = use_ctx!(AppContext).on_now.passage;
    let all = Memo::new(move |_| {
        if c.prepared.with(Option::is_some) {
            return Vec::new();
        }
        let Some(target) = c.target.get() else {
            return Vec::new();
        };
        let chapter = target.segment.chapter;
        let count = c.structure.with(|structure| {
            let book = structure.book(&target.book.code)?;
            book.verse_count(chapter)
        });
        c.preview.with(|preview| {
            passage.with(|on| {
                let live = on.as_ref().map(|on| &on.passage.reference);
                pieces(&target, preview.slide(), count.unwrap_or(0), live)
            })
        })
    });
    let verses = Memo::new(move |_| all.with(Vec::len) as u16);
    let bar = NodeRef::<leptos::html::Nav>::new();
    // The bar shows only a part of a long chapter: the ready verse is in it.
    let first =
        Memo::new(move |_| all.with(|all| Some(all.iter().find(|piece| piece.is_ready)?.verse)));
    Effect::new(move |_| {
        if let (Some(verse), Some(bar)) = (first.get(), bar.get()) {
            let selector = format!("[data-verse=\"{verse}\"]");
            keep_in_sight(bar, selector);
        }
    });
    let piece = move |verse: u16| {
        let now = Memo::new(move |_| {
            let known = all.with(|all| all.get(usize::from(verse) - 1).copied());
            known.unwrap_or(Piece {
                verse,
                is_ready: false,
                is_live: false,
            })
        });
        view! {
            <button
                type="button"
                class:is-ready=move || now.get().is_ready
                class:is-live=move || now.get().is_live
                data-role="chapter-verse"
                data-verse=verse
                aria-label=format!("Verš {verse}")
                aria-pressed=move || bool_attr(now.get().is_ready)
                on:click=move |_| aim_verse(c, verse)
            >
                {verse}
            </button>
        }
    };
    view! {
        <nav
            class="chapter"
            data-role="chapter"
            aria-label="Verše kapitoly"
            hidden=move || verses.get() == 0
            node_ref=bar
            on:mousedown=move |ev| c.keep_keyboard(&ev)
        >
            <For each=move || 1..=verses.get() key=|verse| *verse children=piece />
        </nav>
    }
}

const CHAPTER: &str = "[data-view-panel=\"bible\"] [data-role=\"slides\"]";
const PAGE: &str = "[data-view-panel=\"bible\"]";
const READY_CARD: &str = "[data-role=\"console-preview\"] [data-role=\"slide-card\"]";
const KEYS: &str = "[data-role=\"console-bar\"]";

/// The slides of the chapter, the ready passage in its place among them.
#[component]
fn Chapter() -> impl IntoView {
    let c = use_ctx!(Console);
    let cards = Memo::new(move |_| {
        let of_sermon = c.prepared.with(Option::is_some);
        let aim = c.target.with(|target| Some(target.as_ref()?.segment));
        let aim = aim.filter(|_| !of_sermon);
        c.chapter.with(|chapter| {
            let chapter = chapter.as_ref().filter(|_| !of_sermon);
            let chapter = chapter.map_or(&[][..], |chapter| &chapter.slides);
            let is_ready = c.ready.get();
            let cards = c.preview.with(|preview| match preview {
                Preview::Ready { slides, .. } if is_ready => deck(chapter, slides, aim),
                _ => deck(chapter, &[], aim),
            });
            keyed(cards, of_sermon)
        })
    });
    let keys = Memo::new(move |_| {
        let key = |(key, _): &(CardKey, Card)| key.clone();
        cards.with(|cards| cards.iter().map(key).collect::<Vec<_>>())
    });
    // Cards that come or go move the others under a finger on its way to one.
    Effect::new(move |before: Option<Vec<CardKey>>| {
        let now = keys.get();
        if before.is_some_and(|before| !before.is_empty() && before != now) {
            c.settling.start(DOUBLE_TAP_MS);
        }
        now
    });
    let ready_id = Memo::new(move |_| {
        let (at, _) = c.part()?;
        cards.with(|cards| {
            let (_, ready) = cards.iter().find(|(_, card)| card.ready == Some(at - 1))?;
            Some(ready.slide.id)
        })
    });
    Effect::new(move |_| {
        keys.track();
        if let Some(id) = ready_id.get() {
            // After the render: it may be new.
            request_animation_frame(move || {
                if let Some((grid, slide)) = find_slide(CHAPTER, id) {
                    show_with_next_row(&grid, &slide);
                }
            });
        }
    });
    let is_waiting = move || c.preview.with(|preview| matches!(preview, Preview::Empty));
    view! {
        <div
            class="slides verse-slides"
            data-role="slides"
            aria-busy=move || bool_attr(c.is_busy())
            on:wheel=handle_wheel_event
        >
            <Show when=move || keys.with(Vec::is_empty) && is_waiting()>
                <p class="song-none">"Napíš odkaz alebo vyber knihu a kapitolu."</p>
            </Show>
            <For
                each=move || {
                    let keys = keys.get();
                    caret::keep();
                    keys
                }
                key=CardKey::clone
                children=move |key| {
                    let card = Memo::new(move |_| {
                        cards.with(|cards| {
                            let (_, card) = cards.iter().find(|(its, _)| *its == key)?;
                            Some(card.clone())
                        })
                    });
                    view! { <VerseCard card=card /> }
                }
            />
        </div>
    }
}

/// Scrolls `area`, and only it, as little as is needed to show what `selector`
/// finds in it. After the render: it may be new.
fn keep_in_sight(area: web_sys::HtmlElement, selector: String) {
    request_animation_frame(move || {
        let found = area.query_selector(&selector).ok().flatten();
        let Some(found) = found.and_then(|found| found.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            return;
        };
        let (area_at, at) = (
            area.get_bounding_client_rect(),
            found.get_bounding_client_rect(),
        );
        let down = needed(
            (area_at.top(), area_at.bottom()),
            (at.top(), at.bottom()),
            10.0,
        );
        area.set_scroll_top((f64::from(area.scroll_top()) + down).round() as i32);
        // Of a phone's bar, with a neighbour to tap.
        let right = needed(
            (area_at.left(), area_at.right()),
            (at.left(), at.right()),
            48.0,
        );
        area.set_scroll_left((f64::from(area.scroll_left()) + right).round() as i32);
    });
}

/// On a phone, scrolls the page of the console to the ready slide: it stands
/// right above the keys when it does not fit under the choice. While a reference
/// is typed it lies under the field already, so the page stands at its top.
pub(super) fn stand_above_the_keys(is_field_empty: bool) {
    request_animation_frame(move || {
        let find = |selector: &str| {
            let found = crate::utils::window::document().query_selector(selector);
            found.ok().flatten()
        };
        // Upright the whole page scrolls, on its side the slide's half of it.
        for area in [PAGE.to_string(), format!("{PAGE} > .song")] {
            let (Some(area), Some(card), Some(keys)) = (find(&area), find(READY_CARD), find(KEYS))
            else {
                return;
            };
            if !is_field_empty {
                area.set_scroll_top(0);
                continue;
            }
            let from = f64::from(area.scroll_top());
            let card = card.get_bounding_client_rect();
            let room = (
                area.get_bounding_client_rect().top(),
                keys.get_bounding_client_rect().top(),
            );
            let to = needed(room, (card.top() + from, card.bottom() + from), 8.0);
            area.set_scroll_top(to.round() as i32);
        }
    });
}

/// How far an area must scroll to show what lies `at`, with some `room` around.
fn needed(area: (f64, f64), at: (f64, f64), room: f64) -> f64 {
    let before = area.0 + room - at.0;
    let after = at.1 + room - area.1;
    if before > 0.0 || at.1 - at.0 + 2.0 * room > area.1 - area.0 {
        -before
    } else {
        after.max(0.0)
    }
}

/// A slide of the ready passage or of its chapter.
#[component]
pub(super) fn VerseCard(card: Memo<Option<Card>>) -> impl IntoView {
    let c = use_ctx!(Console);
    let ctx = use_ctx!(AppContext);
    let limit = use_ctx!(BibleState).character_limit;
    // Its place may change, and the slide read again; another text is another card.
    let slide = card.get_untracked()?.slide;
    let id = Memo::new(move |_| card.with(|card| Some(card.as_ref()?.slide.id.to_string())));
    let is_empty = slide.is_empty();
    let loaded = text_of(&slide);
    let fields = CardFields::new(text_of(&c.as_written(&slide)));
    let chapter = c.chapter_at();
    let of_sermon = c.prepared.with_untracked(Option::is_some);
    if let Some(chapter) = chapter.filter(|_| !of_sermon) {
        Effect::new(move |_| keep_written(c, &chapter, fields, &loaded));
    }

    let is_edit = Memo::new(move |_| ctx.mode.get() == Mode::Edit);
    let editing = move || is_edit.get() && !of_sermon;
    let text = Memo::new(move |_| fields.text());
    let on_wall = is_live(ctx, text);
    let part = move || {
        let at = card.with(|card| card.as_ref()?.ready)?;
        c.part().filter(|(ready, _)| *ready == at + 1)
    };
    let is_ready = Memo::new(move |_| part().is_some());
    let on_click = move |ev: web_sys::MouseEvent| {
        if is_on_control(&ev) || is_repeated(&ev) || c.settling.get_untracked() {
            return;
        }
        let Some(card) = card.get_untracked() else {
            return;
        };
        if !is_edit.get_untracked() {
            tap(c, ctx, &card);
        } else if of_sermon {
            aim(c, &card);
        }
    };
    // What is written into is what Zobraziť sends, also when the caret stayed in
    // a slide that was shown already.
    let make_ready = move || {
        if is_edit.get_untracked() && !is_ready.get_untracked() {
            if let Some(card) = card.get_untracked() {
                aim(c, &card);
            }
        }
    };
    let label = slide_verse_label(&slide);
    let face = move || {
        if editing() {
            fields.written(false, Callback::new(|()| {})).into_any()
        } else if is_empty {
            view! {
                <span class="slide-gap" data-role="empty-slide">
                    "Prázdny slajd, verš zo steny zmizne"
                </span>
            }
            .into_any()
        } else {
            face(text).into_any()
        }
    };
    let name = move || {
        if editing() {
            fields.written_reference(Callback::new(|()| {})).into_any()
        } else {
            view! { <span class="slide-part" data-role="slide-caption">{label.clone()}</span> }
                .into_any()
        }
    };
    let position = move || {
        let (at, of) = part().filter(|(_, of)| *of > 1 && ctx.phone_shell.get())?;
        Some(view! {
            <span class="slide-of" data-role="slide-position">{format!("{at} z {of}")}</span>
        })
    };
    Some(view! {
        <article
            class="slide verse"
            class:is-line=is_empty
            class:is-ready=is_ready
            class:is-active=on_wall
            class:is-loading=move || is_ready.get() && c.is_showing()
            class:is-edited=editing
            data-role="slide-card"
            data-slide-id=id
            data-ready=move || bool_attr(is_ready.get())
            data-on-wall=move || bool_attr(on_wall.get())
            on:mousedown=move |ev| c.keep_keyboard(&ev)
            on:click=on_click
            on:focusin=move |_| make_ready()
            on:input=move |_| make_ready()
        >
            {face}
            <footer class="slide-foot">
                {name}
                {position}
                {counts(text, limit)}
                <span class="slide-ready">"Pripravený"</span>
                {live_tag()}
            </footer>
        </article>
    })
}

/// The console holds a text only while it differs from the loaded one.
fn keep_written(c: Console, chapter: &ChapterAt, fields: CardFields, loaded: &SlideText) {
    let now = fields.text();
    c.corrections.update_value(|all| {
        if all.of(loaded).unwrap_or(loaded) != &now {
            all.write(chapter.clone(), loaded, now);
        }
    });
}
