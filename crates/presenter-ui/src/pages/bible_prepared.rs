use leptos::prelude::*;
use presenter_api::bible::console::{ReadPreferences, SavePreferences};
use presenter_api::bible::prepared::{
    AddPrepared, ArchivePrepared, ListAsk, ListPrepared, Name, RenamePrepared, RepackAsk,
    RepackPrepared,
};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::pages::bible_prepared_list::{
    reload_presentation_lists, PresentationArchive, PresentationList,
};
use crate::state::bible::BibleState;
use crate::state::AppContext;
use presenter_core::bible::CHARACTER_LIMIT_RANGE;

// ---------------------------------------------------------------------------
// Prepared tab
// ---------------------------------------------------------------------------

#[component]
pub(super) fn BiblePreparedTab() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let bible_tab = bs.bible_tab;
    let active_presentation_id = bs.active_presentation_id;

    let on_create = {
        let ctx = ctx.clone();
        move |_| {
            let window = crate::utils::window::window();
            let name = match window.prompt_with_message("Názov prezentácie:") {
                Ok(Some(n)) if !n.trim().is_empty() => n.trim().to_string(),
                _ => return,
            };
            let toast_message = ctx.toast_message;
            let toast_variant = ctx.toast_variant;
            leptos::task::spawn_local(async move {
                match call(AddPrepared, (), Name { name }).await {
                    Ok(detail) => {
                        toast_variant.set("success".to_string());
                        toast_message.set(Some(format!("Vytvorené: {}", detail.name)));
                        reload_presentation_lists(bs).await;
                        active_presentation_id.set(Some(detail.id));
                    }
                    Err(e) => {
                        toast_variant.set("error".to_string());
                        toast_message.set(Some(format!("Vytvorenie zlyhalo: {e}")));
                    }
                }
            });
        }
    };

    view! {
        <div
            class="bible__tab-panel"
            data-bible-panel="prepared"
            data-visible=move || if bible_tab.get() == "prepared" { "true" } else { "false" }
        >
            <div class="bible__prepared-header">
                <h3>"Prezentácie"</h3>
                <button
                    type="button"
                    class="operator__list-action"
                    data-role="presentation-create"
                    aria-label="Nová prezentácia"
                    title="Nová prezentácia"
                    on:click=on_create
                >"+"</button>
            </div>
            <PresentationList />
            <PresentationArchive />
        </div>
    }
}

