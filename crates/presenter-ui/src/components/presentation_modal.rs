use leptos::prelude::*;
use presenter_api::library::libraries::Name;
use presenter_api::library::songs::{
    AddSong, AddedSong, CopySong, CopyTo, DeleteSong, ImportSong, NewSong, RenameSong,
};
use presenter_core::{LibraryId, PresentationId};
use wasm_bindgen::JsCast;

use super::modal::{confirm, submit, Dialog};
use crate::api::call::{call, upload};
use crate::state::app_context::AppContext;
use crate::state::catalog::Catalog;
use crate::state::operator::OperatorState;
use crate::state::song_load;
use crate::utils::song_parser;

/// What the dialog of a new song shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Choice,
    Paste,
    Import,
}

/// The dialog of one song (its name, a copy, deleting) and the one of a new song.
#[component]
pub fn PresentationModals() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;
    let dialog = op.dialog;

    let edit_name = RwSignal::new(String::new());
    // #570: where "Kopírovať" puts the copy.
    let copy_target = RwSignal::new(None::<LibraryId>);
    let create_name = RwSignal::new(String::new());
    let create_step = RwSignal::new(Step::Choice);
    let paste_text = RwSignal::new(String::new());

    let is_edit_open = move || matches!(dialog.get(), Some(Dialog::Song(_)));
    let is_create_open = move || dialog.get() == Some(Dialog::NewSong);
    let edited = move || match dialog.get_untracked() {
        Some(Dialog::Song(id)) => Some(id),
        _ => None,
    };

    Effect::new(move || match dialog.get() {
        Some(Dialog::Song(id)) => {
            if let Some(name) = name_of(catalog, id) {
                edit_name.set(name);
            }
            // #570: a copy is mostly wanted in another library than this one.
            let here = catalog.library_id();
            copy_target.set(catalog.libraries.with_untracked(|libraries| {
                let mut ids = libraries.iter().map(|library| library.id);
                let first = libraries.first().map(|library| library.id);
                ids.find(|id| Some(*id) != here).or(first)
            }));
        }
        Some(Dialog::NewSong) => {
            create_name.set(String::new());
            create_step.set(Step::Choice);
            paste_text.set(String::new());
        }
        _ => {}
    });

    let on_edit_save = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let name = edit_name.get_untracked().trim().to_string();
        let (Some(id), false) = (edited(), name.is_empty()) else {
            return;
        };
        submit(ctx, op, "Chyba", async move {
            call(RenameSong, id, Name { name }).await?;
            catalog.read_again().await;
            Ok("Pieseň premenovaná".to_string())
        });
    };

    let on_edit_delete = move |_| {
        let Some(id) = edited() else { return };
        let name = name_of(catalog, id).unwrap_or_default();
        if !confirm(&format!("Zmazať pieseň „{name}“?")) {
            return;
        }
        submit(ctx, op, "Pieseň sa nezmazala", async move {
            call(DeleteSong, id, ()).await?;
            song_load::close_deleted(ctx, id);
            catalog.read_again().await;
            Ok("Pieseň zmazaná".to_string())
        });
    };

    let on_copy = move |_| {
        // The libraries may have been read only after the dialog opened: then
        // the first one is what the list shows as chosen.
        let first = move || {
            let libraries = catalog.libraries.read_untracked();
            libraries.first().map(|library| library.id)
        };
        let (Some(id), Some(target_library_id)) =
            (edited(), copy_target.get_untracked().or_else(first))
        else {
            ctx.show_toast("Nie je kam kopírovať: žiadna iná knižnica", "error");
            return;
        };
        submit(ctx, op, "Kopírovanie zlyhalo", async move {
            let copy = call(CopySong, id, CopyTo { target_library_id }).await?;
            catalog.read_again().await;
            Ok(format!("Skopírované do „{}“", copy.library_name))
        });
    };

    let on_create_blank = move |_| {
        let Some(library) = catalog.library_id() else {
            return;
        };
        let typed = create_name.get_untracked().trim().to_string();
        let name = if typed.is_empty() {
            "Nová pieseň".to_string()
        } else {
            typed
        };
        let song = NewSong { name, slides: None };
        submit(ctx, op, "Chyba", async move {
            show_added(ctx, call(AddSong, library, song).await?).await;
            Ok("Pieseň vytvorená".to_string())
        });
    };

    let on_paste_confirm = move |_| {
        let Some(library) = catalog.library_id() else {
            return;
        };
        let text = paste_text.get_untracked();
        let line_limit = op.line_limit.get_untracked() as usize;
        // The title in the text; without one the song is renamed later.
        let name = song_parser::extract_title(&text)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "Bez názvu".to_string());
        let slides = song_parser::parse_song_text(&text);
        let slides = song_parser::wrap_long_lines(slides, line_limit);
        let slides = song_parser::chunk_to_two_lines(slides);
        let slides = song_parser::wrap_with_empty_bookends(slides);
        if slides.is_empty() {
            return;
        }
        let song = NewSong {
            name,
            slides: Some(slides),
        };
        submit(ctx, op, "Chyba", async move {
            show_added(ctx, call(AddSong, library, song).await?).await;
            Ok("Pieseň vytvorená z vloženého textu".to_string())
        });
    };

    let import_file = NodeRef::<leptos::html::Input>::new();
    let on_import_confirm = move |_| {
        let chosen = import_file.get_untracked().and_then(|input| {
            let input: &web_sys::HtmlInputElement = input.unchecked_ref();
            input.files()?.get(0)
        });
        let (Some(library), Some(file)) = (catalog.library_id(), chosen) else {
            return;
        };
        submit(ctx, op, "Import zlyhal", async move {
            show_added(ctx, upload(ImportSong, library, &file).await?).await;
            Ok("Pieseň naimportovaná".to_string())
        });
    };

    view! {
        // Presentation edit (rename) modal
        <div class="operator__library-edit operator__presentation-edit" data-role="presentation-edit-modal"
            data-mode="presentation"
            data-open=move || if is_edit_open() { "true" } else { "false" }
            style:display=move || if is_edit_open() { "flex" } else { "none" }
        >
            <div class="operator__library-edit-panel">
                <form class="operator__library-edit-form" data-role="presentation-edit-form"
                    on:submit=on_edit_save
                >
                    <header class="operator__library-edit-header">
                        <h3 data-role="presentation-edit-title">"Premenovať pieseň"</h3>
                    </header>
                    <div class="operator__library-edit-body">
                        <label>
                            <span data-role="presentation-edit-label">"Názov piesne"</span>
                            <input
                                type="text"
                                data-role="presentation-edit-name"
                                autocomplete="off"
                                required
                                minlength="1"
                                maxlength="160"
                                prop:value=move || edit_name.get()
                                on:input=move |ev| edit_name.set(event_target_value(&ev))
                            />
                        </label>
                        // #570: copy this presentation into another library.
                        <div class="operator__presentation-copy-row" data-role="presentation-copy-row">
                            <label>
                                <span data-role="presentation-copy-label">"Kopírovať do knižnice"</span>
                                <select
                                    data-role="presentation-copy-target"
                                    prop:value=move || copy_target.get().map(|id| id.to_string()).unwrap_or_default()
                                    on:change=move |ev| copy_target.set(event_target_value(&ev).parse().ok())
                                >
                                    <For
                                        each=move || catalog.libraries.get()
                                        key=|library| (library.id, library.name.clone())
                                        children=move |library| {
                                            view! { <option value=library.id.to_string()>{library.name}</option> }
                                        }
                                    />
                                </select>
                            </label>
                            <button
                                type="button"
                                data-role="presentation-copy-confirm"
                                prop:disabled=move || op.submitting.get()
                                on:click=on_copy
                            >"Kopírovať"</button>
                        </div>
                    </div>
                    <footer class="operator__library-edit-footer">
                        <button
                            type="button"
                            class="operator__library-edit-delete"
                            data-role="presentation-edit-delete"
                            prop:disabled=move || op.submitting.get()
                            on:click=on_edit_delete
                        >"Zmazať pieseň"</button>
                        <div class="operator__library-edit-actions">
                            <button type="button" data-role="presentation-edit-cancel"
                                on:click=move |_| dialog.set(None)
                            >"Zrušiť"</button>
                            <button type="submit" data-role="presentation-edit-save"
                                prop:disabled=move || op.submitting.get()
                            >"Uložiť"</button>
                        </div>
                    </footer>
                </form>
            </div>
        </div>

        // Presentation create modal
        <div class="operator__library-edit operator__presentation-create" data-role="presentation-create-modal"
            data-open=move || if is_create_open() { "true" } else { "false" }
            style:display=move || if is_create_open() { "flex" } else { "none" }
        >
            <div class="operator__library-edit-panel">
                <div class="operator__library-edit-form" data-role="presentation-create-form">
                    <header class="operator__library-edit-header">
                        <h3>"Nová pieseň"</h3>
                    </header>
                    <div class="operator__library-edit-body">
                        <label style:display=move || if create_step.get() == Step::Paste { "none" } else { "block" }>
                            <span>"Názov piesne"</span>
                            <input
                                type="text"
                                data-role="presentation-create-name"
                                autocomplete="off"
                                maxlength="160"
                                placeholder="Nová pieseň"
                                prop:value=move || create_name.get()
                                on:input=move |ev| create_name.set(event_target_value(&ev))
                            />
                        </label>

                        // Options panel
                        <div class="operator__presentation-create-options" data-role="presentation-create-options"
                            style:display=move || if create_step.get() == Step::Choice { "flex" } else { "none" }
                        >
                            <button type="button" class="operator__create-option" data-role="presentation-create-blank"
                                prop:disabled=move || op.submitting.get()
                                on:click=on_create_blank
                            >
                                <span class="operator__create-option-label">"Prázdna"</span>
                                <span class="operator__create-option-desc">"Prázdna pieseň"</span>
                            </button>
                            <button type="button" class="operator__create-option" data-role="presentation-create-paste"
                                on:click=move |_| create_step.set(Step::Paste)
                            >
                                <span class="operator__create-option-label">"Vložiť text"</span>
                                <span class="operator__create-option-desc">"Vlož text piesne"</span>
                            </button>
                            <button type="button" class="operator__create-option" data-role="presentation-create-import"
                                on:click=move |_| create_step.set(Step::Import)
                            >
                                <span class="operator__create-option-label">"Import"</span>
                                <span class="operator__create-option-desc">".pro súbor"</span>
                            </button>
                        </div>

                        // Paste area
                        <div class="operator__presentation-create-paste-area" data-role="presentation-create-paste-area"
                            style:display=move || if create_step.get() == Step::Paste { "block" } else { "none" }
                        >
                            <textarea
                                data-role="presentation-create-paste-text"
                                rows="10"
                                placeholder="Sem vlož text piesne…"
                                prop:value=move || paste_text.get()
                                on:input=move |ev| paste_text.set(event_target_value(&ev))
                            ></textarea>
                            <div class="operator__presentation-create-sub-actions">
                                <button type="button" data-role="presentation-create-paste-back"
                                    on:click=move |_| create_step.set(Step::Choice)
                                >"Späť"</button>
                                <button type="button" data-role="presentation-create-paste-confirm"
                                    prop:disabled=move || op.submitting.get()
                                    on:click=on_paste_confirm
                                >"Vytvoriť"</button>
                            </div>
                        </div>

                        // Import area
                        <div class="operator__presentation-create-import-area" data-role="presentation-create-import-area"
                            style:display=move || if create_step.get() == Step::Import { "block" } else { "none" }
                        >
                            <input type="file" data-role="presentation-create-import-file" accept=".pro" node_ref=import_file />
                            <div class="operator__presentation-create-sub-actions">
                                <button type="button" data-role="presentation-create-import-back"
                                    on:click=move |_| create_step.set(Step::Choice)
                                >"Späť"</button>
                                <button type="button" data-role="presentation-create-import-confirm"
                                    prop:disabled=move || op.submitting.get()
                                    on:click=on_import_confirm
                                >"Import"</button>
                            </div>
                        </div>
                    </div>
                    <footer class="operator__library-edit-footer">
                        <div class="operator__library-edit-actions">
                            <button type="button" data-role="presentation-create-cancel"
                                on:click=move |_| dialog.set(None)
                            >"Zrušiť"</button>
                        </div>
                    </footer>
                </div>
            </div>
        </div>
    }
}

/// The name of a song, wherever it is listed.
fn name_of(catalog: Catalog, song: PresentationId) -> Option<String> {
    catalog.libraries.with_untracked(|libraries| {
        let mut songs = libraries.iter().flat_map(|library| &library.presentations);
        Some(songs.find(|summary| summary.id == song)?.name.clone())
    })
}

/// A song that was just made is the one that is open.
async fn show_added(ctx: AppContext, added: AddedSong) {
    song_load::show_new(ctx, added.presentation);
    ctx.catalog.read_again().await;
}
