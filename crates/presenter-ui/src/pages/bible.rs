//! Biblia: on the left the verses to choose from, the prepared presentations or
//! the settings, on the right the slides. The console (`bible_console`) says
//! what is ready for the wall and is the page's own, so both sides show it.

use leptos::prelude::*;
use presenter_api::bible::console::{
    Book, BooksAsk, ConsoleAsk, ListTranslations, ReadBooks, SavePreferences, StartConsole,
};

use super::bible_console::{BibleConsole, Console, ConsoleActions};
use super::bible_deck::VerseDeck;
use super::bible_prepared::{PreparedDialog, PreparedLists};
use super::bible_prepared_list::reload_presentation_lists;
use super::bible_prepared_slides::PreparedDeck;
use super::bible_put::PutVersesDialog;
use super::bible_settings::BibleSettings;
use crate::api::call::call;
use crate::components::stage_now::VerseNow;
use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;
use crate::utils::dom_attr::bool_attr;

/// What the left side holds: its name for tests and styles, and on the page.
const TABS: [(&str, &str); 3] = [
    ("live", "Verše"),
    ("prepared", "Pripravené"),
    ("settings", "Nastavenie"),
];

/// Rendered inside the operator page's `<section data-view-panel="bible">`.
#[component]
pub fn BiblePage() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let bs = BibleState::new();
    provide_context(bs);
    let console = Console::start(&bs, ctx);
    provide_context(console);

    load_translations(bs);
    // Again when somebody changed a prepared presentation.
    let version = ctx.bible_presentations_version;
    Effect::new(move || {
        version.track();
        leptos::task::spawn_local(reload_presentation_lists(bs));
    });
    tell_the_style_sheet(ctx, bs);

    let is_on = move |tab: &'static str| bs.bible_tab.with(|now| now == tab);
    let phone = ctx.phone_shell;
    view! {
        <aside
            class="lists"
            data-role="catalog"
            data-typing=move || bool_attr(console.input.with(|text| !text.is_empty()))
        >
            <TabKeys />
            <div
                class="verse-side"
                data-bible-panel="live"
                data-visible=move || bool_attr(is_on("live"))
            >
                <BibleConsole />
            </div>
            <div
                class="verse-side"
                data-bible-panel="prepared"
                data-visible=move || bool_attr(is_on("prepared"))
            >
                <PreparedLists />
            </div>
            <div
                class="verse-side"
                data-bible-panel="settings"
                data-visible=move || bool_attr(is_on("settings"))
            >
                <BibleSettings />
            </div>
            // A phone has it in its bar.
            <Show when=move || !phone.get() && ctx.view.with(|view| view == "bible")>
                <VerseNow />
            </Show>
        </aside>
        <section class="song" data-role="slides-column">
            <Show when=move || is_on("prepared") fallback=|| view! { <VerseDeck /> }>
                <PreparedDeck />
            </Show>
        </section>
        <Show when=move || phone.get() && is_on("live")>
            <div class="verse-bar">
                <ConsoleActions />
            </div>
        </Show>
        <PreparedDialog />
        <PutVersesDialog />
    }
}

/// `body[data-bible-tab]`, and on a phone whether the prepared presentation
/// lies over the lists.
fn tell_the_style_sheet(ctx: AppContext, bs: BibleState) {
    let open = Memo::new(move |_| {
        let id = bs.active_presentation_id.get()?;
        let name = bs.presentations.with(|all| {
            let open = all.iter().find(|one| one.id == id)?;
            Some(open.name.clone())
        });
        let name = name.or_else(|| {
            bs.archived_presentations.with(|all| {
                let open = all.iter().find(|one| one.id == id)?;
                Some(open.name.clone())
            })
        });
        name.filter(|_| bs.bible_tab.with(|tab| tab == "prepared"))
    });
    Effect::new(move || ctx.prepared_name.set(open.get()));
    Effect::new(move || {
        let tab = bs.bible_tab.get();
        let is_over = ctx.prepared_open.get() && ctx.prepared_name.with(Option::is_some);
        if let Some(body) = crate::utils::window::document_body() {
            let _ = body.set_attribute("data-bible-tab", &tab);
            let _ = body.set_attribute("data-prepared", if is_over { "open" } else { "list" });
        }
    });
}

#[component]
fn TabKeys() -> impl IntoView {
    let tab = use_ctx!(BibleState).bible_tab;
    let key = move |(id, label): (&'static str, &'static str)| {
        let is_on = move || tab.with(|now| now == id);
        view! {
            <button
                type="button"
                data-role="bible-tab"
                data-tab=id
                data-active=move || bool_attr(is_on())
                aria-pressed=move || bool_attr(is_on())
                on:click=move |_| tab.set(id.to_string())
            >
                {label}
            </button>
        }
    };
    view! {
        <nav class="verse-tabs" data-role="bible-tab-nav" aria-label="Čo je vľavo">
            {TABS.map(key).collect_view()}
        </nav>
    }
}

