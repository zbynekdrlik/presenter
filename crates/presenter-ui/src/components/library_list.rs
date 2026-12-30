use leptos::prelude::*;
use presenter_core::LibrarySummary;

use super::icon::{icon, DOTS_DOWN};
use super::list_head::{list_head, unread, Kind};
use crate::components::catalog_open::open_library;
use crate::components::modal::{self, Dialog};
use crate::state::app_context::AppContext;
use crate::state::catalog::Opened;
use crate::state::operator::OperatorState;
use crate::state::read::Read;
use crate::utils::dom_attr::bool_attr;

const KIND: Kind = Kind {
    title: "Knižnice",
    all: "Všetky knižnice",
    all_role: "library-more",
    all_dialog: Dialog::Libraries,
    new: "Nová knižnica",
    new_role: "library-create",
    new_dialog: Dialog::NewLibrary,
};

/// The favourites and the open one; without favourites all, by name.
#[component]
pub fn LibraryList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;

    let rows = move || {
        let mut libraries = match catalog.libraries.get() {
            Read::Here(libraries) if libraries.is_empty() => return none("Žiadne knižnice."),
            Read::Here(libraries) => libraries,
            Read::Underway => return none("Načítavam knižnice…"),
            Read::Failed(words) => {
                let view = unread(catalog, "library-list-unread", words);
                return view! { <li>{view}</li> }.into_any();
            }
        };
        let favorites = catalog.favorites.get();
        let favorites = favorites.here().cloned().unwrap_or_default();
        let opened = catalog.opened.get().and_then(Opened::library);
        if favorites.is_empty() {
            libraries.sort_by_key(|library| library.name.to_lowercase());
        } else {
            libraries
                .retain(|library| favorites.contains(&library.id) || opened == Some(library.id));
        }
        if libraries.is_empty() {
            return none("Obľúbené knižnice si označ hviezdičkou v Nastaveniach.");
        }
        let rows = libraries.into_iter().map(|library| row(ctx, op, library));
        rows.collect_view().into_any()
    };

    view! {
        {list_head(op, KIND, move || catalog.libraries.with(|read| read.here().map(Vec::len)))}
        <ul class="list" data-role="library-list">{rows}</ul>
    }
}

fn none(words: &'static str) -> AnyView {
    view! { <li class="list-none">{words}</li> }.into_any()
}

fn row(ctx: AppContext, op: OperatorState, library: LibrarySummary) -> impl IntoView {
    let id = library.id;
    let is_open = move || ctx.catalog.is_open(Opened::Library(id));
    view! {
        <li class="list-row" data-library-id=id.to_string()>
            <button
                type="button"
                class="ws-row"
                data-role="library-item"
                data-library-id=id.to_string()
                data-active=move || bool_attr(is_open())
                aria-current=move || is_open().then_some("true")
                on:click=move |_| open_library(ctx, id)
            >
                <span>{library.name}</span>
                <i data-role="library-count">{library.presentation_count}</i>
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-action="library-edit"
                data-role="library-edit"
                data-library-id=id.to_string()
                aria-label="Upraviť knižnicu"
                title="Upraviť knižnicu"
                on:click=move |_| modal::open(op, Dialog::Library(id))
            >
                {icon(DOTS_DOWN)}
            </button>
        </li>
    }
}
