//! #555 "Zmazané piesne" (trash) card: soft-deleted songs with restore.
//! #644: extended with trashed LIBRARIES in the SAME card (settled: no new
//! surface/tab) — restoring a library is cascade-scoped (see
//! `Repository::restore_library`'s doc comment): it brings back exactly the
//! songs ITS OWN deletion cascaded, leaving an independently-trashed song in
//! the song list below untouched — so a library restore also refreshes the
//! song list, in case a cascaded song needs to disappear from it too.

use crate::components::talk::Talk;
use leptos::prelude::*;
use presenter_api::library::libraries::{ListTrashedLibraries, RestoreLibrary, TrashedLibrary};
use presenter_api::library::songs::{ListTrashedSongs, RestoreSong, TrashedSong};
use presenter_core::{LibraryId, PresentationId};

use super::format_timestamp;
use crate::api::call::call;
use crate::components::unread::Unread;
use crate::state::read::{ask_again, renew, Read};

#[component]
pub fn TrashCard() -> impl IntoView {
    let talk = use_ctx!(Talk);
    let songs = RwSignal::new(Read::<Vec<TrashedSong>>::Underway);
    let libraries = RwSignal::new(Read::<Vec<TrashedLibrary>>::Underway);

    // What stands there when a list cannot be read is said in the list.
    let read = move || async move {
        let _ = renew(songs, call(ListTrashedSongs, (), ()).await);
        let _ = renew(libraries, call(ListTrashedLibraries, (), ()).await);
    };
    leptos::task::spawn_local(read());
    let read_anew = Callback::new(move |()| {
        ask_again(songs);
        ask_again(libraries);
        leptos::task::spawn_local(read());
    });

    // Both lists again: a library brings its own songs back with it.
    let restore = move |id: PresentationId| {
        leptos::task::spawn_local(async move {
            match call(RestoreSong, id, ()).await {
                Ok(()) => talk.good("Pieseň obnovená"),
                Err(err) => talk.failed("Obnovenie zlyhalo", &err),
            }
            read().await;
        });
    };
    let restore_library = move |id: LibraryId| {
        leptos::task::spawn_local(async move {
            match call(RestoreLibrary, id, ()).await {
                Ok(()) => talk.good("Knižnica obnovená"),
                Err(err) => talk.failed("Obnovenie zlyhalo", &err),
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
                {move || songs.with(|read| nothing(read, "trash-empty", "Kôš je prázdny.", read_anew))}
                    <For
                        each=move || songs.with(|read| read.rows().to_vec())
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
                {move || {
                    let words = "Kôš knižníc je prázdny.";
                    libraries.with(|read| nothing(read, "trash-libraries-empty", words, read_anew))
                }}
                    <For
                        each=move || libraries.with(|read| read.rows().to_vec())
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
            </div>
        </section>
    }
}

/// What stands in a bin with no rows.
fn nothing<T>(
    read: &Read<Vec<T>>,
    role: &'static str,
    empty: &'static str,
    again: Callback<()>,
) -> Option<AnyView> {
    let words = match read {
        Read::Here(rows) if !rows.is_empty() => return None,
        Read::Here(_) => empty,
        Read::Underway => "Načítavam…",
        Read::Failed(words) => {
            let words = words.clone();
            let view = view! { <Unread role="trash-unread" words=words again=again /> };
            return Some(view.into_any());
        }
    };
    Some(view! { <p class="settings__empty" data-role=role>{words}</p> }.into_any())
}
