//! Pripravené, the left side: the presentations and their archive, and the
//! dialog that makes a new one or names, renames and archives one.

use leptos::prelude::*;
use presenter_api::bible::prepared::{AddPrepared, ArchivePrepared, Name, RenamePrepared};

use super::bible_prepared_list::{
    reload_presentation_lists, PresentationArchive, PresentationList,
};
use crate::api::call::call;
use crate::components::icon::{icon, PLUS};
use crate::components::modal::{first_on_a_computer, submit, Dialog, DialogBox};
use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;
use crate::state::operator::OperatorState;

#[component]
pub(super) fn PreparedLists() -> impl IntoView {
    let dialog = use_ctx!(OperatorState).dialog;
    view! {
        <header class="list-head">
            <h2>"Pripravené"</h2>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role="presentation-create"
                aria-label="Nová prezentácia"
                title="Nová prezentácia"
                on:click=move |_| dialog.set(Some(Dialog::NewPrepared))
            >
                {icon(PLUS)}
            </button>
        </header>
        <PresentationList />
        <PresentationArchive />
    }
}

#[component]
pub(super) fn PreparedDialog() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let dialog = op.dialog;
    let name = RwSignal::new(String::new());

    let is_new = move || dialog.get() == Some(Dialog::NewPrepared);
    let is_open = move || is_new() || matches!(dialog.get(), Some(Dialog::Prepared(_)));
    Effect::new(move |_| match dialog.get() {
        Some(Dialog::NewPrepared) => name.set(String::new()),
        Some(Dialog::Prepared(id)) => {
            let now = bs.presentations.with_untracked(|all| {
                let one = all.iter().find(|one| one.id == id)?;
                Some(one.name.clone())
            });
            name.set(now.unwrap_or_default());
        }
        _ => {}
    });

    let on_save = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let name = Name {
            name: name.get_untracked().trim().to_string(),
        };
        if name.name.is_empty() {
            return;
        }
        match dialog.get_untracked() {
            Some(Dialog::Prepared(id)) => submit(ctx, op, "Premenovanie zlyhalo", async move {
                call(RenamePrepared, id, name).await?;
                reload_presentation_lists(bs).await;
                Ok("Premenované".to_string())
            }),
            _ => submit(ctx, op, "Vytvorenie zlyhalo", async move {
                let made = call(AddPrepared, (), name).await?;
                reload_presentation_lists(bs).await;
                bs.active_presentation_id.set(Some(made.id));
                Ok(format!("Vytvorené: {}", made.name))
            }),
        }
    };
    // #874: an active presentation is archived, never deleted; it can be
    // deleted for good only from the archive.
    let on_archive = move |_| {
        let Some(Dialog::Prepared(id)) = dialog.get_untracked() else {
            return;
        };
        submit(ctx, op, "Archivovanie zlyhalo", async move {
            call(ArchivePrepared, id, ()).await?;
            if bs.active_presentation_id.get_untracked() == Some(id) {
                bs.active_presentation_id.set(None);
                bs.active_presentation_slides.set(Vec::new());
            }
            reload_presentation_lists(bs).await;
            Ok("Archivované. Nájdeš ju v Archíve dole.".to_string())
        });
    };
    view! {
        <DialogBox
            role="presentation-modal"
            open=Signal::derive(is_open)
            title=Signal::derive(move || {
                if is_new() { "Nová prezentácia" } else { "Upraviť prezentáciu" }
            })
        >
            <form on:submit=on_save>
                <label class="ws-named">
                    <span>"Názov"</span>
                    <input
                        type="text"
                        class="ws-field"
                        data-role="modal-presentation-name"
                        data-ws-first=first_on_a_computer(ctx)
                        autocomplete="off"
                        maxlength="120"
                        required
                        prop:value=name
                        on:input=move |ev| name.set(event_target_value(&ev))
                    />
                </label>
                <footer class="ws-foot">
                    <button
                        type="button"
                        class="ws-button aside-key"
                        data-role="modal-archive"
                        title="Presunie prezentáciu do Archívu; odtiaľ sa dá obnoviť"
                        hidden=is_new
                        prop:disabled=move || op.submitting.get()
                        on:click=on_archive
                    >
                        "Archivovať"
                    </button>
                    <button
                        type="button"
                        class="ws-button"
                        data-role="modal-cancel"
                        on:click=move |_| dialog.set(None)
                    >
                        "Zrušiť"
                    </button>
                    <button
                        type="submit"
                        class="ws-button ws-main"
                        data-role="modal-save"
                        prop:disabled=move || op.submitting.get()
                    >
                        {move || if is_new() { "Vytvoriť" } else { "Uložiť" }}
                    </button>
                </footer>
            </form>
        </DialogBox>
    }
}
