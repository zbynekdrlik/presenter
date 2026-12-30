//! The Prepared tab's presentation list (#874): the operator's own order
//! (drag a card by its handle, or the arrow keys on the handle) and the
//! archive under it (Obnoviť / Zmazať natrvalo). Archiving replaces deleting
//! an active presentation; only an archived one can be deleted for good.
//!
//! The order logic is the plate list's (`nameplates::order`, generic): the
//! server wants the FULL active id set, so every new order holds every id
//! once. The drag uses POINTER events on a `touch-action: none` handle, the
//! repo's touch-capable pattern — HTML5 drag and drop never fires on a phone.

use leptos::prelude::*;
use presenter_api::bible::prepared::{
    DeletePrepared, ListAsk, ListPrepared, Order, OrderPrepared, PreparedRow, RestorePrepared,
};
use presenter_core::BiblePresentationId;
use wasm_bindgen::JsCast;
use web_sys::{KeyboardEvent, MouseEvent, PointerEvent};

use super::bible_card::shown_now;
use crate::api::call::call;
use crate::components::drag_rows::{handle_of, slot_under};
use crate::components::icon::{icon, BIN, HANDLE, PENCIL};
use crate::components::modal::{self, Dialog};
use crate::components::nameplates::order::{drop_marker, reorder_one_step, reorder_to_slot};
use crate::components::unread::Unread;
use crate::state::app_context::AppContext;
use crate::state::bible::{BibleState, PresentationDrag};
use crate::state::operator::OperatorState;
use crate::state::phone_over;
use crate::state::read::{ask_again, renew, Read};
use crate::state::sermon_list::sermon_badge;
use crate::utils::dom_attr::bool_attr;

const LIST: &str = "[data-role=\"presentations-list\"]";
const CARD: &str = "[data-role=\"presentation-card\"]";
const HANDLE_OF_CARD: &str = "[data-role=\"presentation-drag\"]";

/// `MouseEvent.button` of the primary button (left mouse, a finger, a pen).
const PRIMARY_BUTTON: i16 = 0;

/// Re-read both lists: the active one in its order and the archive. An
/// answer applies only while it is the newest request and no reorder is on
/// its way (an older answer must not undo an order the page just showed).
/// An open presentation that is in neither any more closes; the slides of one
/// that is follow the lists.
pub(crate) async fn reload_presentation_lists(bs: BibleState) {
    let gen = bs.presentation_list_gen.get_untracked() + 1;
    bs.presentation_list_gen.set(gen);
    let (active, archived) = (
        call(ListPrepared, (), ListAsk { archived: false }).await,
        call(ListPrepared, (), ListAsk { archived: true }).await,
    );
    if bs.presentation_list_gen.get_untracked() != gen
        || bs.presentation_order_sending.get_untracked()
    {
        return;
    }
    if let (Ok(active), Ok(archived), Some(open)) = (
        &active,
        &archived,
        bs.active_presentation_id.get_untracked(),
    ) {
        if !active.iter().chain(archived).any(|row| row.id == open) {
            bs.active_presentation_id.set(None);
        }
    }
    let active = active.map(|active| bs.presentations.set(active));
    let archived = archived.map(|archived| bs.archived_presentations.set(archived));
    // Each list says it, when it has nothing else to show.
    let _ = renew(bs.prepared_read, active);
    let _ = renew(bs.archive_read, archived);
    bs.presentation_lists_read.update(|read| *read += 1);
}

/// Its slides come to the right side, on a phone over the lists.
pub(super) fn open_presentation(bs: BibleState, ctx: AppContext, id: BiblePresentationId) {
    if bs.active_presentation_id.get_untracked() != Some(id) {
        bs.active_presentation_id.set(Some(id));
    }
    phone_over::ask_for_prepared(ctx, id);
}

