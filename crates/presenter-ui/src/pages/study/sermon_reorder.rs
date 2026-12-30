//! Poradie: the places, the own words and the empty slides as rows, moved by a
//! drag on the handle or with ▲ ▼. Every move is a change of the sermon's text
//! and is stored as one. Drag = pointer events on a `touch-action: none`
//! handle, as the plate list's (`components/nameplates/drag.rs`); the decisions
//! are `order`'s.

use leptos::prelude::*;
use presenter_core::bible::sermon::Document;
use web_sys::PointerEvent;

use super::sermon_state::Editor;
use super::sheet::Sheet;
use crate::components::drag_rows;
use crate::components::icon::{self, icon};
use crate::components::nameplates::order::{drop_marker, reorder_one_step, reorder_to_slot};
use crate::state::sermon_edit::pieces;

const PRIMARY_BUTTON: i16 = 0;

/// The rows on screen: the pieces of `base` in the order `ids`.
#[derive(Clone, Default)]
struct Order {
    base: Document,
    names: Vec<String>,
    ids: Vec<usize>,
    /// The text of this order. Another text on screen = another device wrote,
    /// and the rows start again from it.
    text: String,
}

impl Order {
    fn of(text: String) -> Self {
        let base = Document::read(&text);
        let names: Vec<String> = pieces(&base).iter().map(|piece| piece.name()).collect();
        Self {
            ids: (0..names.len()).collect(),
            names,
            base,
            text,
        }
    }
}

/// The rows move: the sermon's text has the new order.
fn set_ids(e: Editor, order: RwSignal<Order>, ids: Vec<usize>) {
    let Some(text) = order.with_untracked(|held| Some(held.base.ordered(&ids)?.text())) else {
        return;
    };
    order.update(|held| {
        held.ids = ids;
        held.text = text.clone();
    });
    e.write(text);
}

const HANDLE: &str = "[data-role=\"sermon-drag-handle\"]";

/// The slot under the pointer, measured on the rows on screen.
fn slot_under(ev: &PointerEvent) -> Option<usize> {
    drag_rows::slot_under(
        ev,
        HANDLE,
        "[data-role=\"sermon-order\"]",
        "[data-role=\"sermon-order-row\"]",
    )
}

#[component]
fn OrderRow(
    e: Editor,
    id: usize,
    order: RwSignal<Order>,
    drag: RwSignal<Option<(usize, usize)>>,
) -> impl IntoView {
    let label = order.with_untracked(|held| held.names.get(id).cloned());
    let ids_now = move || order.with_untracked(|held| held.ids.clone());
    let position =
        Memo::new(move |_| order.with(|held| held.ids.iter().position(|held| *held == id)));
    let count = Memo::new(move |_| order.with(|held| held.ids.len()));
    let marker = move || {
        let (dragged, slot) = drag.get()?;
        let from = ids_now().iter().position(|held| *held == dragged)?;
        drop_marker(from, slot, position.get()?, count.get())
    };
    let step = move |up: bool| {
        if let Some(moved) = reorder_one_step(&ids_now(), &id, up) {
            set_ids(e, order, moved);
        }
    };
    let on_down = move |ev: PointerEvent| {
        if ev.button() != PRIMARY_BUTTON {
            return;
        }
        let Some(handle) = drag_rows::handle_of(&ev, HANDLE) else {
            return;
        };
        ev.prevent_default();
        let _ = handle.set_pointer_capture(ev.pointer_id());
        let slot = position.get_untracked().unwrap_or(0);
        drag.set(Some((id, slot)));
    };
    let on_move = move |ev: PointerEvent| {
        if ev.buttons() == 0 {
            drag.set(None);
            return;
        }
        if let Some(slot) = slot_under(&ev) {
            drag.update(|held| {
                if let Some(held) = held {
                    held.1 = slot;
                }
            });
        }
    };
    let on_up = move |_: PointerEvent| {
        let Some((id, slot)) = drag.get_untracked() else {
            return;
        };
        drag.set(None);
        if let Some(moved) = reorder_to_slot(&ids_now(), &id, slot) {
            set_ids(e, order, moved);
        }
    };
    view! {
        <div
            class="sermon-order__row"
            data-role="sermon-order-row"
            data-drop=marker
            data-dragging=move || {
                drag.with(|held| held.as_ref().is_some_and(|(dragged, _)| *dragged == id))
                    .then_some("true")
            }
        >
            <button
                type="button"
                class="ws-button ws-icon sermon-order__handle"
                data-role="sermon-drag-handle"
                aria-label="Presunúť položku"
                on:pointerdown=on_down
                on:pointermove=on_move
                on:pointerup=on_up
                on:pointercancel=move |_| drag.set(None)
                on:lostpointercapture=move |_| drag.set(None)
            >
                {icon(icon::HANDLE)}
            </button>
            <span class="sermon-order__label">{label}</span>
            <button
                type="button"
                class="ws-button ws-icon"
                data-role="sermon-order-up"
                aria-label="Vyššie"
                disabled=move || position.get() == Some(0)
                on:click=move |_| step(true)
            >
                {icon(icon::UP)}
            </button>
            <button
                type="button"
                class="ws-button ws-icon"
                data-role="sermon-order-down"
                aria-label="Nižšie"
                disabled=move || position.get().is_some_and(|at| at + 1 == count.get())
                on:click=move |_| step(false)
            >
                {icon(icon::DOWN)}
            </button>
        </div>
    }
}

#[component]
pub(super) fn ReorderSheet(e: Editor) -> impl IntoView {
    let drag = RwSignal::new(None);
    let order = RwSignal::new(Order::default());
    // A sheet opened from its URL is here before the sermon.
    let started = RwSignal::new(0_u32);
    Effect::new(move |_| {
        let text = e.text.get();
        if order.with_untracked(|held| held.text != text) {
            drag.set(None);
            order.set(Order::of(text));
            started.update(|start| *start += 1);
        }
    });
    // Rows of another start are others, although their numbers are the same.
    let rows = move || {
        let start = started.get();
        let ids = order.with(|held| held.ids.clone());
        ids.into_iter().map(|id| (start, id)).collect::<Vec<_>>()
    };
    let empty = move || e.detail.with(Option::is_some) && order.with(|held| held.ids.is_empty());
    view! {
        <Sheet s=e.s role="sermon-reorder" modal=true title=Signal::derive(|| "Poradie".to_string())>
            {move || {
                empty()
                    .then(|| {
                        view! {
                            <p class="study-empty" data-role="sermon-order-empty">
                                "Kázeň je zatiaľ prázdna"
                            </p>
                        }
                    })
            }}
            <div class="sermon-order" data-role="sermon-order">
                <For
                    each=rows
                    key=|row| *row
                    children=move |(_, id)| view! { <OrderRow e=e id=id order=order drag=drag /> }
                />
            </div>
        </Sheet>
    }
}
