use leptos::prelude::*;

use crate::components::catalog_open::CatalogOpen;
use crate::components::modal;
use crate::state::operator::OperatorState;
use crate::state::AppContext;

#[component]
pub fn LibraryList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    let open = CatalogOpen::of(&ctx);

    let on_create = {
        let op = op.clone();
        move |_| {
            op.modal_target_id.set(None);
            modal::open_modal(&op, "library-create");
        }
    };

    let on_more = {
        let op = op.clone();
        move |_| {
            modal::open_modal(&op, "library-list");
        }
    };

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
                        title=move || format!("Všetky knižnice ({})", ctx.libraries.get().len())
                        on:click=on_more
                    >
                        // #875: a phone shows the count, a desktop the ⋯ (mockup v3).
                        <span class="operator__group-count-value">
                            {move || ctx.libraries.get().len().to_string()}
                        </span>
                        <span class="operator__group-more-icon" aria-hidden="true">"\u{22ef}"</span>
                    </button>
                    <button
                        type="button"
                        data-role="library-create"
                        aria-label="Nová knižnica"
                        title="Nová knižnica"
                        on:click=on_create
                    >"+"</button>
                </div>
            </header>
            <ul class="operator__list" data-role="library-list">
                {move || {
                    let libs = ctx.libraries.get();
                    let favs = ctx.favorite_library_ids.get();
                    let active_id = ctx.selected_library_id.get();

                    // Not read yet: never claim there are none.
                    if libs.is_empty() && !ctx.libraries_loaded.get() {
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
                        libs.into_iter().filter(|lib| {
                            let id = lib.id.to_string();
                            favs.contains(&id) || active_id.as_deref() == Some(&id)
                        }).collect()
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
                                let id = lib.id.to_string();
                                let name = lib.name.clone();
                                let count = lib.presentation_count;
                                let id_for_click = id.clone();
                                let name_for_click = name.clone();
                                let id_for_edit = id.clone();
                                let id_for_row = id.clone();
                                let id_for_btn = id.clone();
                                let id_for_modal = id.clone();
                                let id_for_active = id.clone();
                                let selected_library_id = ctx.selected_library_id;
                                let op_for_edit = op.clone();

                                let is_active = Signal::derive(move || {
                                    selected_library_id.get().as_deref() == Some(id_for_active.as_str())
                                });

                                view! {
                                    <li class="operator__list-item operator__list-row" data-library-id=id_for_row>
                                        <button
                                            type="button"
                                            class="operator__list-button"
                                            data-role="library-item"
                                            data-library-id=id_for_btn
                                            data-active=move || if is_active.get() { "true" } else { "false" }
                                            on:click=move |_| {
                                                open.library(id_for_click.clone(), name_for_click.clone());
                                            }
                                        >
                                            <span class="operator__list-label">{name}</span>
                                            <span class="operator__list-meta" data-role="library-count">{count}</span>
                                        </button>
                                        <div class="operator__list-actions">
                                            <button
                                                type="button"
                                                class="operator__list-action operator__list-action--icon operator__list-action--menu"
                                                data-action="library-edit"
                                                data-role="library-edit"
                                                data-library-id=id_for_edit
                                                aria-label="Upraviť knižnicu"
                                                on:click=move |ev: leptos::ev::MouseEvent| {
                                                    ev.stop_propagation();
                                                    op_for_edit.modal_target_id.set(Some(id_for_modal.clone()));
                                                    modal::open_modal(&op_for_edit, "library-edit");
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
