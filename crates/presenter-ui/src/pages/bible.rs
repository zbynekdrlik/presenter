//! Biblia: on the left the verses to choose from, the prepared presentations or
//! the settings, on the right the slides. The console (`bible_console`) says
//! what is ready for the wall and is the page's own, so both sides show it.

use leptos::prelude::*;

use super::bible_console::{BibleConsole, Console, ConsoleActions};
use super::bible_deck::VerseDeck;
use super::bible_prepared::{PreparedDialog, PreparedLists};
use super::bible_prepared_list::reload_presentation_lists;
use super::bible_prepared_slides::PreparedDeck;
use super::bible_put::PutVersesDialog;
use super::bible_settings::BibleSettings;
use super::bible_translations::load_translations;
use crate::components::stage_now::VerseNow;
use crate::components::unread::Unread;
use crate::state::app_context::AppContext;
use crate::state::bible::{BibleState, BibleTab};
use crate::state::phone_over;
use crate::state::prepared_saves::PreparedSaves;
use crate::state::read::Read;
use crate::state::saves::page::look_after;
use crate::state::saves::run::again;
use crate::state::section::Section;
use crate::utils::dom_attr::bool_attr;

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
    look_after_the_texts(PreparedSaves { ctx, bs });

    let is_on = move |tab: BibleTab| bs.bible_tab.get() == tab;
    let phone = ctx.phone_shell;
    view! {
        <aside
            class="lists"
            data-role="catalog"
            data-typing=move || bool_attr(console.input.with(|text| !text.is_empty()))
        >
            <TabKeys />
            {move || {
                let words = bs.choice_read.with(|read| read.failed().map(str::to_string))?;
                let again = move |()| {
                    bs.choice_read.set(Read::Underway);
                    bs.choice_asked.update(|asked| *asked += 1);
                };
                Some(view! { <Unread role="bible-unread" words=words again=again /> })
            }}
            <div
                class="verse-side"
                data-bible-panel="live"
                data-visible=move || bool_attr(is_on(BibleTab::Verses))
                on:mousedown=move |ev| console.keep_keyboard(&ev)
            >
                <BibleConsole />
            </div>
            <div
                class="verse-side"
                data-bible-panel="prepared"
                data-visible=move || bool_attr(is_on(BibleTab::Prepared))
            >
                <PreparedLists />
            </div>
            <div
                class="verse-side"
                data-bible-panel="settings"
                data-visible=move || bool_attr(is_on(BibleTab::Settings))
            >
                <BibleSettings />
            </div>
            // A phone has it in its bar.
            <Show when=move || !phone.get() && ctx.section.get() == Section::Bible>
                <VerseNow />
            </Show>
        </aside>
        <section class="song" data-role="slides-column">
            <Show when=move || is_on(BibleTab::Prepared) fallback=|| view! { <VerseDeck /> }>
                <PreparedDeck />
            </Show>
        </section>
        <Show when=move || phone.get() && is_on(BibleTab::Verses)>
            <div class="verse-bar">
                <ConsoleActions />
            </div>
        </Show>
        <PreparedDialog />
        <PutVersesDialog />
    }
}

/// The texts written on the prepared slides go out also when the page is closed
/// over them, and again when the network or the server is back.
fn look_after_the_texts(saves: PreparedSaves) {
    look_after(saves, move || saves.hand_over());
    let is_connected = saves.ctx.ws_connected;
    Effect::new(move |_| {
        if is_connected.get() {
            again(saves, "the server is back");
        }
    });
}

/// `body[data-bible-tab]`, and the name of the prepared presentation while
/// Pripravené shows it.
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
        name.filter(|_| bs.bible_tab.get() == BibleTab::Prepared)
    });
    Effect::new(move || {
        let name = open.get();
        let is_gone = name.is_none();
        ctx.prepared_name.set(name);
        if is_gone {
            phone_over::prepared_gone(ctx);
        }
    });
    Effect::new(move || {
        let tab = bs.bible_tab.get();
        if let Some(body) = crate::utils::window::document_body() {
            let _ = body.set_attribute("data-bible-tab", tab.word());
        }
    });
}

#[component]
fn TabKeys() -> impl IntoView {
    let tab = use_ctx!(BibleState).bible_tab;
    let ctx = use_ctx!(AppContext);
    let choose = move |chosen: BibleTab| {
        // A presentation still on its way does not open over another tab.
        ctx.prepared_asked_for.set_value(None);
        tab.set(chosen);
    };
    let key = move |this: BibleTab| {
        let is_on = move || tab.get() == this;
        view! {
            <button
                type="button"
                data-role="bible-tab"
                data-tab=this.word()
                data-active=move || bool_attr(is_on())
                aria-pressed=move || bool_attr(is_on())
                on:click=move |_| choose(this)
            >
                {this.label()}
            </button>
        }
    };
    view! {
        <nav class="verse-tabs" data-role="bible-tab-nav" aria-label="Čo je vľavo">
            {BibleTab::ALL.map(key).collect_view()}
        </nav>
    }
}