/// Show `ids` as the new order at once, keep the moved card's handle focused,
/// and store the order. PUTs go one at a time; an order chosen while one is
/// on its way waits, and only the newest waiting one goes next.
fn save_order(
    bs: BibleState,
    ctx: AppContext,
    moved: BiblePresentationId,
    ids: Vec<BiblePresentationId>,
) {
    bs.presentation_list_gen.update(|gen| *gen += 1);
    bs.presentations.update(|list| {
        list.sort_by_key(|p| ids.iter().position(|id| *id == p.id).unwrap_or(usize::MAX));
    });
    refocus_handle(moved);
    bs.presentation_order_waiting.set(Some(ids));
    if bs.presentation_order_sending.get_untracked() {
        return;
    }
    bs.presentation_order_sending.set(true);
    leptos::task::spawn_local(async move {
        while let Some(ids) = bs
            .presentation_order_waiting
            .try_update(Option::take)
            .flatten()
        {
            match call(OrderPrepared, (), Order { ids }).await {
                Ok(()) => {}
                // 409: the list changed meanwhile (archived, added or moved
                // elsewhere, even on this page): the reload below shows it.
                Err(e) if e.is_conflict() => {
                    bs.presentation_order_waiting.set(None);
                    break;
                }
                Err(e) => {
                    ctx.talk.failed("Poradie sa neuložilo", &e);
                    bs.presentation_order_waiting.set(None);
                    break;
                }
            }
        }
        bs.presentation_order_sending.set(false);
        // The server's list decides (after a refusal, or a change elsewhere).
        reload_presentation_lists(bs).await;
    });
}

/// The keyed list moves a card with `insertBefore`, which drops the focus to
/// `<body>`: give it back to the moved card's handle, so ↑ / ↓ keep working.
/// Queued behind the list's render; only while nothing else took the focus.
fn refocus_handle(id: BiblePresentationId) {
    leptos::task::spawn_local(async move {
        if !crate::utils::window::focus_is_free() {
            return;
        }
        let selector = format!(
            "[data-role=\"presentation-card\"][data-presentation-id=\"{id}\"] [data-role=\"presentation-drag\"]"
        );
        let handle = crate::utils::window::document()
            .query_selector(&selector)
            .ok()
            .flatten()
            .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(handle) = handle {
            let _ = handle.focus();
        }
    });
}

fn current_ids(bs: BibleState) -> Vec<BiblePresentationId> {
    bs.presentations
        .with_untracked(|list| list.iter().map(|p| p.id).collect())
}

/// A card's `<For>` key: the id plus every field the card shows, so a rename
/// or a new slide count redraws it while a move only moves it.
fn card_key(
    p: &PreparedRow,
) -> (
    BiblePresentationId,
    String,
    usize,
    Option<chrono::NaiveDate>,
) {
    (p.id, p.name.clone(), p.slide_count, p.sermon_date)
}

/// The active list: one draggable card per presentation (keyed, so a move
/// keeps the card's DOM and its focus).
#[component]
pub(crate) fn PresentationList() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let presentations = bs.presentations;
    let drag = bs.presentation_drag;
    // A release or cancel that never reaches the handle (its card was
    // redrawn mid-drag, the pointer left the window) still ends the drag.
    let end_drag = move |_| {
        if drag.with_untracked(Option::is_some) {
            drag.set(None);
        }
    };
    let released = window_event_listener_untyped("pointerup", end_drag);
    let cancelled = window_event_listener_untyped("pointercancel", end_drag);
    on_cleanup(move || {
        released.remove();
        cancelled.remove();
    });
    // A card archived or deleted elsewhere while dragged ends its drag.
    Effect::new(move || {
        let gone = presentations.with(|list| {
            drag.with_untracked(|d| {
                d.as_ref()
                    .is_some_and(|d| list.iter().all(|p| p.id != d.id))
            })
        });
        if gone {
            drag.set(None);
        }
    });
    let is_empty = Memo::new(move |_| presentations.with(Vec::is_empty));
    view! {
        <div class="list" data-role="presentations-list">
            {move || {
                let words = "Zatiaľ žiadne prezentácie.";
                is_empty.get().then(|| nothing_in(bs, bs.prepared_read, "presentations-unread", words))
            }}
            <For
                each=move || presentations.get()
                key=card_key
                children=|p| view! { <PresentationCard presentation=p /> }
            />
        </div>
    }
}

