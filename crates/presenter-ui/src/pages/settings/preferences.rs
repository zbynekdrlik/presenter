//! Operator Preferences card — the colours of the page and the #272 line-limit
//! pref, both kept in localStorage. Pure client-side; no server round-trip.

use leptos::prelude::*;

use crate::state::session;
use crate::state::theme::Theme;
use crate::utils::dom_attr::bool_attr;

#[component]
pub fn PreferencesCard() -> impl IntoView {
    let line_limit = RwSignal::new(
        session::get_persistent("lineLimit")
            .filter(|v| v.chars().all(|c| c.is_ascii_digit()) && !v.is_empty())
            .unwrap_or_else(|| "32".to_string()),
    );

    let on_input = move |ev: leptos::ev::Event| {
        let raw = event_target_value(&ev);
        line_limit.set(raw.clone());
        let trimmed = raw.trim();
        if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = trimmed.parse::<u32>() {
                if (10..=120).contains(&n) {
                    session::set_persistent("lineLimit", &n.to_string());
                }
            }
        }
    };

    view! {
        <section class="settings__card" data-role="preferences-card">
            <header class="settings__card-header">
                <div>
                    <h2>"Predvoľby"</h2>
                    <p>"Nastavenia operátora uložené v tomto prehliadači."</p>
                </div>
            </header>
            <form class="settings__form" autocomplete="off" on:submit=|ev| ev.prevent_default()>
                <ThemeChoice />
                <div class="settings__form-row settings__form-row--inline">
                    <label class="settings__form-control--tiny">
                        <span>"Najviac znakov v riadku"</span>
                        <input
                            type="number"
                            class="ws-field"
                            min="10"
                            max="120"
                            step="1"
                            data-role="pref-line-limit"
                            prop:value=move || line_limit.get()
                            on:input=on_input
                        />
                    </label>
                </div>
                <p class="settings__hint">
                    "Slajd s dlhším riadkom dostane výstražnú značku. Po zmene znova načítaj stránku operátora."
                </p>
            </form>
        </section>
    }
}

/// The page changes at once; every other tab when it is loaded again.
#[component]
fn ThemeChoice() -> impl IntoView {
    let chosen = RwSignal::new(Theme::chosen());
    let choice = move |theme: Theme| {
        view! {
            <button
                type="button"
                data-role="pref-theme"
                data-theme=theme.name()
                aria-pressed=move || bool_attr(chosen.get() == theme)
                on:click=move |_| {
                    chosen.set(theme);
                    theme.choose();
                }
            >
                {theme.label()}
            </button>
        }
    };
    view! {
        <div class="settings__form-row settings__form-row--inline"><div class="settings__choice">
            <span id="pref-theme-label">"Farby"</span>
            <div class="ws-modes" role="group" aria-labelledby="pref-theme-label">
                {Theme::ALL.map(choice).collect_view()}
            </div>
        </div></div>
    }
}