#[component]
pub(super) fn BiblePresentationModal() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let modal_id = bs.modal_presentation_id;
    let modal_name = bs.modal_presentation_name;

    let is_open = move || modal_id.get().is_some();

    let on_close = move |_: web_sys::MouseEvent| {
        modal_id.set(None);
        modal_name.set(String::new());
    };

    let on_name_input = move |ev: web_sys::Event| {
        let target = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok());
        if let Some(input) = target {
            modal_name.set(input.value());
        }
    };

    let on_save = {
        let ctx = ctx.clone();
        move |ev: web_sys::SubmitEvent| {
            ev.prevent_default();
            let Some(id) = modal_id.get_untracked() else {
                return;
            };
            let new_name = modal_name.get_untracked().trim().to_string();
            if new_name.is_empty() {
                return;
            }
            let toast_message = ctx.toast_message;
            let toast_variant = ctx.toast_variant;
            leptos::task::spawn_local(async move {
                match call(RenamePrepared, id, Name { name: new_name }).await {
                    Ok(()) => {
                        toast_variant.set("success".to_string());
                        toast_message.set(Some("Premenované".to_string()));
                        reload_presentation_lists(bs).await;
                        modal_id.set(None);
                        modal_name.set(String::new());
                    }
                    Err(e) => {
                        toast_variant.set("error".to_string());
                        toast_message.set(Some(format!("Premenovanie zlyhalo: {e}")));
                    }
                }
            });
        }
    };

    // #874: an active presentation is archived, never deleted; it can be
    // deleted for good only from the archive.
    let on_archive = {
        let ctx = ctx.clone();
        move |_: web_sys::MouseEvent| {
            let Some(id) = modal_id.get_untracked() else {
                return;
            };
            let active_id = bs.active_presentation_id;
            let active_slides = bs.active_presentation_slides;
            let toast_message = ctx.toast_message;
            let toast_variant = ctx.toast_variant;
            leptos::task::spawn_local(async move {
                match call(ArchivePrepared, id, ()).await {
                    Ok(()) => {
                        if active_id.get_untracked() == Some(id) {
                            active_id.set(None);
                            active_slides.set(Vec::new());
                        }
                        toast_variant.set("success".to_string());
                        toast_message.set(Some("Archivované — nájdete v Archíve dole".to_string()));
                        reload_presentation_lists(bs).await;
                        modal_id.set(None);
                        modal_name.set(String::new());
                    }
                    Err(e) => {
                        toast_variant.set("error".to_string());
                        toast_message.set(Some(format!("Archivovanie zlyhalo: {e}")));
                    }
                }
            });
        }
    };

    let on_backdrop = move |ev: web_sys::MouseEvent| {
        // Close only if clicking the backdrop itself
        let target = ev.target();
        let current = ev.current_target();
        if target == current {
            modal_id.set(None);
            modal_name.set(String::new());
        }
    };

    view! {
        <div
            class="bible__modal-overlay"
            data-role="presentation-modal"
            style:display=move || if is_open() { "flex" } else { "none" }
            on:click=on_backdrop
        >
            <form class="bible__modal" on:submit=on_save>
                <h3>"Upraviť prezentáciu"</h3>
                    <label class="operator__field">
                        <span>"Názov"</span>
                        <input
                            type="text"
                            data-role="modal-presentation-name"
                            prop:value=move || modal_name.get()
                            on:input=on_name_input
                        />
                    </label>
                    <div class="bible__modal-actions">
                        <button
                            type="button"
                            class="bible__modal-btn"
                            data-role="modal-archive"
                            title="Presunie prezentáciu do Archívu; odtiaľ sa dá obnoviť"
                            on:click=on_archive
                        >"Archivovať"</button>
                        <div class="bible__modal-actions-right">
                            <button
                                type="button"
                                class="bible__modal-btn"
                                data-role="modal-cancel"
                                on:click=on_close
                            >"Zrušiť"</button>
                            <button
                                type="submit"
                                class="bible__modal-btn bible__modal-btn--primary"
                                data-role="modal-save"
                            >"Uložiť"</button>
                        </div>
                    </div>
            </form>
        </div>
    }
}

// ---------------------------------------------------------------------------
// Settings tab
// ---------------------------------------------------------------------------

#[component]
pub(super) fn BibleSettingsTab() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let bible_tab = bs.bible_tab;
    let character_limit = bs.character_limit;
    // #1039: the re-pack offered after a save that changed the limit — the
    // SAVED limit and how many presentations it covers.
    let repack_offer: RwSignal<Option<RepackOffer>> = RwSignal::new(None);
    // Finished saves, the settle marker the E2E waits for (`data-saves`).
    let saves_done = RwSignal::new(0u32);

    let on_char_limit_change = move |ev: web_sys::Event| {
        let target = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok());
        if let Some(input) = target {
            if let Ok(val) = input.value().parse::<u32>() {
                character_limit
                    .set(val.clamp(*CHARACTER_LIMIT_RANGE.start(), *CHARACTER_LIMIT_RANGE.end()));
            }
        }
    };

    let on_save = {
        let ctx = ctx.clone();
        move |_| {
            let limit = character_limit.get_untracked();
            let main = bs.selected_translation.get_untracked();
            let sec = bs.secondary_translation.get_untracked();
            let toast_message = ctx.toast_message;
            let toast_variant = ctx.toast_variant;

            let draft = presenter_core::BiblePreferencesDraft {
                main_translation: main,
                secondary_translation: sec,
                character_limit: Some(limit),
                ..Default::default()
            };

            leptos::task::spawn_local(async move {
                // #1039: the limit stored before this save, to offer the
                // re-pack only when the save changed it.
                let previous = call(ReadPreferences, (), ())
                    .await
                    .ok()
                    .map(|p| p.character_limit);
                match call(SavePreferences, (), draft).await {
                    Ok(()) => {
                        let _ = toast_variant.try_set("success".to_string());
                        let _ = toast_message.try_set(Some("Nastavenie uložené".to_string()));
                        if previous != Some(limit) {
                            offer_repack(repack_offer, limit).await;
                        }
                    }
                    Err(e) => {
                        let _ = toast_variant.try_set("error".to_string());
                        let _ = toast_message.try_set(Some(format!("Uloženie zlyhalo: {e}")));
                    }
                }
                let _ = saves_done.try_update(|n| *n += 1);
            });
        }
    };

    view! {
        <div
            class="bible__tab-panel"
            data-bible-panel="settings"
            data-visible=move || if bible_tab.get() == "settings" { "true" } else { "false" }
        >
            <div class="operator__form-group" data-saves=move || saves_done.get().to_string()>
                <label class="operator__field">
                    <span>"Limit znakov na snímku"</span>
                    <input
                        type="number"
                        data-role="char-limit"
                        min="1"
                        max="4000"
                        prop:value=move || character_limit.get().to_string()
                        on:change=on_char_limit_change
                    />
                </label>
                <button
                    type="button"
                    class="operator__list-action operator__list-action--primary"
                    data-role="save-preferences"
                    on:click=on_save
                >"Uložiť nastavenie"</button>
                <RepackPresentationsButton offer=repack_offer />
            </div>
            <crate::pages::bible_preferred::PreferredTranslations />
        </div>
    }
}

