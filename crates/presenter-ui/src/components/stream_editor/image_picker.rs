//! The pictures for an image element (#715): the one it shows, and the dialog in
//! which another is chosen, uploaded, downloaded (#1071) or deleted. A picture
//! that scenes still show is not deleted; the refusal names those scenes.

use leptos::prelude::*;
use presenter_api::stream::files::{AddAsset, DeleteAsset, ListAssets};
use presenter_core::{StreamAsset, StreamElementProps};
use web_sys::File;
use wstack_look::page::Dialog;

use super::fields::{range, value, Number};
use super::file_key::FileKey;
use super::StreamEditorCtx;
use crate::api::call::{call, upload};
use crate::components::icon::{icon, BIN};
use crate::components::talk::role_of;
use crate::utils::keyboard::let_go_of_the_pressed_button;

fn address(asset_id: i64) -> String {
    format!("/stream/assets/{asset_id}")
}

/// In the form: the picture, its number and the key that opens the dialog.
#[component]
pub fn ImageKey(ctx: StreamEditorCtx) -> impl IntoView {
    let number = value(
        ctx.draft,
        |props| match props {
            StreamElementProps::Image { asset_id, .. } => Some(*asset_id as f32),
            _ => None,
        },
        |props, new: Option<f32>| {
            if let (StreamElementProps::Image { asset_id, .. }, Some(new)) = (props, new) {
                *asset_id = new as i64;
            }
        },
    );
    let shown = move || number.now.get().map(|id| address(id as i64));
    let open = move |_| {
        let_go_of_the_pressed_button();
        ctx.picks_image.set(true);
    };
    view! {
        <div class="image-now">
            <img src=shown alt="Obrázok prvku" />
            <button type="button" class="ws-button" data-role="stream-asset-pick" on:click=open>
                "Vybrať obrázok…"
            </button>
            <Number
                label="Číslo"
                role="stream-image-asset-id"
                value=number
                range=range(1.0, 1_000_000.0, 1.0)
            />
        </div>
    }
}

/// The dialog. It stands at the end of the page.
#[component]
pub fn ImagePicker(ctx: StreamEditorCtx) -> impl IntoView {
    let pictures = RwSignal::new(Vec::<StreamAsset>::new());
    let error = RwSignal::new(String::new());
    let load = move || {
        leptos::task::spawn_local(async move {
            match call(ListAssets, (), ()).await {
                Ok(list) => pictures.set(list),
                Err(e) => error.set(e.told("Načítanie obrázkov zlyhalo")),
            }
        });
    };
    let is_open = ctx.picks_image;
    Effect::new(move || {
        if is_open.get() {
            error.set(String::new());
            load();
        }
    });
    let send = Callback::new(move |files: Vec<File>| {
        leptos::task::spawn_local(async move {
            for file in files {
                match upload(AddAsset, (), &file).await {
                    Ok(_) => {
                        error.set(String::new());
                        load();
                        ctx.talk.good("Obrázok nahraný.");
                    }
                    Err(e) => error.set(e.told("Nahrávanie zlyhalo")),
                }
            }
        });
    });
    let delete = move |id: i64, name: &str| {
        ctx.talk.ask(
            format!("Zmazať obrázok „{name}“?"),
            "Zmazať",
            move || {
                leptos::task::spawn_local(async move {
                    match call(DeleteAsset, id, ()).await {
                        Ok(()) => {
                            error.set(String::new());
                            load();
                        }
                        Err(e) => error.set(e.told("Zmazanie zlyhalo")),
                    }
                });
            },
        );
    };
    let choose = move |id: i64| {
        ctx.draft.update(|props| {
            if let StreamElementProps::Image { asset_id, .. } = props {
                *asset_id = id;
            }
        });
        is_open.set(false);
    };
    let picture = move |asset: StreamAsset| {
        let id = asset.id;
        let name = StoredValue::new(asset.original_filename);
        view! {
            <li data-role="stream-asset-item" data-asset-id=id.to_string()>
                <button
                    type="button"
                    class="picture"
                    data-role="stream-asset-select"
                    title="Vybrať tento obrázok"
                    on:click=move |_| choose(id)
                >
                    <img data-role="stream-asset-thumb" src=address(id) alt="" loading="lazy" />
                    <span>{name.get_value()}</span>
                </button>
                // The file as it was uploaded, under its own name.
                <a
                    class="ws-button ws-quiet"
                    data-role="stream-asset-download"
                    href=format!("{}/download", address(id))
                    download=name.get_value()
                    title="Stiahnuť pôvodný súbor"
                >
                    "Stiahnuť"
                </a>
                <button
                    type="button"
                    class="ws-button ws-quiet ws-icon"
                    data-role="stream-asset-delete"
                    title="Zmazať obrázok"
                    aria-label=format!("Zmazať obrázok {}", name.get_value())
                    on:click=move |_| name.with_value(|name| delete(id, name))
                >
                    {icon(BIN)}
                </button>
            </li>
        }
    };
    view! {
        <Dialog
            name="Obrázky"
            open=is_open
            close=move || is_open.set(false)
            closes="Zavrieť"
            beside=true
            cross=vec![role_of("stream-asset-picker-close")]
            attr:data-role="stream-asset-picker"
        >
            <FileKey
                label="Nahrať obrázok…"
                role="stream-asset-upload"
                accept="image/png,image/jpeg,image/webp"
                take=send
            />
            <Show when=move || error.with(|error| !error.is_empty())>
                <p class="refused" role="alert" data-role="stream-asset-error">{move || error.get()}</p>
            </Show>
            <ul class="pictures" data-role="stream-asset-list">
                <For each=move || pictures.get() key=|asset| asset.id children=picture />
            </ul>
            <Show when=move || pictures.with(Vec::is_empty)>
                <p class="nothing" data-role="stream-asset-empty">"Zatiaľ tu nie je žiadny obrázok."</p>
            </Show>
        </Dialog>
    }
}
