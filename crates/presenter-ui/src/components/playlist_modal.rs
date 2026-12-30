use leptos::prelude::*;
use presenter_api::library::playlists::{
    AddPlaylist, DeletePlaylist, EditPlaylist, NewPlaylist, PlaylistEdit,
};
use presenter_core::PlaylistId;

use super::catalog_open::open_playlist;
use super::icon::{icon, STAR};
use super::modal::{first_on_a_computer, submit, ticked, Dialog, DialogBox};
use crate::api::call::call;
use crate::components::list_head::unread;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::read::Read;
use crate::utils::dom_attr::bool_attr;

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
            let playlist = playlists.rows().iter().find(|playlist| playlist.id == id)?;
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
        submit(ctx, op, "Playlist sa neuložil", async move {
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
        ctx.talk.ask(
            format!("Zmazať playlist „{name}“?"),
            "Zmazať",
            move || {
                submit(ctx, op, "Playlist sa nezmazal", async move {
                    call(DeletePlaylist, id, ()).await?;
                    catalog.read_again().await;
                    Ok("Playlist zmazaný".to_string())
                });
            },
        );
    };

    let show_on_the_left = move |id: PlaylistId, show: bool| {
        let edit = PlaylistEdit {
            name: None,
            show_in_dashboard: Some(show),
        };
        leptos::task::spawn_local(async move {
            match call(EditPlaylist, id, edit).await {
                Ok(_) => catalog.read_again().await,
                Err(err) => ctx.talk.failed("Hviezdička sa neuložila", &err),
            }
        });
    };

    view! {
        <DialogBox
            role="playlist-modal"
            open=Signal::derive(lists)
            title="Všetky playlisty"
            close_role="playlist-modal-close"
            beside_closes=true
        >
            <div class="ask-list" data-role="playlist-modal-list">
                {move || {
                    let playlists = match catalog.playlists.get() {
                        Read::Underway => return ().into_any(),
                        Read::Failed(words) => return unread(catalog, "playlist-modal-unread", words),
                        Read::Here(playlists) => playlists,
                    };
                    playlists.into_iter().map(|playlist| {
                        let id = playlist.id;
                        let is_shown = playlist.show_in_dashboard;
                        view! {
                            <div class="ask-row" data-role="playlist-row" data-playlist-id=id.to_string()>
                                <button
                                    type="button"
                                    class="ws-button ws-icon star"
                                    data-role="playlist-row-dashboard"
                                    aria-label="V zozname vľavo"
                                    aria-pressed=bool_attr(is_shown)
                                    on:click=move |_| show_on_the_left(id, !is_shown)
                                >
                                    {icon(STAR)}
                                </button>
                                <button
                                    type="button"
                                    class="ws-row"
                                    data-role="playlist-row-open"
                                    on:click=move |_| {
                                        dialog.set(None);
                                        open_playlist(ctx, id);
                                    }
                                >
                                    <span>{playlist.name}</span>
                                    <i>{playlist.entries.len()}</i>
                                </button>
                            </div>
                        }
                    }).collect_view().into_any()
                }}
            </div>
        </DialogBox>

        <DialogBox
            role="playlist-edit-modal"
            open=Signal::derive(edits)
            title=Signal::derive(move || if is_new() { "Nový playlist" } else { "Upraviť playlist" })
        >
            <form data-role="playlist-edit-form" on:submit=on_save>
                <label class="ws-named">
                    <span>"Názov playlistu"</span>
                    <input
                        type="text"
                        class="ws-field"
                        data-role="playlist-edit-name"
                        data-ws-first=first_on_a_computer(ctx)
                        autocomplete="off"
                        required
                        minlength="1"
                        maxlength="160"
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
                    />
                </label>
                <label class="ws-tick">
                    <input
                        type="checkbox"
                        data-role="playlist-edit-dashboard"
                        prop:checked=move || shown.get()
                        on:change=move |ev| shown.set(ticked(&ev))
                    />
                    <span>"Zobraziť v zozname vľavo"</span>
                </label>
                <footer class="ws-foot">
                    <button
                        type="button"
                        class="ws-button ws-bad"
                        data-role="playlist-edit-delete"
                        hidden=is_new
                        prop:disabled=move || op.submitting.get()
                        on:click=on_delete
                    >"Zmazať"</button>
                    <button
                        type="button"
                        class="ws-button"
                        data-role="playlist-edit-cancel"
                        on:click=move |_| dialog.set(None)
                    >"Zrušiť"</button>
                    <button
                        type="submit"
                        class="ws-button ws-main"
                        data-role="playlist-edit-save"
                        prop:disabled=move || op.submitting.get()
                    >"Uložiť"</button>
                </footer>
            </form>
        </DialogBox>
    }
}
