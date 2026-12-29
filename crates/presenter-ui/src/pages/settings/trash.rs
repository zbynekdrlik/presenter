//! #555 "Zmazané piesne" (trash) card: soft-deleted songs with restore.
//! #644: extended with trashed LIBRARIES in the SAME card (settled: no new
//! surface/tab) — restoring a library is cascade-scoped (see
//! `Repository::restore_library`'s doc comment): it brings back exactly the
//! songs ITS OWN deletion cascaded, leaving an independently-trashed song in
//! the song list below untouched — so a library restore also refreshes the
//! song list, in case a cascaded song needs to disappear from it too.

use leptos::prelude::*;
use presenter_api::library::libraries::{ListTrashedLibraries, RestoreLibrary, TrashedLibrary};
use presenter_api::library::songs::{ListTrashedSongs, RestoreSong, TrashedSong};
use presenter_core::{LibraryId, PresentationId};

use super::{format_timestamp, ToastHandle};
use crate::api::call::call;

#[component]
pub fn TrashCard(toast: ToastHandle) -> impl IntoView {
    let songs = RwSignal::new(Vec::<TrashedSong>::new());
    let libraries = RwSignal::new(Vec::<TrashedLibrary>::new());

    let read = move || async move {
        if let Ok(list) = call(ListTrashedSongs, (), ()).await {
            songs.set(list);
        }
        if let Ok(list) = call(ListTrashedLibraries, (), ()).await {
            libraries.set(list);
        }
    };
    leptos::task::spawn_local(read());

    // Both lists again: a library brings its own songs back with it.
    let restore = move |id: PresentationId| {
        leptos::task::spawn_local(async move {
            match call(RestoreSong, id, ()).await {
                Ok(()) => toast.show("Pieseň obnovená", "success"),
                Err(err) => toast.show(&format!("Obnovenie zlyhalo: {err}"), "error"),
            }
            read().await;
        });
    };
    let restore_library = move |id: LibraryId| {
        leptos::task::spawn_local(async move {
            match call(RestoreLibrary, id, ()).await {
                Ok(()) => toast.show("Knižnica obnovená", "success"),
                Err(err) => toast.show(&format!("Obnovenie zlyhalo: {err}"), "error"),
            }
            read().await;
        });
    };

    view! {
        <section class="settings__card" data-role="trash-card">
            <header class="settings__card-header">
                <div>
                    <h2>"Zmazané piesne"</h2>
                    <p>"Obnov omylom zmazanú pieseň (uchované 30 dní)."</p>
                </div>
            </header>
            <div class="settings__list" data-role="trash-list">
                <Show
                    when=move || !songs.get().is_empty()
                    fallback=|| view! { <p class="settings__empty">"Kôš je prázdny."</p> }
                >
                    <For
                        each=move || songs.get()
                        key=|item| item.id
                        children=move |item: TrashedSong| {
                            let id = item.id;
                            view! {
                                <div
                                    class="settings__row"
                                    data-role="trash-row"
                                    data-song-name=item.name.clone()
                                >
                                    <div>
                                        <span class="settings__row-title">{item.name.clone()}</span>
                                        <span class="settings__row-sub">
                                            {item.library_name.clone()}
                                            " · "
                                            {format_timestamp(item.deleted_at)}
                                        </span>
                                    </div>
                                    <button
                                        class="ws-button ws-quiet"
                                        data-role="restore-btn"
                                        on:click=move |_| restore(id)
                                    >
                                        "Obnoviť"
                                    </button>
                                </div>
                            }
                        }
                    />
                </Show>
            </div>
        </section>
        <section class="settings__card" data-role="trash-libraries-card">
            <header class="settings__card-header">
                <div>
                    <h2>"Zmazané knižnice"</h2>
                    <p>"Obnov omylom zmazanú knižnicu — vráti sa aj s piesňami, ktoré zmazala spolu s ňou."</p>
                </div>
            </header>
            <div class="settings__list" data-role="trash-libraries-list">
                <Show
                    when=move || !libraries.get().is_empty()
                    fallback=|| {
                        view! {
                            <p class="settings__empty" data-role="trash-libraries-empty">
                                "Kôš knižníc je prázdny."
                            </p>
                        }
                    }
                >
                    <For
                        each=move || libraries.get()
                        key=|item| item.id
                        children=move |item: TrashedLibrary| {
                            let id = item.id;
                            view! {
                                <div
                                    class="settings__row"
                                    data-role="trash-library-row"
                                    data-library-name=item.name.clone()
                                >
                                    <div>
                                        <span class="settings__row-title">{item.name.clone()}</span>
                                        <span class="settings__row-sub">
                                            {format_timestamp(item.deleted_at)}
                                        </span>
                                    </div>
                                    <button
                                        class="ws-button ws-quiet"
                                        data-role="restore-library-btn"
                                        on:click=move |_| restore_library(id)
                                    >
                                        "Obnoviť"
                                    </button>
                                </div>
                            }
                        }
                    />
                </Show>
            </div>
        </section>
    }
}