/// #1039: the re-pack the button offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RepackOffer {
    /// The limit that was SAVED (the field may hold an unsaved one since).
    limit: u32,
    /// Active presentations that are not sermons.
    count: usize,
}

/// #1039: count the presentations a re-pack covers (active, not sermons) and
/// offer the button for the saved `limit` when there is any.
async fn offer_repack(offer: RwSignal<Option<RepackOffer>>, limit: u32) {
    let count = call(ListPrepared, (), ListAsk::default())
        .await
        .map(|list| list.iter().filter(|p| p.sermon_date.is_none()).count())
        .unwrap_or(0);
    let _ = offer.try_set((count > 0).then_some(RepackOffer { limit, count }));
}

/// #1039: "Použiť aj na prezentácie (N)" — re-packs the saved presentations to
/// the new character limit; shown only after a save that changed the limit,
/// never automatic.
#[component]
fn RepackPresentationsButton(offer: RwSignal<Option<RepackOffer>>) -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let busy = RwSignal::new(false);
    let on_click = move |_| {
        let Some(RepackOffer { limit, .. }) = offer.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let toast_message = ctx.toast_message;
        let toast_variant = ctx.toast_variant;
        leptos::task::spawn_local(async move {
            let ask = RepackAsk {
                character_limit: Some(limit),
            };
            match call(RepackPrepared, (), ask).await {
                Ok(report) => {
                    let changed = report.presentations.iter().filter(|p| p.changed).count();
                    let _ = toast_variant.try_set("success".to_string());
                    let _ = toast_message.try_set(Some(format!(
                        "Prezentácie upravené na limit {}: zmenené {changed} z {}",
                        report.character_limit,
                        report.presentations.len()
                    )));
                    let _ = offer.try_set(None);
                    reload_presentation_lists(bs).await;
                }
                Err(e) => {
                    let _ = toast_variant.try_set("error".to_string());
                    let _ = toast_message.try_set(Some(e.user_text("Úprava prezentácií")));
                }
            }
            let _ = busy.try_set(false);
        });
    };
    view! {
        <Show when=move || offer.get().is_some()>
            <button
                type="button"
                class="operator__list-action"
                data-role="repack-presentations"
                title="Prerozdelí verše uložených prezentácií podľa uloženého limitu znakov (archív a kázne sa nemenia)"
                prop:disabled=move || busy.get()
                on:click=on_click
            >
                {move || format!(
                    "Použiť aj na prezentácie ({})",
                    offer.get().map_or(0, |offer| offer.count)
                )}
            </button>
        </Show>
    }
}
