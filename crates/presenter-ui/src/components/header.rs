//! The bar over every section. A computer has the sections, the menus, the
//! search and the stage in it; a phone the name of what is shown, "Viac" and,
//! on Piesne, the search and what is on the stage (its sections are at the
//! bottom, `phone_tab_bar.rs`). Each control exists once: the chips and the
//! stage ask the server on their own, and two copies would ask twice.

use leptos::prelude::*;

use crate::components::ableset_status::AbleSetStatusChip;
use crate::components::header_menus::{HeaderMenus, IN_THE_BAR};
use crate::components::icon::{icon, BACK, CROSS, MORE, SEARCH, SETTINGS};
use crate::components::more_sheet::open_more_sheet;
use crate::components::new_version::NewVersion;
use crate::components::stage_layout_select::StageLayoutSelect;
use crate::components::stage_now::{AbletonKeys, ClearKey, DisplayCount, StageStrip, VerseStrip};
use crate::components::stage_text_mode_picker::StageTextModePicker;
use crate::state::app_context::AppContext;
use crate::state::mode::Mode;
use crate::state::operator::OperatorState;
use crate::state::phone_over;
use crate::state::section::Section;
use crate::state::slide_fields::save_what_is_typed;
use crate::utils::dom_attr::bool_attr;

#[component]
pub fn Header() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let phone = ctx.phone_shell;
    let version = RwSignal::new(String::new());
    let on = move |section: Section| ctx.section.get() == section;

    view! {
        <NewVersion label=version />
        <header class="bar" data-role="bar">
            <Show when=move || !phone.get()>
                <Sections />
                <HeaderMenus version=version />
            </Show>
            <Show when=move || phone.get()>
                <PhoneTitle />
            </Show>
            // In both shells, so a warning never waits behind a menu (#1095).
            <AbleSetStatusChip />
            // Biblia on a phone searches in its own field (#850).
            <Show when=move || !phone.get() || on(Section::Songs)>
                <SearchField />
            </Show>
            <Show when=move || !phone.get()>
                <StageLayoutSelect />
                <StageTextModePicker />
            </Show>
            // Piesne and Biblia have the stage under their lists.
            <Show when=move || !phone.get() && !on(Section::Songs) && !on(Section::Bible)>
                <div class="bar-stage" data-role="stage-status">
                    <DisplayCount />
                    <ClearKey />
                </div>
            </Show>
            <Show when=move || phone.get() && on(Section::Songs)>
                <AbletonKeys />
            </Show>
            <Modes />
            <Show when=move || !phone.get()>
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="view-toggle"
                    data-view=Section::Settings.word()
                    data-active=move || bool_attr(on(Section::Settings))
                    aria-pressed=move || bool_attr(on(Section::Settings))
                    aria-label=Section::Settings.label()
                    title=Section::Settings.label()
                    on:click=move |_| Section::Settings.show_in(ctx.section)
                >
                    {icon(SETTINGS)}
                </button>
            </Show>
            <Show when=move || phone.get()>
                <button
                    type="button"
                    class="ws-button ws-icon bar-more"
                    data-role="more-toggle"
                    aria-haspopup="dialog"
                    aria-label="Viac"
                    on:click=move |_| open_more_sheet(ctx)
                >
                    {icon(MORE)}
                </button>
            </Show>
            <Show when=move || phone.get() && on(Section::Songs)>
                <StageStrip />
            </Show>
            <Show when=move || phone.get() && on(Section::Bible)>
                <VerseStrip />
            </Show>
        </header>
    }
}

/// Piesne and Biblia; the other sections are in the menu Stránky.
#[component]
fn Sections() -> impl IntoView {
    let shown = use_ctx!(AppContext).section;
    let buttons = IN_THE_BAR.into_iter().map(|section| {
        let is_shown = move || shown.get() == section;
        view! {
            <button
                type="button"
                data-role="view-toggle"
                data-view=section.word()
                data-active=move || bool_attr(is_shown())
                aria-current=move || is_shown().then_some("page")
                on:click=move |_| section.show_in(shown)
            >
                {section.label()}
            </button>
        }
    });
    view! { <nav class="bar-sections" aria-label="Sekcie">{buttons.collect_view()}</nav> }
}

