use leptos::prelude::*;
use presenter_api::library::playlists::{
    AddPlaylist, DeletePlaylist, EditPlaylist, NewPlaylist, PlaylistEdit,
};
use presenter_core::PlaylistId;

use super::catalog_open::open_playlist;
use super::modal::{confirm, is_beside, submit, ticked, Dialog};
use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;

/// The dialog with all playlists, and the one that makes or changes a playlist.
#[component]
pub fn PlaylistModals() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;
    let dialog = op.dialog;

    let name = RwSignal::new(String::new());
    let shown = RwSignal::new(false);

    let lists = move || dialog.get() == Some(Dialog::Playlists);
    let edits = move || {
        matches!(
            dialog.get(),
            Some(Dialog::Playlist(_) | Dialog::NewPlaylist)
        )
    };
    let is_new = move || dialog.get() == Some(Dialog::NewPlaylist);
    // Its name and whether it is in the list on the left.
    let now = move |id: PlaylistId| {
        catalog.playlists.with_untracked(|playlists| {
            let playlist = playlists.iter().find(|playlist| playlist.id == id)?;
            Some((playlist.name.clone(), playlist.show_in_dashboard))
        })
    };

    Effect::new(move || match dialog.get() {
        Some(Dialog::Playlist(id)) => {
            if let Some((name_now, shown_now)) = now(id) {
                name.set(name_now);
                shown.set(shown_now);
            }
        }
        Some(Dialog::NewPlaylist) => {
            name.set(String::new());
            shown.set(false);
        }
        _ => {}
    });

    let on_save = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let name = name.get_untracked().trim().to_string();
        if name.is_empty() {
            return;
        }
        let show_in_dashboard = shown.get_untracked();
        let edited = match dialog.get_untracked() {
            Some(Dialog::Playlist(id)) => Some(id),
            _ => None,
        };
        submit(ctx, op, "Chyba", async move {
            if let Some(id) = edited {
                let edit = PlaylistEdit {
                    name: Some(name),
                    show_in_dashboard: Some(show_in_dashboard),
                };
                call(EditPlaylist, id, edit).await?;
            } else {
                let new = NewPlaylist {
                    name,
                    show_in_dashboard,
                };
                call(AddPlaylist, (), new).await?;
            }
            catalog.read_again().await;
            Ok("Playlist uložený".to_string())
        });
    };

    let on_delete = move |_| {
        let Some(Dialog::Playlist(id)) = dialog.get_untracked() else {
            return;
        };
        let name = now(id).map(|(name, _)| name).unwrap_or_default();
        if !confirm(&format!("Zmazať playlist „{name}“?")) {
            return;
        }
        submit(ctx, op, "Playlist sa nezmazal", async move {
            call(DeletePlaylist, id, ()).await?;
            catalog.read_again().await;
            Ok("Playlist zmazaný".to_string())
        });
    };

    let show_on_the_left = move |id: PlaylistId, show: bool| {
        let edit = PlaylistEdit {
            name: None,
            show_in_dashboard: Some(show),
        };
        leptos::task::spawn_local(async move {
            match call(EditPlaylist, id, edit).await {
                Ok(_) => catalog.read_again().await,
                Err(err) => ctx.show_toast(&format!("Chyba: {err}"), "error"),
            }
        });
    };

    view! {
        // Playlist list modal
        <div class="operator__playlist-modal" data-role="playlist-modal"
            data-open=move || if lists() { "true" } else { "false" }
            style:display=move || if lists() { "flex" } else { "none" }
            on:click=move |ev| {
                if is_beside(&ev, "operator__playlist-modal") {
                    dialog.set(None);
                }
            }
        >
            <div class="operator__playlist-modal-panel">
                <header class="operator__playlist-modal-header">
                    <h3>"Všetky playlisty"</h3>
                    <button
                        type="button"
                        class="operator__playlist-modal-close"
                        data-role="playlist-modal-close"
                        aria-label="Zavrieť"
                        on:click=move |_| dialog.set(None)
                    >{"\u{00D7}"}</button>
                </header>
                <div class="operator__playlist-modal-body" data-role="playlist-modal-list">
                    {move || {
                        catalog.playlists.get().into_iter().map(|playlist| {
                            let id = playlist.id;
                            let is_shown = playlist.show_in_dashboard;
                            view! {
                                <div class="operator__playlist-modal-item operator__list-row"
                                    data-role="playlist-row"
                                    data-playlist-id=id.to_string()
                                >
                                    <button
                                        type="button"
                                        class="operator__list-action operator__list-action--icon operator__list-action--star"
                                        data-action="playlist-toggle-dashboard"
                                        data-role="playlist-row-dashboard"
                                        attr:aria-pressed=if is_shown { "true" } else { "false" }
                                        on:click=move |ev: leptos::ev::MouseEvent| {
                                            ev.stop_propagation();
                                            show_on_the_left(id, !is_shown);
                                        }
                                    >
                                        {if is_shown { "\u{2605}" } else { "\u{2606}" }}
                                    </button>
                                    <button type="button" class="operator__list-button" data-role="playlist-row-open" on:click=move |_| {
                                        dialog.set(None);
                                        open_playlist(ctx, id);
                                    }>
                                        <span class="operator__list-label">{playlist.name}</span>
                                        <span class="operator__list-meta">{playlist.entries.len()}</span>
                                    </button>
                                </div>
                            }
                        }).collect::<Vec<_>>()
                    }}
                </div>
            </div>
        </div>

        // Playlist edit/create modal
        <div class="operator__library-edit operator__playlist-edit" data-role="playlist-edit-modal"
            data-mode=move || if is_new() { "create" } else { "edit" }
            data-open=move || if edits() { "true" } else { "false" }
            style:display=move || if edits() { "flex" } else { "none" }
        >
            <div class="operator__library-edit-panel">
                <form class="operator__library-edit-form" data-role="playlist-edit-form"
                    on:submit=on_save
                >
                    <header class="operator__library-edit-header">
                        <h3 data-role="playlist-edit-title">
                            {move || if is_new() { "Nový playlist" } else { "Upraviť playlist" }}
                        </h3>
                    </header>
                    <div class="operator__library-edit-body">
                        <label>
                            <span>"Názov playlistu"</span>
                            <input
                                type="text"
                                data-role="playlist-edit-name"
                                autocomplete="off"
                                required
                                minlength="1"
                                maxlength="160"
                                prop:value=move || name.get()
                                on:input=move |ev| name.set(event_target_value(&ev))
                            />
                        </label>
                        <label class="operator__library-edit-favorite">
                            <input
                                type="checkbox"
                                data-role="playlist-edit-dashboard"
                                prop:checked=move || shown.get()
                                on:change=move |ev| shown.set(ticked(&ev))
                            />
                            <span>"Zobraziť v zozname vľavo"</span>
                        </label>
                    </div>
                    <footer class="operator__library-edit-footer">
                        <button
                            type="button"
                            class="operator__library-edit-delete"
                            data-role="playlist-edit-delete"
                            style:display=move || if is_new() { "none" } else { "inline-block" }
                            prop:disabled=move || op.submitting.get()
                            on:click=on_delete
                        >"Zmazať playlist"</button>
                        <div class="operator__library-edit-actions">
                            <button type="button" data-role="playlist-edit-cancel"
                                on:click=move |_| dialog.set(None)
                            >"Zrušiť"</button>
                            <button type="submit" data-role="playlist-edit-save"
                                prop:disabled=move || op.submitting.get()
                            >"Uložiť"</button>
                        </div>
                    </footer>
                </form>
            </div>
        </div>
    }
}