#[component]
fn PresentationCard(presentation: PreparedRow) -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let drag = bs.presentation_drag;
    let id = presentation.id;
    let name = presentation.name;
    let count = presentation.slide_count;
    let badge = presentation.sermon_date.map(sermon_badge);
    let is_sermon = badge.is_some();

    // The card's place, read from the list as it is NOW (never captured).
    let position = Memo::new(move |_| {
        bs.presentations
            .with(|list| list.iter().position(|p| p.id == id))
    });
    let is_active = move || bs.active_presentation_id.get() == Some(id);
    let dragging = move || drag.get().is_some_and(|d| d.id == id);
    let marker = move || {
        let d = drag.get().filter(|d| d.id != id)?;
        let pos = position.get()?;
        bs.presentations.with(|list| {
            let from = list.iter().position(|p| p.id == d.id)?;
            drop_marker(from, d.slot, pos, list.len())
        })
    };

    // The verse on the wall is one of the open presentation's.
    let is_live = Memo::new(move |_| {
        let slides = bs.active_presentation_slides;
        is_active() && slides.with(|all| all.iter().any(|slide| shown_now(ctx, slide)))
    });
    let on_open = move |_| open_presentation(bs, ctx, id);
    let on_edit = move |_| modal::open(op, Dialog::Prepared(id));
    let on_down = move |ev: PointerEvent| {
        if ev.button() != PRIMARY_BUTTON {
            return;
        }
        let Some(handle) = handle_of(&ev, HANDLE_OF_CARD) else {
            return;
        };
        let _ = handle.set_pointer_capture(ev.pointer_id());
        ev.prevent_default();
        if let Some(slot) = position.get_untracked() {
            drag.set(Some(PresentationDrag { id, slot }));
        }
    };
    let on_move = move |ev: PointerEvent| {
        let Some(current) = drag.get_untracked().filter(|d| d.id == id) else {
            return;
        };
        // No button held any more (a lost release): the drag ends.
        if ev.buttons() == 0 {
            drag.set(None);
            return;
        }
        if let Some(slot) = slot_under(&ev, HANDLE_OF_CARD, LIST, CARD) {
            if slot != current.slot {
                drag.set(Some(PresentationDrag { slot, ..current }));
            }
        }
    };
    let on_up = {
        move |ev: PointerEvent| {
            let Some(current) = drag.get_untracked().filter(|d| d.id == id) else {
                return;
            };
            drag.set(None);
            let slot = slot_under(&ev, HANDLE_OF_CARD, LIST, CARD).unwrap_or(current.slot);
            if let Some(ids) = reorder_to_slot(&current_ids(bs), &id, slot) {
                save_order(bs, ctx, id, ids);
            }
        }
    };
    let on_cancel = move |_: PointerEvent| {
        if drag.get_untracked().is_some_and(|d| d.id == id) {
            drag.set(None);
        }
    };
    let on_key = move |ev: KeyboardEvent| {
        let up = match ev.key().as_str() {
            "ArrowUp" => true,
            "ArrowDown" => false,
            _ => return,
        };
        ev.prevent_default();
        if let Some(ids) = reorder_one_step(&current_ids(bs), &id, up) {
            save_order(bs, ctx, id, ids);
        }
    };

    view! {
        <div
            class="list-row"
            data-presentation-id=id.to_string()
            data-role="presentation-card"
            data-dragging=move || bool_attr(dragging())
            data-drop=marker
        >
            <button
                type="button"
                class="ws-row"
                class:two=is_sermon
                class:ws-live=is_live
                data-role="presentation-open"
                aria-current=move || bool_attr(is_active())
                on:click=on_open
            >
                <span>
                    {name}
                    {badge
                        .map(|badge| {
                            view! {
                                <span class="why" data-role="presentation-sermon-badge">{badge}</span>
                            }
                        })}
                </span>
                <i data-role="presentation-count">{count}</i>
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon list-handle"
                data-role="presentation-drag"
                title="Ťahaním presunieš prezentáciu (alebo šípkami hore a dole)"
                aria-label="Presunúť prezentáciu"
                on:pointerdown=on_down
                on:pointermove=on_move
                on:pointerup=on_up
                on:pointercancel=on_cancel
                on:lostpointercapture=on_cancel
                on:keydown=on_key
            >
                {icon(HANDLE)}
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role="presentation-edit"
                aria-label="Premenovať alebo archivovať"
                title="Premenovať alebo archivovať"
                on:click=on_edit
            >
                {icon(PENCIL)}
            </button>
        </div>
    }
}

