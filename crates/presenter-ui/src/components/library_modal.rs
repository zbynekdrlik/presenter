use leptos::prelude::*;
use presenter_api::library::libraries::{
    AddLibrary, DeleteLibrary, Favorite, Name, RenameLibrary, SetFavorite,
};
use presenter_core::LibraryId;

use super::catalog_open::open_library;
use super::modal::{confirm, is_beside, submit, ticked, Dialog};
use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;

/// The dialog with all libraries, and the one that makes or changes a library.
#[component]
pub fn LibraryModals() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;
    let dialog = op.dialog;

    let name = RwSignal::new(String::new());
    let favorite = RwSignal::new(false);

    let lists = move || dialog.get() == Some(Dialog::Libraries);
    let edits = move || matches!(dialog.get(), Some(Dialog::Library(_) | Dialog::NewLibrary));
    let is_new = move || dialog.get() == Some(Dialog::NewLibrary);
    let name_of = move |id: LibraryId| {
        catalog.libraries.with_untracked(|libraries| {
            let library = libraries.iter().find(|library| library.id == id)?;
            Some(library.name.clone())
        })
    };

    Effect::new(move || match dialog.get() {
        Some(Dialog::Library(id)) => {
            if let Some(now) = name_of(id) {
                name.set(now);
                favorite.set(catalog.favorites.with_untracked(|all| all.contains(&id)));
            }
        }
        Some(Dialog::NewLibrary) => {
            name.set(String::new());
            favorite.set(false);
        }
        _ => {}
    });

    let on_save = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let name = name.get_untracked().trim().to_string();
        if name.is_empty() {
            return;
        }
        let favorite = favorite.get_untracked();
        let edited = match dialog.get_untracked() {
            Some(Dialog::Library(id)) => Some(id),
            _ => None,
        };
        submit(ctx, op, "Chyba", async move {
            let id = match edited {
                Some(id) => {
                    call(RenameLibrary, id, Name { name }).await?;
                    id
                }
                None => {
                    let made = call(AddLibrary, (), Name { name }).await?.id;
                    // From now on the dialog is about the library it has made:
                    // trying again after a failed star makes no second one.
                    dialog.set(Some(Dialog::Library(made)));
                    made
                }
            };
            call(SetFavorite, id, Favorite { favorite }).await?;
            catalog.read_again().await;
            Ok("Knižnica uložená".to_string())
        });
    };

    let on_delete = move |_| {
        let Some(Dialog::Library(id)) = dialog.get_untracked() else {
            return;
        };
        let name = name_of(id).unwrap_or_default();
        if !confirm(&format!("Zmazať knižnicu „{name}“?")) {
            return;
        }
        submit(ctx, op, "Knižnica sa nezmazala", async move {
            call(DeleteLibrary, id, ()).await?;
            catalog.read_again().await;
            Ok("Knižnica zmazaná".to_string())
        });
    };

    let star = move |id: LibraryId, favorite: bool| {
        leptos::task::spawn_local(async move {
            match call(SetFavorite, id, Favorite { favorite }).await {
                Ok(()) => catalog.read_again().await,
                Err(err) => ctx.show_toast(&format!("Chyba: {err}"), "error"),
            }
        });
    };

    view! {
        // Library list modal
        <div class="operator__library-modal" data-role="library-modal"
            data-open=move || if lists() { "true" } else { "false" }
            style:display=move || if lists() { "flex" } else { "none" }
            on:click=move |ev| {
                if is_beside(&ev, "operator__library-modal") {
                    dialog.set(None);
                }
            }
        >
            <div class="operator__library-modal-panel">
                <header class="operator__library-modal-header">
                    <h3>"Všetky knižnice"</h3>
                    <button
                        type="button"
                        class="operator__library-modal-close"
                        data-role="library-modal-close"
                        aria-label="Zavrieť"
                        on:click=move |_| dialog.set(None)
                    >{"\u{00D7}"}</button>
                </header>
                <div class="operator__library-modal-body" data-role="library-modal-list">
                    {move || {
                        let favorites = catalog.favorites.get();
                        catalog.libraries.get().into_iter().map(|library| {
                            let id = library.id;
                            let is_favorite = favorites.contains(&id);
                            view! {
                                <div class="operator__library-modal-item operator__list-row"
                                    data-role="library-row"
                                    data-library-id=id.to_string()
                                >
                                    <button
                                        type="button"
                                        class="operator__list-action operator__list-action--icon operator__list-action--star"
                                        data-action="library-toggle-favorite"
                                        data-role="library-row-favorite"
                                        attr:aria-pressed=if is_favorite { "true" } else { "false" }
                                        on:click=move |ev: leptos::ev::MouseEvent| {
                                            ev.stop_propagation();
                                            star(id, !is_favorite);
                                        }
                                    >
                                        {if is_favorite { "\u{2605}" } else { "\u{2606}" }}
                                    </button>
                                    <button type="button" class="operator__list-button" data-role="library-row-open" on:click=move |_| {
                                        dialog.set(None);
                                        open_library(ctx, id);
                                    }>
                                        <span class="operator__list-label">{library.name}</span>
                                        <span class="operator__list-meta">{library.presentation_count}</span>
                                    </button>
                                </div>
                            }
                        }).collect::<Vec<_>>()
                    }}
                </div>
            </div>
        </div>

        // Library edit/create modal
        <div class="operator__library-edit" data-role="library-edit-modal"
            data-mode=move || if is_new() { "create" } else { "edit" }
            data-open=move || if edits() { "true" } else { "false" }
            style:display=move || if edits() { "flex" } else { "none" }
        >
            <div class="operator__library-edit-panel">
                <form class="operator__library-edit-form" data-role="library-edit-form"
                    on:submit=on_save
                >
                    <header class="operator__library-edit-header">
                        <h3 data-role="library-edit-title">
                            {move || if is_new() { "Nová knižnica" } else { "Upraviť knižnicu" }}
                        </h3>
                    </header>
                    <div class="operator__library-edit-body">
                        <label>
                            <span>"Názov knižnice"</span>
                            <input
                                type="text"
                                data-role="library-edit-name"
                                autocomplete="off"
                                required
                                minlength="1"
                                maxlength="120"
                                prop:value=move || name.get()
                                on:input=move |ev| name.set(event_target_value(&ev))
                            />
                        </label>
                        <label class="operator__library-edit-favorite">
                            <input
                                type="checkbox"
                                data-role="library-edit-favorite"
                                prop:checked=move || favorite.get()
                                on:change=move |ev| favorite.set(ticked(&ev))
                            />
                            <span>"Zobraziť v zozname vľavo"</span>
                        </label>
                    </div>
                    <footer class="operator__library-edit-footer">
                        <button
                            type="button"
                            class="operator__library-edit-delete"
                            data-role="library-edit-delete"
                            style:display=move || if is_new() { "none" } else { "inline-block" }
                            prop:disabled=move || op.submitting.get()
                            on:click=on_delete
                        >"Zmazať knižnicu"</button>
                        <div class="operator__library-edit-actions">
                            <button type="button" data-role="library-edit-cancel"
                                on:click=move |_| dialog.set(None)
                            >"Zrušiť"</button>
                            <button type="submit" data-role="library-edit-save"
                                prop:disabled=move || op.submitting.get()
                            >"Uložiť"</button>
                        </div>
                    </footer>
                </form>
            </div>
        </div>
    }
}
