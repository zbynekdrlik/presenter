//! The pictures for an image element (#715): upload one, choose one for the
//! draft, delete one. A picture that scenes still draw is not deleted; the
//! refusal names those scenes and stands in the panel.

use leptos::prelude::*;
use presenter_api::stream::files::{AddAsset, DeleteAsset, ListAssets};
use presenter_core::{StreamAsset, StreamElementProps};
use wasm_bindgen::JsCast;

use super::StreamEditorCtx;
use crate::api::call::{call, upload};

/// The "Vybrať obrázok" button next to the image asset_id field + the picker
/// overlay it opens.
#[component]
pub fn AssetPickerButton(
    draft: RwSignal<StreamElementProps>,
    ctx: StreamEditorCtx,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let assets = RwSignal::new(Vec::<StreamAsset>::new());
    let asset_error = RwSignal::new(String::new());

    // Re-fetch the asset list (Copy signals → this closure is Copy, reusable).
    let load = move || {
        leptos::task::spawn_local(async move {
            match call(ListAssets, (), ()).await {
                Ok(list) => assets.set(list),
                Err(e) => asset_error.set(format!("Načítanie assetov zlyhalo: {e}")),
            }
        });
    };

    let on_open = move |_| {
        asset_error.set(String::new());
        open.set(true);
        load();
    };

    let on_upload = move |_| {
        let doc = crate::utils::window::document();
        let file_input = doc
            .query_selector("[data-role='stream-asset-upload']")
            .ok()
            .flatten()
            .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok());
        let Some(file_input) = file_input else {
            return;
        };
        let Some(files) = file_input.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        leptos::task::spawn_local(async move {
            match upload(AddAsset, (), &file).await {
                Ok(_) => {
                    asset_error.set(String::new());
                    load();
                    ctx.show_toast("Obrázok nahraný.", "success");
                }
                Err(e) => asset_error.set(format!("Nahrávanie zlyhalo: {e}")),
            }
        });
    };

    let asset_items = move || assets.get();

    view! {
        <button
            type="button"
            class="ui-button"
            data-role="stream-asset-pick"
            on:click=on_open
        >
            "Vybrať obrázok"
        </button>

        <Show when=move || open.get()>
            <div class="stream-editor__asset-picker" data-role="stream-asset-picker">
                <div class="stream-editor__asset-picker-head">
                    <h3 class="stream-editor__section-title">"Obrázky"</h3>
                    <button
                        type="button"
                        class="ui-button"
                        data-role="stream-asset-picker-close"
                        on:click=move |_| open.set(false)
                    >
                        "Zavrieť"
                    </button>
                </div>

                <div class="stream-editor__asset-upload">
                    <input
                        type="file"
                        accept="image/png,image/jpeg,image/webp"
                        data-role="stream-asset-upload"
                    />
                    <button
                        type="button"
                        class="ui-button ui-button--primary"
                        data-role="stream-asset-upload-btn"
                        on:click=on_upload
                    >
                        "Nahrať"
                    </button>
                </div>

                <Show when=move || !asset_error.get().is_empty()>
                    <p class="stream-editor__prop-error" data-role="stream-asset-error">
                        {move || asset_error.get()}
                    </p>
                </Show>

                <ul class="stream-editor__asset-list" data-role="stream-asset-list">
                    <For
                        each=asset_items
                        key=|a| a.id
                        children=move |a| {
                            let id = a.id;
                            let name = a.original_filename.clone();
                            let name_download = name.clone();
                            let del = move |_| {
                                leptos::task::spawn_local(async move {
                                    match call(DeleteAsset, id, ()).await {
                                        Ok(()) => {
                                            asset_error.set(String::new());
                                            load();
                                        }
                                        Err(e) => asset_error.set(e.to_string()),
                                    }
                                });
                            };
                            view! {
                                <li
                                    class="stream-editor__asset-item"
                                    data-role="stream-asset-item"
                                    data-asset-id=id.to_string()
                                >
                                    <img
                                        class="stream-editor__asset-thumb"
                                        data-role="stream-asset-thumb"
                                        src=format!("/stream/assets/{id}")
                                        alt=name.clone()
                                    />
                                    <span class="stream-editor__asset-name">{name}</span>
                                    <div class="stream-editor__asset-actions">
                                        <button
                                            type="button"
                                            class="ui-button ui-button--primary"
                                            data-role="stream-asset-select"
                                            on:click=move |_| {
                                                draft.update(|p| {
                                                    if let StreamElementProps::Image { asset_id, .. } = p {
                                                        *asset_id = id;
                                                    }
                                                });
                                                open.set(false);
                                            }
                                        >
                                            "Vybrať"
                                        </button>
                                        // #1071: the original file under its uploaded
                                        // name (the server's Content-Disposition); a
                                        // plain link, so it works on every browser.
                                        <a
                                            class="ui-button"
                                            data-role="stream-asset-download"
                                            href=format!("/stream/assets/{id}/download")
                                            download=name_download.clone()
                                            title="Stiahnuť pôvodný súbor"
                                        >
                                            "Stiahnuť"
                                        </a>
                                        <button
                                            type="button"
                                            class="ui-button ui-button--danger"
                                            data-role="stream-asset-delete"
                                            on:click=del
                                        >
                                            "Zmazať"
                                        </button>
                                    </div>
                                </li>
                            }
                        }
                    />
                    <Show when=move || assets.get().is_empty()>
                        <li class="stream-editor__empty" data-role="stream-asset-empty">
                            "Žiadne obrázky. Nahraj prvý vyššie."
                        </li>
                    </Show>
                </ul>
            </div>
        </Show>
    }
}
