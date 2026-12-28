//! A slide dragged to another place, and the open song's name, which can be
//! dragged into a playlist (#552, #556).

use leptos::prelude::*;
use presenter_api::library::slides::{OrderSlides, SlideOrder};
use presenter_core::SlideId;
use wasm_bindgen::JsCast;

use super::presentation_list_drag::drag_song;
use super::slide_changes::change_slides;
use super::slide_list_utils::reorder_slide_ids;
use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::operator::{OperatorState, SaveStatus};
use crate::state::slide_fields::save_what_is_typed;
use crate::state::slide_saves::{SaveNote, SlideAt, SlideSaves};

/// The name of the open song. On a phone it stays above the slides as they
/// scroll, on a computer it is the title of the work area (#875): one of the
/// two is on the page.
pub(super) fn render_song_bubble(ctx: AppContext, op: OperatorState, phone: bool) -> impl IntoView {
    move || {
        if ctx.phone_shell.get() != phone {
            return None;
        }
        let class = if phone {
            "operator__slides-bubble"
        } else {
            "operator__slides-bubble operator__worktop-title"
        };
        let (id, name) = ctx
            .selected_presentation
            .with(|song| song.as_ref().map(|song| (song.id, song.name.clone())))?;
        Some(view! {
            <div
                class=class
                data-role="slides-song-bubble"
                data-presentation-id=id.to_string()
                draggable="true"
                title="Pretiahni do playlistu"
                on:dragstart=move |ev: web_sys::DragEvent| {
                    drag_song(&ev, id, "copy");
                    op.dragging_from_search.set(true);
                }
                on:dragend=move |_| op.dragging_from_search.set(false)
            >
                <span class="operator__slides-bubble-name">{name}</span>
            </div>
        })
    }
}

/// The dragged slide takes the place of the one it is dropped on. The note on
/// the dragged slide says whether it was saved (#552); a text of the slide that
/// is not stored yet has the note after the move.
pub(super) fn handle_slide_drop(ev: web_sys::DragEvent, ctx: AppContext, op: OperatorState) {
    ev.prevent_default();
    let dragged = op.dragging_slide_id.get_untracked();
    op.dragging_slide_id.set(None);
    let (Some(dragged), Some(target)) = (dragged, slide_at(&ev)) else {
        return;
    };
    let order = ctx.selected_presentation.with_untracked(|song| {
        let song = song.as_ref()?;
        let slides = song.slides.iter().map(|slide| slide.id).collect();
        Some((song.id, reorder_slide_ids(slides, dragged, target)?))
    });
    let Some((song, slide_ids)) = order else {
        return;
    };
    // The list is built in the new order: what is typed is saved first (#556).
    save_what_is_typed(ctx, op);
    let note = SaveNote::new(op, dragged, SaveStatus::Saving);
    let change = call(OrderSlides, song, SlideOrder { slide_ids });
    leptos::task::spawn_local(async move {
        if change_slides(ctx, op, song, change).await.is_err() {
            note.failed();
            return;
        }
        let at = SlideAt {
            song,
            slide: dragged,
        };
        match (SlideSaves { ctx, op }).text_status(at) {
            Some(status) => {
                SaveNote::new(op, dragged, status);
            }
            None => note.saved().await,
        }
    });
}

fn slide_at(ev: &web_sys::DragEvent) -> Option<SlideId> {
    let element = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let card = element.closest("[data-slide-id]").ok().flatten()?;
    card.get_attribute("data-slide-id")?.parse().ok()
}
