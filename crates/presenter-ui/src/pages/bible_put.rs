//! "Do pripravenej": the verses that are ready go to the end of a prepared
//! presentation, or into a new one.

use leptos::prelude::*;
use presenter_api::bible::prepared::{AddPrepared, AppendSlides, Name, NewSlide, NewSlides};
use presenter_core::BiblePresentationId;

use super::bible_console::Console;
use super::bible_prepared_list::reload_presentation_lists;
use crate::api::call::call;
use crate::components::icon::{icon, PLUS};
use crate::components::modal::{submit, Dialog, DialogBox};
use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;
use crate::state::operator::OperatorState;
use crate::state::prepared_saves::text_of;
use crate::state::sermon_list::counted;

#[component]
pub(super) fn PutVersesKey() -> impl IntoView {
    let c = use_ctx!(Console);
    let dialog = use_ctx!(OperatorState).dialog;
    view! {
        <button
            type="button"
            class="ws-button"
            data-role="put-verses"
            title="Pridať pripravený verš do pripravenej prezentácie"
            disabled=move || !c.ready.get()
            on:click=move |_| dialog.set(Some(Dialog::PutVerses))
        >
            {icon(PLUS)}
            <span>"Do pripravenej"</span>
        </button>
    }
}

#[component]
pub(super) fn PutVersesDialog() -> impl IntoView {
    let c = use_ctx!(Console);
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let name = RwSignal::new(String::new());
    let field = NodeRef::<leptos::html::Input>::new();
    let is_open = move || op.dialog.get() == Some(Dialog::PutVerses);
    Effect::new(move |_| {
        if is_open() {
            name.set(String::new());
            // After the render: a field of a closed dialog takes no focus.
            request_animation_frame(move || {
                if let Some(field) = field.try_get_untracked().flatten() {
                    let _ = field.focus();
                }
            });
        }
    });

    let put = move |into: Option<BiblePresentationId>| {
        let verses = c.ready_slides();
        let slides: Vec<_> = verses
            .iter()
            .map(|slide| NewSlide {
                text: text_of(slide),
                metadata: slide.metadata.clone(),
            })
            .collect();
        let new_name = name.get_untracked().trim().to_string();
        if slides.is_empty() || (into.is_none() && new_name.is_empty()) {
            return;
        }
        let said = counted(
            slides.len(),
            "slajd pridaný",
            "slajdy pridané",
            "slajdov pridaných",
        );
        submit(ctx, op, "Verš sa nepridal", async move {
            let into = match into {
                Some(id) => id,
                None => {
                    let made = call(AddPrepared, (), Name { name: new_name }).await?.id;
                    // On the list from now on: after a failed step below, a
                    // second try picks it there and makes no other one.
                    reload_presentation_lists(bs).await;
                    bs.active_presentation_id.set(Some(made));
                    made
                }
            };
            let ask = NewSlides {
                slides,
                after: None,
            };
            call(AppendSlides, into, ask).await?;
            reload_presentation_lists(bs).await;
            Ok(said)
        });
    };
    let rows = move || {
        let all = bs.presentations.get().into_iter();
        let row = all.map(|row| {
            view! {
                <button
                    type="button"
                    class="ws-row"
                    data-role="presentation-add-existing"
                    on:click=move |_| put(Some(row.id))
                >
                    <span>{row.name}</span>
                    <i>{row.slide_count}</i>
                </button>
            }
        });
        row.collect_view()
    };
    let on_new = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        put(None);
    };
    view! {
        <DialogBox
            role="put-verses-dialog"
            open=Signal::derive(is_open)
            title="Pridať do pripravenej"
            beside_closes=Signal::derive(move || name.with(|name| name.trim().is_empty()))
        >
            <form class="ask-form" on:submit=on_new>
                <div class="ask-with">
                    <label class="ask-field">
                        <span>"Do novej prezentácie"</span>
                        <input
                            type="text"
                            class="ws-field"
                            data-role="put-verses-name"
                            node_ref=field
                            autocomplete="off"
                            maxlength="120"
                            placeholder="Názov"
                            prop:value=name
                            on:input=move |ev| name.set(event_target_value(&ev))
                        />
                    </label>
                    <button
                        type="submit"
                        class="ws-button go"
                        data-role="presentation-add"
                        prop:disabled=move || {
                            op.submitting.get() || name.with(|name| name.trim().is_empty())
                        }
                    >
                        "Vytvoriť"
                    </button>
                </div>
            </form>
            <div class="ask-list" data-role="put-verses-list">{rows}</div>
        </DialogBox>
    }
}
