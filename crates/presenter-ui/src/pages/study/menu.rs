//! `s=menu`, the ☰ menu (#1058, mockup docs/mockups/study-header-v1.html,
//! approved 09.12.2026): what is pressed rarely, in three groups — Čítanie
//! (text size, translations, read-aloud), Kde si bol (Back, Forward, the two
//! nearest places, the whole list) and O aplikácii (the version). A new rare
//! control or setting becomes a row here, never a header button.
//!
//! With places ahead the menu sits on the place's own history entry
//! (`nav::open_menu`), so Dopredu keeps them; every move out of it closes it in
//! place first (`nav::from_menu`). Otherwise it is pushed like any sheet.

use leptos::prelude::*;
use presenter_core::bible::sermon::translation_short_code;

use super::audio::listen_summary;
use super::sheet::Sheet;
use super::{nav, Study};
use crate::components::version_label::VersionLabel;
use crate::state::session;
use crate::state::study::{StudySheet, TextSize, KEY_TEXT_SIZE};

/// How many places the menu lists before "Celá história".
const NEAREST: usize = 2;

fn set_size(s: Study, size: Option<TextSize>) {
    if let Some(size) = size {
        session::set_persistent(KEY_TEXT_SIZE, size.key());
        s.text_size.set(size);
    }
}

#[component]
fn TextSizeRow(s: Study) -> impl IntoView {
    let smaller = move || s.text_size.get().smaller();
    let larger = move || s.text_size.get().larger();
    view! {
        <div class="study-menu__row" data-role="study-text-size">
            <span class="study-menu__label">"Veľkosť písma"</span>
            <span class="study-menu__step">
                <button
                    type="button"
                    class="study-menu__step-button study-menu__step-button--small"
                    data-role="study-text-smaller"
                    aria-label="Menšie písmo"
                    disabled=move || smaller().is_none()
                    on:click=move |_| set_size(s, smaller())
                >
                    "A\u{2212}"
                </button>
                <span class="study-menu__step-value" data-role="study-text-size-value">
                    {move || s.text_size.get().label()}
                </span>
                <button
                    type="button"
                    class="study-menu__step-button study-menu__step-button--large"
                    data-role="study-text-larger"
                    aria-label="Väčšie písmo"
                    disabled=move || larger().is_none()
                    on:click=move |_| set_size(s, larger())
                >
                    "A+"
                </button>
            </span>
        </div>
    }
}

#[component]
fn ReadingGroup(s: Study) -> impl IntoView {
    let translation = move || {
        s.translation()
            .map(|code| translation_short_code(&code).to_string())
            .unwrap_or_default()
    };
    view! {
        <div class="study-menu__group">
            <h3 class="study-menu__heading">"Čítanie"</h3>
            <div class="study-menu__card">
                <TextSizeRow s=s />
                <button
                    type="button"
                    class="study-menu__row"
                    data-role="study-menu-translations"
                    on:click=move |_| nav::sheet_from_menu(s, StudySheet::Translations)
                >
                    <span class="study-menu__label">"Preklady"</span>
                    <span class="study-menu__sub">{translation}</span>
                    <span class="study-menu__chev" aria-hidden="true">"\u{203A}"</span>
                </button>
                <button
                    type="button"
                    class="study-menu__row"
                    data-role="study-menu-listen"
                    on:click=move |_| nav::sheet_from_menu(s, StudySheet::Listen)
                >
                    <span class="study-menu__label">"Čítanie nahlas"</span>
                    <span class="study-menu__sub" data-role="study-menu-listen-summary">
                        {move || listen_summary(s)}
                    </span>
                    <span class="study-menu__chev" aria-hidden="true">"\u{203A}"</span>
                </button>
                // #1067: the chronological Gospels, by day (a view, not a sheet).
                <button
                    type="button"
                    class="study-menu__row"
                    data-role="study-menu-plan"
                    on:click=move |_| super::plan::open_from_menu(s)
                >
                    <span class="study-menu__label">"Čítací plán"</span>
                    <span class="study-menu__sub">"Evanjeliá chronologicky"</span>
                    <span class="study-menu__chev" aria-hidden="true">"\u{203A}"</span>
                </button>
                // #1080: a YouTube talk's points, verses and meaning in Slovak.
                <button
                    type="button"
                    class="study-menu__row"
                    data-role="study-menu-summary"
                    on:click=move |_| super::talk_summary::open_from_menu(s)
                >
                    <span class="study-menu__label">"Zhrnutie videa"</span>
                    <span class="study-menu__sub">"Kázeň z YouTube po slovensky"</span>
                    <span class="study-menu__chev" aria-hidden="true">"\u{203A}"</span>
                </button>
            </div>
        </div>
    }
}

#[component]
fn HistoryGroup(s: Study) -> impl IntoView {
    let behind = move || s.history.with(|history| history.back_list());
    let back_steps = move || behind().first().map(|(steps, _)| *steps);
    let forward_steps = move || s.history.with(|history| history.forward_steps());
    let nearest = move || behind().into_iter().take(NEAREST).collect::<Vec<_>>();
    view! {
        <div class="study-menu__group">
            <h3 class="study-menu__heading">"Kde si bol"</h3>
            <div class="study-menu__card">
                <div class="study-menu__moves">
                    <button
                        type="button"
                        class="study-menu__move"
                        data-role="history-back"
                        aria-disabled=move || if back_steps().is_some() { "false" } else { "true" }
                        on:click=move |_| {
                            if let Some(steps) = back_steps() {
                                nav::from_menu(s, steps);
                            }
                        }
                    >
                        "\u{25C0} Späť"
                    </button>
                    <button
                        type="button"
                        class="study-menu__move"
                        data-role="history-forward"
                        disabled=move || forward_steps().is_none()
                        on:click=move |_| {
                            if let Some(steps) = forward_steps() {
                                nav::from_menu(s, steps);
                            }
                        }
                    >
                        "Dopredu \u{25B6}"
                    </button>
                </div>
                <For
                    each=nearest
                    key=|(steps, entry)| (*steps, entry.url.clone())
                    children=move |(steps, entry)| {
                        view! {
                            <button
                                type="button"
                                class="study-menu__row study-menu__row--small"
                                data-role="history-entry"
                                on:click=move |_| nav::from_menu(s, steps)
                            >
                                <span class="study-menu__label">{entry.label.clone()}</span>
                                <span class="study-menu__chev" aria-hidden="true">
                                    "\u{203A}"
                                </span>
                            </button>
                        }
                    }
                />
                <button
                    type="button"
                    class="study-menu__row study-menu__row--small"
                    data-role="study-menu-history"
                    on:click=move |_| nav::sheet_from_menu(s, StudySheet::History)
                >
                    <span class="study-menu__label">"Celá história"</span>
                    <span class="study-menu__chev" aria-hidden="true">"\u{203A}"</span>
                </button>
            </div>
        </div>
    }
}

#[component]
pub(super) fn MenuSheet(s: Study) -> impl IntoView {
    view! {
        <Sheet s=s role="study-menu-sheet" title=Signal::derive(|| "Menu".to_string()) modal=true>
            <div class="study-menu">
                <ReadingGroup s=s />
                <HistoryGroup s=s />
                <div class="study-menu__group">
                    <div class="study-menu__card">
                        // The mockup's › is left out: nothing opens here (no dead button).
                        <div class="study-menu__row" data-role="study-menu-about">
                            <span class="study-menu__label">"O aplikácii"</span>
                            <span class="study-menu__sub">
                                <VersionLabel />
                            </span>
                        </div>
                    </div>
                </div>
            </div>
        </Sheet>
    }
}