/// What a phone shows: the section, or what lies over its lists.
#[component]
fn PhoneTitle() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    // The name of the open song or prepared presentation, while it lies there.
    let over = Memo::new(move |_| {
        let shown = ctx.selected_presentation;
        match ctx.section.get() {
            Section::Songs => ctx.song_open.get().then(|| {
                let song = shown.with(|song| song.as_ref().map(|song| song.name.clone()));
                song.unwrap_or_else(|| Section::Songs.label().to_string())
            }),
            Section::Bible => ctx.prepared_name.get().filter(|_| ctx.prepared_open.get()),
            _ => None,
        }
    });
    let song_open = move || over.with(Option::is_some);
    let title = move || {
        over.get()
            .unwrap_or_else(|| ctx.section.get().label().to_string())
    };
    let is_connected = ctx.ws_connected;
    view! {
        <div class="bar-title">
            <Show when=song_open>
                <button
                    type="button"
                    class="ws-button ws-icon bar-back"
                    data-role="song-close"
                    aria-label="Späť na zoznam"
                    on:click=move |_| phone_over::close(ctx)
                >
                    {icon(BACK)}
                </button>
            </Show>
            <h1 data-role="phone-title">{title}</h1>
            <span
                class="ws-dot"
                data-role="ws-dot"
                data-connected=move || bool_attr(is_connected.get())
                title=move || if is_connected.get() { "Pripojené" } else { "Nepripojené" }
            ></span>
        </div>
    }
}

/// Songs and libraries, from any section of a computer.
#[component]
fn SearchField() -> impl IntoView {
    let op = use_ctx!(OperatorState);
    let on_input = move |ev| {
        let asked: String = event_target_value(&ev);
        op.search_open.set(!asked.is_empty());
        op.search_query.set(asked);
    };
    let on_clear = move |_| {
        op.close_search();
    };
    view! {
        <form
            class="ws-field bar-find"
            data-role="global-search-form"
            role="search"
            autocomplete="off"
            on:submit=|ev: leptos::ev::SubmitEvent| ev.prevent_default()
        >
            {icon(SEARCH)}
            <input
                type="search"
                placeholder="Hľadať pieseň alebo text"
                data-role="global-search-query"
                aria-label="Hľadať pieseň alebo text"
                autocomplete="off"
                prop:value=move || op.search_query.get()
                on:input=on_input
            />
            <button
                type="button"
                class="bar-find-clear"
                data-role="global-search-clear"
                aria-label="Vymazať hľadanie"
                hidden=move || op.search_query.with(String::is_empty)
                on:click=on_clear
            >
                {icon(CROSS)}
            </button>
        </form>
    }
}

/// Naživo: a tap on a slide puts it on the wall. Úprava: it writes in it.
#[component]
fn Modes() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let button = move |mode: Mode, class: &'static str, label: &'static str| {
        let is_on = move || ctx.mode.get() == mode;
        view! {
            <button
                type="button"
                class=class
                data-role="mode-toggle"
                data-mode=mode.word()
                data-active=move || bool_attr(is_on())
                aria-pressed=move || bool_attr(is_on())
                on:click=move |_| {
                    // A tap on a button leaves the focus in the field (iOS Safari).
                    save_what_is_typed(ctx, op);
                    ctx.mode.set(mode);
                    mode.keep();
                }
            >
                {label}
            </button>
        }
    };
    view! {
        <div class="ws-modes bar-modes" role="group" aria-label="Režim">
            {button(Mode::Live, "ws-live", "Naživo")}
            {button(Mode::Edit, "ws-edit", "Úprava")}
        </div>
    }
}
