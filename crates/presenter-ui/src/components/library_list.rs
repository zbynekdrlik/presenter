use leptos::prelude::*;

use crate::components::catalog_open::open_library;
use crate::components::modal::Dialog;
use crate::state::app_context::AppContext;
use crate::state::catalog::Opened;
use crate::state::operator::OperatorState;

#[component]
pub fn LibraryList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    let catalog = ctx.catalog;

    view! {
        <section class="operator__group operator__group--libraries">
            <header class="operator__group-header">
                <h2>"Knižnice"</h2>
                <div class="operator__group-controls">
                    <button
                        type="button"
                        class="operator__group-count"
                        data-role="library-more"
                        aria-label="Zobraziť všetky knižnice"
                        title=move || format!("Všetky knižnice ({})", catalog.libraries.with(Vec::len))
                        on:click=move |_| op.dialog.set(Some(Dialog::Libraries))
                    >
                        // #875: a phone shows the count, a desktop the ⋯ (mockup v3).
                        <span class="operator__group-count-value">
                            {move || catalog.libraries.with(Vec::len).to_string()}
                        </span>
                        <span class="operator__group-more-icon" aria-hidden="true">"\u{22ef}"</span>
                    </button>
                    <button
                        type="button"
                        data-role="library-create"
                        aria-label="Nová knižnica"
                        title="Nová knižnica"
                        on:click=move |_| op.dialog.set(Some(Dialog::NewLibrary))
                    >"+"</button>
                </div>
            </header>
            <ul class="operator__list" data-role="library-list">
                {move || {
                    let libs = catalog.libraries.get();
                    let favs = catalog.favorites.get();
                    let opened = catalog.opened.get().and_then(Opened::library);

                    // Not read yet: never claim there are none.
                    if libs.is_empty() && !catalog.libraries_read.get() {
                        return view! {
                            <li class="operator__favorites-empty">
                                "Načítavam knižnice…"
                            </li>
                        }.into_any();
                    }

                    if libs.is_empty() {
                        return view! {
                            <li class="operator__favorites-empty">
                                "Žiadne knižnice."
                            </li>
                        }.into_any();
                    }

                    // Match JS behavior: if no favorites configured, show ALL libraries sorted
                    // Otherwise show favorites + active library
                    let visible: Vec<_> = if favs.is_empty() {
                        // No favorites - show all libraries sorted alphabetically
                        let mut all = libs.clone();
                        all.sort_by_key(|a| a.name.to_lowercase());
                        all
                    } else {
                        // Show favorites + active library (JS behavior)
                        libs.into_iter()
                            .filter(|lib| favs.contains(&lib.id) || opened == Some(lib.id))
                            .collect()
                    };

                    if visible.is_empty() {
                        return view! {
                            <li class="operator__favorites-empty">
                                "Obľúbené knižnice si označ hviezdičkou v Nastaveniach."
                            </li>
                        }.into_any();
                    }

                    view! {
                        <div class="operator__favorites">
                            {visible.into_iter().map(|lib| {
                                let id = lib.id;
                                let is_active = move || catalog.is_open(Opened::Library(id));

                                view! {
                                    <li class="operator__list-item operator__list-row" data-library-id=id.to_string()>
                                        <button
                                            type="button"
                                            class="operator__list-button"
                                            data-role="library-item"
                                            data-library-id=id.to_string()
                                            data-active=move || if is_active() { "true" } else { "false" }
                                            on:click=move |_| open_library(ctx, id)
                                        >
                                            <span class="operator__list-label">{lib.name}</span>
                                            <span class="operator__list-meta" data-role="library-count">{lib.presentation_count}</span>
                                        </button>
                                        <div class="operator__list-actions">
                                            <button
                                                type="button"
                                                class="operator__list-action operator__list-action--icon operator__list-action--menu"
                                                data-action="library-edit"
                                                data-role="library-edit"
                                                data-library-id=id.to_string()
                                                aria-label="Upraviť knižnicu"
                                                on:click=move |ev: leptos::ev::MouseEvent| {
                                                    ev.stop_propagation();
                                                    op.dialog.set(Some(Dialog::Library(id)));
                                                }
                                            >
                                                "\u{22ee}"
                                            </button>
                                        </div>
                                    </li>
                                }
                            }).collect_view()}
                        </div>
                    }.into_any()
                }}
            </ul>
        </section>
    }
}