/// Which translations there are, which are chosen, and the main one's books: the
/// console's versification. A choice made here is kept.
fn load_translations(bs: BibleState) {
    // Set once the first choice is there, so it is not saved as a new one.
    let translations_loaded = RwSignal::new(false);
    // The books that came with the console start, until the effect takes them.
    let prepared_books = StoredValue::new(None::<(String, Vec<Book>)>);

    // Load translations + preferences on mount
    {
        let translations = bs.translations;
        let selected_translation = bs.selected_translation;
        let secondary_translation = bs.secondary_translation;
        let character_limit = bs.character_limit;
        let preferred_main = bs.preferred_main;
        let preferred_secondary = bs.preferred_secondary;
        leptos::task::spawn_local(async move {
            let own_main = crate::state::session::get_persistent("bibleMainTranslation")
                .filter(|main| !main.is_empty());
            // Load preferences first to set saved translation choices. The
            // same answer brings the books (#850 S8), kept before the
            // translation is set so the books effect below finds them.
            let ask = ConsoleAsk {
                translation: own_main.clone(),
            };
            if let Ok(start) = call(StartConsole, (), ask).await {
                if let (Some(code), Some(list)) = (start.books_translation, start.books) {
                    prepared_books.set_value(Some((code, list)));
                }
                let prefs = start.preferences;
                if let Some(ref main) = prefs.main_translation {
                    selected_translation.set(Some(main.clone()));
                }
                if let Some(ref sec) = prefs.secondary_translation {
                    secondary_translation.set(Some(sec.clone()));
                }
                character_limit.set(prefs.character_limit);
                preferred_main.set(prefs.preferred_main_or_default());
                preferred_secondary.set(prefs.preferred_secondary_or_default());
            }
            // #701: per-browser localStorage override wins over the server-global
            // default, so concurrent operators keep independent selections and an
            // explicitly-cleared secondary survives a refresh. Applied AFTER the
            // server-pref load (so it takes precedence) and BEFORE the
            // "default main to first translation" step below.
            if let Some(main) = own_main {
                selected_translation.set(Some(main));
            }
            match crate::state::session::get_persistent("bibleSecondaryTranslation") {
                // Empty "" sentinel = the user explicitly cleared the secondary.
                Some(sec) if sec.is_empty() => secondary_translation.set(None),
                Some(sec) => secondary_translation.set(Some(sec)),
                // Absent key = never chosen for this browser; keep server/default.
                None => {}
            }
            if let Ok(trans) = call(ListTranslations, (), ()).await {
                // Set default if preferences didn't set one
                if selected_translation.get_untracked().is_none() {
                    if let Some(first) = trans.first() {
                        selected_translation.set(Some(first.code.clone()));
                    }
                }
                translations.set(trans);
            }
            // Mark loaded AFTER all initial sets are done
            translations_loaded.set(true);
        });
    }

    // Auto-save translation preferences when the user changes them
    {
        let selected_translation = bs.selected_translation;
        let secondary_translation = bs.secondary_translation;
        let character_limit = bs.character_limit;
        Effect::new(move || {
            let main = selected_translation.get();
            let sec = secondary_translation.get();
            // Skip if translations haven't loaded yet (initial hydration)
            if !translations_loaded.get_untracked() {
                return;
            }
            // #701: persist the selection PER BROWSER (localStorage) so it wins
            // over the server-global default on the next load. Secondary uses an
            // empty "" sentinel to record an EXPLICITLY cleared secondary (vs an
            // absent key = never chosen). Written from references before `main`/
            // `sec` are moved into the server-preferences POST below.
            if let Some(m) = main.as_deref() {
                crate::state::session::set_persistent("bibleMainTranslation", m);
            }
            match sec.as_deref() {
                Some(code) => {
                    crate::state::session::set_persistent("bibleSecondaryTranslation", code)
                }
                None => crate::state::session::set_persistent("bibleSecondaryTranslation", ""),
            }
            let limit = character_limit.get_untracked();
            leptos::task::spawn_local(async move {
                let draft = presenter_core::BiblePreferencesDraft {
                    main_translation: main,
                    secondary_translation: sec,
                    character_limit: Some(limit),
                    ..Default::default()
                };
                if let Err(e) = call(SavePreferences, (), draft).await {
                    web_sys::console::warn_1(&format!("auto-save preferences failed: {e}").into());
                }
            });
        });
    }

    // Load the main translation's books (the console's versification).
    {
        let selected_translation = bs.selected_translation;
        let books = bs.books;
        let books_translation = bs.books_translation;
        Effect::new(move || {
            let Some(code) = selected_translation.get() else {
                return;
            };
            leptos::task::spawn_local(async move {
                let prepared = prepared_books
                    .try_update_value(|prepared| prepared.take())
                    .flatten()
                    .filter(|(prepared_for, _)| *prepared_for == code);
                let book_list = match prepared {
                    Some((_, list)) => list,
                    None => {
                        let ask = BooksAsk {
                            translation: code.clone(),
                        };
                        match call(ReadBooks, (), ask).await {
                            Ok(list) => list,
                            Err(_) => return,
                        }
                    }
                };
                // A newer translation switch may have started while this
                // request was in flight: the last-SELECTED translation wins,
                // and the settle marker never names a code that is not
                // selected any more.
                if selected_translation.get_untracked().as_deref() != Some(code.as_str()) {
                    return;
                }
                books.set(book_list);
                // Settle marker (LAST write): E2E awaits it instead of racing
                // the re-render (bible-page rule, #727).
                books_translation.set(Some(code));
            });
        });
    }
}
