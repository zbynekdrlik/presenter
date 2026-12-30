use leptos::prelude::*;
use presenter_api::library::libraries::{
    AddLibrary, DeleteLibrary, Favorite, Name, RenameLibrary, SetFavorite,
};
use presenter_core::LibraryId;

use super::catalog_open::open_library;
use super::icon::{icon, STAR};
use super::modal::{first_on_a_computer, submit, ticked, Dialog, DialogBox};
use crate::api::call::call;
use crate::components::list_head::unread;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::read::Read;
use crate::utils::dom_attr::bool_attr;

/// The dialog with all libraries, and the one that makes or changes a library.
#[component]
pub fn LibraryModals() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;
    let dialog = op.dialog;

    let name = RwSignal::new(String::new());
    // The star somebody set here; None = the stored one, which may come later.
    let set_star = RwSignal::new(None::<bool>);
    let stored_star = move || match dialog.get() {
        Some(Dialog::Library(id)) => catalog
            .favorites
            .with(|read| read.here().map(|favorites| favorites.contains(&id))),
        _ => Some(false),
    };

    let lists = move || dialog.get() == Some(Dialog::Libraries);
    let edits = move || matches!(dialog.get(), Some(Dialog::Library(_) | Dialog::NewLibrary));
    let is_new = move || dialog.get() == Some(Dialog::NewLibrary);
    let name_of = move |id: LibraryId| {
        catalog.libraries.with_untracked(|libraries| {
            let library = libraries.rows().iter().find(|library| library.id == id)?;
            Some(library.name.clone())
        })
    };

    Effect::new(move || match dialog.get() {
        Some(Dialog::Library(id)) => {
            if let Some(now) = name_of(id) {
                name.set(now);
                set_star.set(None);
            }
        }
        Some(Dialog::NewLibrary) => {
            name.set(String::new());
            set_star.set(None);
        }
        _ => {}
    });

    let on_save = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let name = name.get_untracked().trim().to_string();
        if name.is_empty() {
            return;
        }
        let star = set_star.get_untracked();
        let edited = match dialog.get_untracked() {
            Some(Dialog::Library(id)) => Some(id),
            _ => None,
        };
        submit(ctx, op, "Knižnica sa neuložila", async move {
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
            if let Some(favorite) = star {
                call(SetFavorite, id, Favorite { favorite }).await?;
            }
            catalog.read_again().await;
            Ok("Knižnica uložená".to_string())
        });
    };

    let on_delete = move |_| {
        let Some(Dialog::Library(id)) = dialog.get_untracked() else {
            return;
        };
        let name = name_of(id).unwrap_or_default();
        ctx.talk.ask(
            format!("Zmazať knižnicu „{name}“?"),
            "Zmazať",
            move || {
                submit(ctx, op, "Knižnica sa nezmazala", async move {
                    call(DeleteLibrary, id, ()).await?;
                    catalog.read_again().await;
                    Ok("Knižnica zmazaná".to_string())
                });
            },
        );
    };

    let star = move |id: LibraryId, favorite: bool| {
        leptos::task::spawn_local(async move {
            match call(SetFavorite, id, Favorite { favorite }).await {
                Ok(()) => catalog.read_again().await,
                Err(err) => ctx.talk.failed("Hviezdička sa neuložila", &err),
            }
        });
    };

    view! {
        <DialogBox
            role="library-modal"
            open=Signal::derive(lists)
            title="Všetky knižnice"
            close_role="library-modal-close"
            beside_closes=true
        >
            {move || {
                let is_here = catalog.libraries.with(|read| read.here().is_some());
                let words = catalog.favorites.with(|read| read.failed().map(str::to_string));
                words
                    .filter(|_| is_here)
                    .map(|words| unread(catalog, "library-modal-stars-unread", words))
            }}
            <div class="ask-list" data-role="library-modal-list">
                {move || {
                    let favorites = catalog.favorites.get();
                    let libraries = match catalog.libraries.get() {
                        Read::Underway => return ().into_any(),
                        Read::Failed(words) => return unread(catalog, "library-modal-unread", words),
                        Read::Here(libraries) => libraries,
                    };
                    libraries.into_iter().map(|library| {
                        let id = library.id;
                        let known = favorites.here().map(|favorites| favorites.contains(&id));
                        let is_favorite = known.unwrap_or_default();
                        view! {
                            <div class="ask-row" data-role="library-row" data-library-id=id.to_string()>
                                <button
                                    type="button"
                                    class="ws-button ws-icon star"
                                    data-role="library-row-favorite"
                                    aria-label="V zozname vľavo"
                                    aria-pressed=bool_attr(is_favorite)
                                    disabled=known.is_none()
                                    on:click=move |_| star(id, !is_favorite)
                                >
                                    {icon(STAR)}
                                </button>
                                <button
                                    type="button"
                                    class="ws-row"
                                    data-role="library-row-open"
                                    on:click=move |_| {
                                        dialog.set(None);
                                        open_library(ctx, id);
                                    }
                                >
                                    <span>{library.name}</span>
                                    <i>{library.presentation_count}</i>
                                </button>
                            </div>
                        }
                    }).collect_view().into_any()
                }}
            </div>
        </DialogBox>

        <DialogBox
            role="library-edit-modal"
            open=Signal::derive(edits)
            title=Signal::derive(move || if is_new() { "Nová knižnica" } else { "Upraviť knižnicu" })
        >
            <form data-role="library-edit-form" on:submit=on_save>
                <label class="ws-named">
                    <span>"Názov knižnice"</span>
                    <input
                        type="text"
                        class="ws-field"
                        data-role="library-edit-name"
                        data-ws-first=first_on_a_computer(ctx)
                        autocomplete="off"
                        required
                        minlength="1"
                        maxlength="120"
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
                    />
                </label>
                <label class="ws-tick">
                    <input
                        type="checkbox"
                        data-role="library-edit-favorite"
                        prop:checked=move || set_star.get().or_else(stored_star).unwrap_or_default()
                        prop:disabled=move || stored_star().is_none()
                        on:change=move |ev| set_star.set(Some(ticked(&ev)))
                    />
                    <span>"Zobraziť v zozname vľavo"</span>
                </label>
                <footer class="ws-foot">
                    <button
                        type="button"
                        class="ws-button ws-bad"
                        data-role="library-edit-delete"
                        hidden=is_new
                        prop:disabled=move || op.submitting.get()
                        on:click=on_delete
                    >"Zmazať"</button>
                    <button
                        type="button"
                        class="ws-button"
                        data-role="library-edit-cancel"
                        on:click=move |_| dialog.set(None)
                    >"Zrušiť"</button>
                    <button
                        type="submit"
                        class="ws-button ws-main"
                        data-role="library-edit-save"
                        prop:disabled=move || op.submitting.get()
                    >"Uložiť"</button>
                </footer>
            </form>
        </DialogBox>
    }
}