/// What stands in `list` when it has no presentation.
fn nothing_in(
    bs: BibleState,
    list: RwSignal<Read<()>>,
    role: &'static str,
    empty: &'static str,
) -> AnyView {
    let words = match list.get() {
        Read::Here(()) => empty,
        Read::Underway => "Načítavam prezentácie…",
        Read::Failed(words) => {
            let again = move |()| {
                ask_again(list);
                leptos::task::spawn_local(reload_presentation_lists(bs));
            };
            return view! { <Unread role=role words=words again=again /> }.into_any();
        }
    };
    view! { <p class="list-none">{words}</p> }.into_any()
}

/// The archive under the active list, collapsed until opened.
#[component]
pub(crate) fn PresentationArchive() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let archived = bs.archived_presentations;
    let is_empty = Memo::new(move |_| archived.with(Vec::is_empty));
    let is_read = Memo::new(move |_| bs.archive_read.with(|read| read.here().is_some()));
    view! {
        <details class="list-more" data-role="presentations-archive">
            <summary data-role="presentations-archive-toggle">
                {move || match is_read.get() {
                    true => format!("Archív ({})", archived.with(Vec::len)),
                    false => "Archív".to_string(),
                }}
            </summary>
            <div class="list" data-role="presentations-archive-list">
                {move || {
                    let words = "Archív je prázdny.";
                    is_empty.get().then(|| nothing_in(bs, bs.archive_read, "archive-unread", words))
                }}
                {move || {
                    let rows = archived.get().into_iter();
                    rows.map(|p| view! { <ArchivedCard presentation=p /> }).collect_view()
                }}
            </div>
        </details>
    }
}

#[component]
fn ArchivedCard(presentation: PreparedRow) -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let id = presentation.id;
    let name = presentation.name.clone();
    let badge = presentation.sermon_date.map(sermon_badge);
    let is_sermon = badge.is_some();

    let on_restore = {
        let name = name.clone();
        move |_: MouseEvent| {
            let (name, ctx) = (name.clone(), ctx);
            leptos::task::spawn_local(async move {
                match call(RestorePrepared, id, ()).await {
                    Ok(()) => ctx.talk.good(format!("Obnovené: {name}")),
                    Err(e) => ctx.talk.failed("Obnovenie zlyhalo", &e),
                }
                reload_presentation_lists(bs).await;
            });
        }
    };
    let on_delete = {
        let name = name.clone();
        move |_: MouseEvent| {
            let question = format!("Natrvalo zmazať „{name}“?");
            let name = name.clone();
            ctx.talk
                .ask_with(question, "Toto sa nedá vrátiť.", "Zmazať", move || {
                    let name = name.clone();
                    leptos::task::spawn_local(async move {
                        match call(DeletePrepared, id, ()).await {
                            Ok(()) => {
                                if bs.active_presentation_id.get_untracked() == Some(id) {
                                    bs.active_presentation_id.set(None);
                                    bs.active_presentation_slides.set(Vec::new());
                                }
                                ctx.talk.good(format!("Zmazané: {name}"));
                            }
                            Err(e) => ctx.talk.failed("Mazanie zlyhalo", &e),
                        }
                        reload_presentation_lists(bs).await;
                    });
                });
        }
    };

    view! {
        <div class="list-row" data-role="archived-presentation" data-presentation-id=id.to_string()>
            <div class="ws-row" class:two=is_sermon>
                <span>
                    {name}
                    {badge
                        .map(|badge| {
                            view! {
                                <span class="why" data-role="presentation-sermon-badge">{badge}</span>
                            }
                        })}
                </span>
            </div>
            <button
                type="button"
                class="ws-button ws-quiet"
                data-role="archived-restore"
                on:click=on_restore
            >
                "Obnoviť"
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role="archived-delete"
                title="Zmazať natrvalo"
                aria-label="Zmazať natrvalo"
                on:click=on_delete
            >
                {icon(BIN)}
            </button>
        </div>
    }
}
