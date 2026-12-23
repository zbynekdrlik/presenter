//! The header (#1058, mockup docs/mockups/study-header-v1.html, approved
//! 09.12.2026): only what the pastor presses often — the chapter on screen
//! (#913, a tap puts the cursor in the field), the Biblia | Kázne switch (from
//! every view back to the verses in one tap, #966), Záložky (#915) — and ☰,
//! the standard menu for everything rare (text size, translations, read-aloud,
//! where you were, the version). New controls go into the menu, not here
//! (SNV `/ui/usage`, 30 days on 09.12: Záložky 82 phone presses, Biblia 18,
//! Kázne 14, Aa 7, ◀ 2, ▶ 1).

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::scroll::{saved_verse, ScrollPlan};
use super::sermon_pane::reading_route;
use super::{compare, nav, Chapter, Study};
use crate::state::study::{StudyRoute, StudySheet, StudyView};

/// The reader's field takes the cursor: another place is typed there.
fn focus_field() {
    let input = crate::utils::window::window()
        .document()
        .and_then(|doc| {
            doc.query_selector("[data-role=\"study-field\"]")
                .ok()
                .flatten()
        })
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(input) = input {
        let _ = input.focus();
    }
}

#[component]
pub(super) fn StudyHeader(s: Study) -> impl IntoView {
    let in_sermons = Memo::new(move |_| {
        s.route
            .with(|route| matches!(route.view, StudyView::Sermons | StudyView::Sermon { .. }))
    });
    let reading = Memo::new(move |_| {
        s.route
            .with(|route| matches!(route.view, StudyView::Reader { .. }))
    });
    let menu_open = Memo::new(move |_| s.route.with(|route| route.sheet) == Some(StudySheet::Menu));

    let on_sermons = move |_| {
        if s.route
            .with_untracked(|route| route.view == StudyView::Sermons)
        {
            nav::close_menu(s);
            return;
        }
        let translation = s.route.with_untracked(|route| route.translation.clone());
        nav::go(s, StudyRoute::sermons(translation), ScrollPlan::Top);
    };
    let on_bible = move |_| {
        if reading.get_untracked() {
            nav::close_menu(s);
            return;
        }
        let mut route = reading_route();
        // No place stored yet: the start route names no translation of its own.
        if route.translation.is_none() {
            route.translation = s.route.with_untracked(|shown| shown.translation.clone());
        }
        let plan = saved_verse(&route).map_or(ScrollPlan::Top, ScrollPlan::Verse);
        nav::go(s, route, plan);
    };
    let on_menu = move |_| {
        if menu_open.get_untracked() {
            nav::close_menu(s);
        } else {
            nav::open_menu(s);
        }
    };

    // What the text on screen is, so it moves with the text, not before it.
    // Compare names its verse there too: its bar holds Čítať (#915).
    let place = Memo::new(move |_| {
        let comparing = s
            .route
            .with(|route| matches!(route.view, StudyView::Compare { .. }));
        if comparing {
            return compare::header_place(s);
        }
        s.chapter.with(|chapter| match chapter {
            Chapter::Ready(place, text) if reading.get() => {
                Some((text.book.clone(), place.chapter.to_string()))
            }
            _ => None,
        })
    });
    let place_text = move |(book, chapter): (String, String)| {
        view! {
            <span class="study-head__place" data-role="study-place">
                <span class="study-head__book">{book}</span>
                " "
                <span class="study-head__chapter">{chapter}</span>
            </span>
        }
    };

    view! {
        <header class="study-head">
            <h1 class="study-head__title">
                {move || match place.get() {
                    // In the reader the place is the way to another one (▾).
                    Some(shown) if reading.get() => {
                        view! {
                            <button
                                type="button"
                                class="study-head__open"
                                data-role="study-place-open"
                                aria-label="Iné miesto v Biblii"
                                on:click=move |_| {
                                    nav::close_menu(s);
                                    focus_field();
                                }
                            >
                                {place_text(shown)}
                                <span class="study-head__caret" aria-hidden="true">
                                    "\u{25BE}"
                                </span>
                            </button>
                        }
                            .into_any()
                    }
                    Some(shown) => place_text(shown).into_any(),
                    None => {
                        view! {
                            <span class="study-head__place" data-role="study-place">
                                "Štúdium"
                            </span>
                        }
                            .into_any()
                    }
                }}
            </h1>
            <div class="study-head__actions">
                <div class="study-seg" role="group" aria-label="Biblia alebo Kázne">
                    <button
                        type="button"
                        class="study-seg__item"
                        data-role="study-bible"
                        aria-pressed=move || if in_sermons.get() { "false" } else { "true" }
                        on:click=on_bible
                    >
                        "Biblia"
                    </button>
                    <button
                        type="button"
                        class="study-seg__item"
                        data-role="study-sermons"
                        aria-pressed=move || if in_sermons.get() { "true" } else { "false" }
                        on:click=on_sermons
                    >
                        "Kázne"
                    </button>
                </div>
                <button
                    type="button"
                    class="study-icon study-icon--labelled"
                    data-role="study-bookmarks"
                    aria-label="Záložky"
                    title="Záložky"
                    on:click=move |_| {
                        nav::open_sheet(s, nav::sheet_route(s, super::bookmarks::sheet_to_open()))
                    }
                >
                    <svg
                        class="study-icon__svg"
                        viewBox="0 0 24 24"
                        width="22"
                        height="22"
                        aria-hidden="true"
                    >
                        <path
                            d="M6 3h12v18l-6-4.5L6 21z"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
                            stroke-linejoin="round"
                        />
                    </svg>
                    <span class="study-icon__label">"Záložky"</span>
                </button>
                <button
                    type="button"
                    class="study-icon"
                    data-role="study-menu"
                    data-open=move || menu_open.get().to_string()
                    aria-label=move || if menu_open.get() { "Zavrieť menu" } else { "Menu" }
                    aria-expanded=move || menu_open.get().to_string()
                    on:click=on_menu
                >
                    <svg
                        class="study-icon__svg"
                        viewBox="0 0 24 24"
                        width="22"
                        height="22"
                        aria-hidden="true"
                    >
                        <path
                            d=move || {
                                if menu_open.get() {
                                    "M6 6l12 12M18 6L6 18"
                                } else {
                                    "M4 7h16M4 12h16M4 17h16"
                                }
                            }
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
                            stroke-linecap="round"
                        />
                    </svg>
                </button>
            </div>
        </header>
    }
}
