//! The bar over every section. A computer has the sections, the menus, the
//! search and the stage in it; a phone the name of what is shown, "Viac" and,
//! on Piesne, the search and what is on the stage (its sections are at the
//! bottom, `phone_tab_bar.rs`). Each control exists once: the chips and the
//! stage ask the server on their own, and two copies would ask twice.

use leptos::prelude::*;

use crate::components::ableset_status::AbleSetStatusChip;
use crate::components::header_menus::{HeaderMenus, DIRECT_VIEWS, SETTINGS_VIEW};
use crate::components::icon::{icon, BACK, CROSS, MORE, SEARCH, SETTINGS};
use crate::components::more_sheet::open_more_sheet;
use crate::components::new_version::NewVersion;
use crate::components::stage_layout_select::StageLayoutSelect;
use crate::components::stage_now::{AbletonKeys, ClearKey, DisplayCount, StageStrip, VerseStrip};
use crate::components::stage_text_mode_picker::StageTextModePicker;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::phone_over;
use crate::state::slide_fields::save_what_is_typed;
use crate::state::view_nav::{label_of, set_view, VIEWS};
use crate::utils::dom_attr::bool_attr;

#[component]
pub fn Header() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let phone = ctx.phone_shell;
    let version = RwSignal::new(String::new());
    let on = move |view: &'static str| ctx.view.with(|now| now == view);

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
            <Show when=move || !phone.get() || on("worship")>
                <SearchField />
            </Show>
            <Show when=move || !phone.get()>
                <StageLayoutSelect />
                <StageTextModePicker />
            </Show>
            // Piesne and Biblia have the stage under their lists.
            <Show when=move || !phone.get() && !on("worship") && !on("bible")>
                <div class="bar-stage" data-role="stage-status">
                    <DisplayCount />
                    <ClearKey />
                </div>
            </Show>
            <Show when=move || phone.get() && on("worship")>
                <AbletonKeys />
            </Show>
            <Modes />
            <Show when=move || !phone.get()>
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="view-toggle"
                    data-view=SETTINGS_VIEW
                    data-active=move || bool_attr(on(SETTINGS_VIEW))
                    aria-pressed=move || bool_attr(on(SETTINGS_VIEW))
                    aria-label=label_of(SETTINGS_VIEW)
                    title=label_of(SETTINGS_VIEW)
                    on:click=move |_| set_view(ctx.view, SETTINGS_VIEW)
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
                    on:click=move |_| open_more_sheet(&op)
                >
                    {icon(MORE)}
                </button>
            </Show>
            <Show when=move || phone.get() && on("worship")>
                <StageStrip />
            </Show>
            <Show when=move || phone.get() && on("bible")>
                <VerseStrip />
            </Show>
        </header>
    }
}

/// Piesne and Biblia; the other sections are in the menu Stránky.
#[component]
fn Sections() -> impl IntoView {
    let view = use_ctx!(AppContext).view;
    let sections = VIEWS
        .into_iter()
        .filter(|(id, _)| DIRECT_VIEWS.contains(id));
    let buttons = sections.map(|(id, label)| {
        let is_shown = move || view.with(|now| now == id);
        view! {
            <button
                type="button"
                data-role="view-toggle"
                data-view=id
                data-active=move || bool_attr(is_shown())
                aria-current=move || is_shown().then_some("page")
                on:click=move |_| set_view(view, id)
            >
                {label}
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
        match ctx.view.with(|view| view.clone()).as_str() {
            "worship" => ctx.song_open.get().then(|| {
                let song = shown.with(|song| song.as_ref().map(|song| song.name.clone()));
                song.unwrap_or_else(|| label_of("worship").to_string())
            }),
            "bible" => ctx.prepared_name.get().filter(|_| ctx.prepared_open.get()),
            _ => None,
        }
    });
    let song_open = move || over.with(Option::is_some);
    let title = move || {
        over.get()
            .unwrap_or_else(|| ctx.view.with(|view| label_of(view).to_string()))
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
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let on_input = move |ev| {
        let asked: String = event_target_value(&ev);
        op.search_open.set(!asked.is_empty());
        op.search_query.set(asked);
    };
    let on_clear = move |_| {
        op.search_query.set(String::new());
        op.search_open.set(false);
        ctx.search_results.set(Vec::new());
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
    let button = move |mode: &'static str, class: &'static str, label: &'static str| {
        let is_on = move || ctx.mode.with(|now| now == mode);
        view! {
            <button
                type="button"
                class=class
                data-role="mode-toggle"
                data-mode=mode
                data-active=move || bool_attr(is_on())
                aria-pressed=move || bool_attr(is_on())
                on:click=move |_| {
                    // A tap on a button leaves the focus in the field (iOS Safari).
                    save_what_is_typed(ctx, op);
                    ctx.mode.set(mode.to_string());
                    crate::state::session::set("mode", mode);
                }
            >
                {label}
            </button>
        }
    };
    view! {
        <div class="ws-modes bar-modes" role="group" aria-label="Režim">
            {button("live", "ws-live", "Naživo")}
            {button("edit", "ws-edit", "Úprava")}
        </div>
    }
}
