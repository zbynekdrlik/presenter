//! Slide multi-select clipboard UI (#554): the selection panel, per-card
//! checkbox + selected/cut markers, the "paste here" insertion bars, the
//! window keyboard shortcuts, and the copy/cut/paste/clear actions. The pure
//! order/shortcut logic lives in `slide_selection_logic.rs`; this file is the
//! DOM/Leptos wiring. Reused from `slide_list.rs`.

use leptos::prelude::*;
use presenter_api::library::slides::{OrderSlides, Paste, PasteSlides, SlideOrder};
use presenter_core::{PresentationId, SlideId};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::operator::{ClipboardMode, OperatorState, SlideClipboard};

use super::slide_changes::{change_slides, is_shown, read_again};
use super::slide_selection_logic::{
    cut_splice_order, range_select_by_anchor_id, shortcut_action, ShortcutAction,
};

/// Ordered slide ids of the currently open presentation (untracked snapshot).
fn current_slide_ids(ctx: AppContext) -> Vec<SlideId> {
    ctx.selected_presentation.with_untracked(|song| {
        let slides = song.iter().flat_map(|song| &song.slides);
        slides.map(|slide| slide.id).collect()
    })
}

/// The open presentation's id, or `None` when nothing is loaded.
fn current_pres_id(ctx: AppContext) -> Option<PresentationId> {
    let song = ctx.selected_presentation;
    song.with_untracked(|song| song.as_ref().map(|song| song.id))
}

/// True while a TEXT-ENTRY field — a textarea, a `<select>`, a
/// contenteditable element, or a non-checkbox input (#558 V10) — holds
/// focus. The guard that keeps Ctrl+C/X/V from firing while the user is
/// typing/selecting slide content, or interacting with an unrelated form
/// control (e.g. the stage-layout `<select>` dropdown). A focused selection
/// CHECKBOX must NOT suppress the shortcut (you select with the checkbox,
/// then Ctrl+C), so it is the ONE input type excluded here. This is the
/// "never fire outside the slide grid" intent of the spec; `is_interactive_tag`
/// stays the guard for the per-card CLICK, where its breadth (incl. checkbox)
/// is correct.
fn text_entry_focused() -> bool {
    let doc = crate::utils::window::document();
    let Some(active) = doc.active_element() else {
        return false;
    };
    let tag = active.tag_name().to_lowercase();
    if tag == "textarea" || tag == "select" {
        return true;
    }
    if tag == "input" {
        let is_slide_select_checkbox = active.get_attribute("type").as_deref() == Some("checkbox")
            && active.get_attribute("data-role").as_deref() == Some("slide-select-checkbox");
        return !is_slide_select_checkbox;
    }
    active
        .dyn_ref::<web_sys::HtmlElement>()
        .map(|el| el.is_content_editable())
        .unwrap_or(false)
}

/// Per-card `Memo`: is this slide currently selected? Copy + `PartialEq`, so
/// the checkbox `checked` and the `--selected` class update WITHOUT a list
/// rebuild.
pub(super) fn selected_memo(op: OperatorState, slide_id: SlideId) -> Memo<bool> {
    let selected = op.selected_slide_ids;
    Memo::new(move |_| selected.with(|s| s.contains(&slide_id)))
}

/// Per-card `Memo`: is this slide part of a `Cut` clipboard (→ dim + badge)?
pub(super) fn cut_memo(op: OperatorState, slide_id: SlideId) -> Memo<bool> {
    let clipboard = op.clipboard;
    Memo::new(move |_| {
        clipboard.with(|c| {
            c.as_ref()
                .map(|cb| cb.mode == ClipboardMode::Cut && cb.slide_ids.contains(&slide_id))
                .unwrap_or(false)
        })
    })
}

/// The per-card select checkbox (edit mode only). Controlled: `prop:checked`
/// reads `selected_memo`; the click `prevent_default`s the native toggle and
/// drives the selection set. Plain click toggles + sets the anchor; Shift+click
/// selects the inclusive range from the anchor.
pub(super) fn render_select_checkbox(
    ctx: AppContext,
    op: OperatorState,
    slide_id: SlideId,
    index: usize,
) -> impl IntoView {
    let checked = selected_memo(op, slide_id);
    view! {
        <input
            type="checkbox"
            class="operator__slide-select"
            data-role="slide-select-checkbox"
            data-slide-select-index=index
            prop:checked=move || checked.get()
            on:click=move |ev: web_sys::MouseEvent| {
                // #602 defect 1: NO `ev.prevent_default()` here. Canceling
                // the click's default action triggers the input's HTML
                // "canceled activation steps", which revert the native
                // `checked` IDL property AFTER this listener returns — i.e.
                // AFTER Leptos's queued `prop:checked` effect (above)
                // already wrote the new value. The revert wins, so native
                // `.checked` desyncs from app state forever while the
                // reactive UI (selection count, `--selected` card class)
                // stays correct. `on:click` itself is kept — Shift+click
                // needs `shift_key()`, which `on:change` cannot see.
                let ids = current_slide_ids(ctx);
                let mut handled_as_range = false;
                if ev.shift_key() {
                    if let Some(anchor_id) = op.selection_anchor_id.get_untracked() {
                        // #558 V9: resolve the anchor's CURRENT index by id —
                        // a vanished anchor (e.g. deleted since) falls through
                        // to a plain click below, never a guessed range.
                        if let Some(next) = range_select_by_anchor_id(
                            &ids,
                            anchor_id,
                            index,
                            &op.selected_slide_ids.get_untracked(),
                        ) {
                            op.selected_slide_ids.set(next);
                            handled_as_range = true;
                        }
                    }
                }
                if !handled_as_range {
                    // Plain click (or Shift with no anchor yet, or a
                    // vanished anchor): toggle this id.
                    op.selected_slide_ids.update(|set| {
                        if !set.remove(&slide_id) {
                            set.insert(slide_id);
                        }
                    });
                    op.selection_anchor_id.set(Some(slide_id));
                }
                // Without `prevent_default`, the browser's own native toggle
                // already applied its OWN idea of `checked` before this
                // listener even ran — which may not match the app state
                // above (e.g. a Shift+click on an already-checked box that
                // the range logic leaves checked, or one it un-checks).
                // Force the clicked element's native `checked` to match the
                // real post-update state; peers touched by a Shift range get
                // theirs from the normal reactive `prop:checked` effect —
                // only the element that received THIS click needs the
                // explicit sync.
                let now_selected = op.selected_slide_ids.get_untracked().contains(&slide_id);
                if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                    input.set_checked(now_selected);
                }
            }
        />
    }
}

/// A "paste here" insertion bar for `gap` (0..=len). Rendered by
/// `slide_list.rs` only when the clipboard is non-empty. Click OR block-drop →
/// paste at `gap`; hover → remember `gap` for Ctrl/Cmd+V.
pub(super) fn render_insertion_bar(
    ctx: AppContext,
    op: OperatorState,
    gap: usize,
) -> impl IntoView {
    let paste_target_gap = op.paste_target_gap;
    let dragging_clipboard = op.dragging_clipboard;
    view! {
        <div
            class="operator__slide-insert-bar"
            data-role="slide-insert-bar"
            data-insert-index=gap
            on:mouseenter=move |_| paste_target_gap.set(Some(gap))
            on:dragover=move |ev: web_sys::DragEvent| {
                if dragging_clipboard.get_untracked() {
                    ev.prevent_default();
                }
            }
            on:drop=move |ev: web_sys::DragEvent| {
                if op.dragging_clipboard.get_untracked() {
                    ev.prevent_default();
                    paste_at_gap(ctx, op, gap);
                }
            }
            on:click=move |_| paste_at_gap(ctx, op, gap)
        >
            <span class="operator__slide-insert-hint">"Vložiť sem"</span>
        </div>
    }
}

/// Copy the current selection into the clipboard (`Copy` mode). No-op if empty.
pub(super) fn copy_selection(ctx: AppContext, op: OperatorState) {
    set_clipboard(ctx, op, ClipboardMode::Copy);
}

/// Cut the current selection into the clipboard (`Cut` mode). Non-destructive:
/// the originals stay until a paste succeeds. No-op if empty.
pub(super) fn cut_selection(ctx: AppContext, op: OperatorState) {
    set_clipboard(ctx, op, ClipboardMode::Cut);
}

fn set_clipboard(ctx: AppContext, op: OperatorState, mode: ClipboardMode) {
    let Some(pres_id) = current_pres_id(ctx) else {
        return;
    };
    let selected = op.selected_slide_ids.get_untracked();
    if selected.is_empty() {
        return;
    }
    // Capture in list order.
    let slide_ids: Vec<SlideId> = current_slide_ids(ctx)
        .into_iter()
        .filter(|id| selected.contains(id))
        .collect();
    if slide_ids.is_empty() {
        return;
    }
    op.clipboard.set(Some(SlideClipboard {
        slide_ids,
        mode,
        presentation_id: pres_id,
    }));
    // #602 defect 3: entering the clipboard begins the "choosing a paste
    // target" interaction — this is what turns the grid single-column.
    op.choosing_paste_target.set(true);
}

/// Clear the clipboard, selection, anchor, and paste target (Escape / Clear /
/// presentation switch). Nothing is deleted — a cut is simply abandoned.
pub(super) fn clear_selection_and_clipboard(op: OperatorState) {
    op.clipboard.set(None);
    op.selected_slide_ids.set(std::collections::HashSet::new());
    op.selection_anchor_id.set(None);
    op.paste_target_gap.set(None);
    op.choosing_paste_target.set(false);
}

/// The slide id CURRENTLY at index `gap` — the anchor a paste inserted at
/// `gap` must land BEFORE; `None` when `gap` is at (or past) the end
/// (#558 V8). Resolved fresh from the live DOM-backed list, never a value
/// captured earlier.
fn anchor_slide_id_for_gap(ctx: AppContext, gap: usize) -> Option<SlideId> {
    current_slide_ids(ctx).get(gap).copied()
}

/// Paste the clipboard at `gap` (0..=len). Copy → the paste endpoint (by
/// ANCHOR slide id, #558 V8); Cut → the existing reorder endpoint via
/// `cut_splice_order` (already carries the full target order, so it has no
/// raw-index race to fix). This is the ONE entry point every paste trigger
/// (insertion-bar click/drop, the toolbar Paste button, Ctrl+V) funnels
/// through, so it is also the single place that guards against queuing a
/// second paste while one is already resolving (F3).
pub(super) fn paste_at_gap(ctx: AppContext, op: OperatorState, gap: usize) {
    // F3: never queue a second paste while one is still in flight — without
    // this, a rapid double-click on the Paste button, held Ctrl+V
    // key-repeat, or a stray extra bar click could each fire their own
    // paste back-to-back, every one landing wherever the end of the list
    // happened to be when IT resolved, with no undo.
    if op.paste_in_flight.get_untracked() {
        return;
    }
    let Some(clipboard) = op.clipboard.get_untracked() else {
        return;
    };
    let Some(pres_id) = current_pres_id(ctx) else {
        return;
    };
    // A clipboard captured in a DIFFERENT presentation is stale by definition
    // (scope: one presentation for now).
    if clipboard.presentation_id != pres_id {
        clear_selection_and_clipboard(op);
        return;
    }
    op.paste_in_flight.set(true);
    match clipboard.mode {
        ClipboardMode::Copy => {
            let anchor_slide_id = anchor_slide_id_for_gap(ctx, gap);
            paste_copy(ctx, op, pres_id, clipboard.slide_ids, anchor_slide_id)
        }
        ClipboardMode::Cut => paste_cut(ctx, op, pres_id, clipboard.slide_ids, gap),
    }
}

/// The choice of a place is over; the next one starts from nothing (#602).
fn stop_choosing(op: OperatorState) {
    op.choosing_paste_target.set(false);
    op.paste_target_gap.set(None);
}

fn paste_copy(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    slide_ids: Vec<SlideId>,
    anchor_slide_id: Option<SlideId>,
) {
    let ask = Paste {
        slide_ids,
        anchor_slide_id,
    };
    leptos::task::spawn_local(async move {
        let pasted = change_slides(ctx, op, song, call(PasteSlides, song, ask)).await;
        match pasted {
            Err(err) if !err.is_refused_write() && !err.is_conflict() => {
                ctx.show_toast("Vloženie zlyhalo — skús znova", "error");
            }
            // The rest is only for the song the paste was made in: another one
            // open by now may have its own slides in the clipboard.
            _ if !is_shown(ctx, song) => {}
            // The clipboard is kept: the same slides can go elsewhere too.
            Ok(()) => stop_choosing(op),
            Err(err) if err.is_refused_write() => {
                op.clipboard.set(None);
                stop_choosing(op);
                ctx.show_toast("Tieto snímky už neexistujú", "error");
            }
            // The slide they should have gone before is gone: the operator
            // chooses the place again in the song as it is now (#558).
            Err(_) => {
                if read_again(ctx, op, song).await {
                    let told = "Miesto vloženia sa zmenilo — obnovené, skús znova";
                    ctx.show_toast(told, "error");
                }
            }
        }
        op.paste_in_flight.set(false);
    });
}

/// Paste at the currently armed gap — or, if nothing is armed, RE-ARM the
/// chooser and wait instead of silently pasting at a stale/default gap. A
/// completed paste clears both `choosing_paste_target` and
/// `paste_target_gap` (#602 defect 3), so a later Paste button / Ctrl+V
/// with a retained clipboard must ask "where?" again — exactly like Copy/Cut
/// starting a fresh interaction — rather than reuse the last-hovered gap or
/// silently land at the end (#602 re-paste-into-several-gaps regression).
///
/// F3: the OLD guard here (`gap.is_none() && !choosing`) only deferred the
/// FIRST activation with nothing hovered — a SECOND activation (an ordinary
/// double-click on the Paste button, or Ctrl+V key-repeat) found
/// `choosing_paste_target` already `true` and fell through to
/// `unwrap_or(len)`, silently pasting at the END of the list with no undo.
/// Falling through is gone: with no gap armed, EVERY activation just
/// (re-)arms the chooser and returns, no matter how many times it fires.
fn paste_at_target_or_rearm(ctx: AppContext, op: OperatorState) {
    if op.clipboard.get_untracked().is_none() {
        return;
    }
    let Some(gap) = op.paste_target_gap.get_untracked() else {
        op.choosing_paste_target.set(true);
        return;
    };
    let len = current_slide_ids(ctx).len();
    paste_at_gap(ctx, op, gap.min(len));
}

fn paste_cut(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    cut: Vec<SlideId>,
    gap: usize,
) {
    let Some(slide_ids) = cut_splice_order(&current_slide_ids(ctx), &cut, gap) else {
        clear_selection_and_clipboard(op);
        op.paste_in_flight.set(false);
        ctx.show_toast("Tieto snímky už neexistujú", "error");
        return;
    };
    let change = call(OrderSlides, song, SlideOrder { slide_ids });
    leptos::task::spawn_local(async move {
        match change_slides(ctx, op, song, change).await {
            Ok(()) if is_shown(ctx, song) => clear_selection_and_clipboard(op),
            Ok(()) => {}
            // The slides stay where they were, still marked.
            Err(_) => ctx.show_toast("Presun zlyhal — skús znova", "error"),
        }
        op.paste_in_flight.set(false);
    });
}

/// Clear selection + clipboard whenever the open presentation changes (spec
/// scope: one presentation). Called once from `SlideList`.
pub(super) fn setup_selection_clear_on_switch(ctx: AppContext, op: OperatorState) {
    let selected_presentation_id = ctx.selected_presentation_id;
    Effect::new(move |prev: Option<Option<PresentationId>>| {
        let current = selected_presentation_id.get();
        if let Some(prev) = prev {
            if prev != current {
                clear_selection_and_clipboard(op);
            }
        }
        current
    });
}

/// Disarm the "choosing a paste target" interaction the moment the view
/// switches to LIVE mode (F1). `choosing_paste_target` is what drives
/// `slide_list.rs`'s single-column grid class and its clickable "paste
/// here" insertion bars — but BOTH normal ways to clear it are themselves
/// gated on edit mode and so are dead once live mode is active: Escape
/// early-returns on `mode == "live"` in `setup_clipboard_keyboard` above,
/// and the panel hosting the Clear button is hidden by its own
/// `mode != "live"` visibility check in `SlideSelectionPanel`. Without this
/// watcher, a chooser armed right before switching to live stays armed
/// forever — the grid stays stuck single-column with a bar a stray click
/// can use to silently reorder slides during a live service. Root-caused
/// here (one watcher) rather than adding an `is_edit &&` guard at every
/// render site that reads the flag. Called once from `SlideList`.
pub(super) fn setup_paste_chooser_clear_on_live(ctx: AppContext, op: OperatorState) {
    let mode = ctx.mode;
    Effect::new(move |_| {
        if mode.get() == "live" {
            op.choosing_paste_target.set(false);
            op.paste_target_gap.set(None);
        }
    });
}

/// Install the ONE window keydown listener for the clipboard shortcuts
/// (mirrors the operator page's existing global handler — the slide grid never
/// holds DOM focus, so a container-scoped listener could never fire). Acts only
/// in edit mode with a presentation open, and never while a text field is
/// focused. Called once from `SlideList`.
pub(super) fn setup_clipboard_keyboard(ctx: AppContext, op: OperatorState) {
    let handler =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            // Only in edit mode, with a presentation open, AND while the
            // worship editor is the ACTIVE view (#558 V5). The operator
            // page mounts every view's panel simultaneously (CSS toggles
            // visibility — see `pages/operator.rs`), so this WINDOW
            // listener stays live even while the Bible/timers/settings
            // panel is showing; without the view check, Ctrl+C on one of
            // those hidden panels hijacked native copy and silently
            // mutated the (hidden) worship song's clipboard.
            if ctx.mode.get_untracked() == "live"
                || ctx.view.get_untracked() != "worship"
                || ctx.selected_presentation.get_untracked().is_none()
            {
                return;
            }
            let ctrl_or_meta = ev.ctrl_key() || ev.meta_key();
            let Some(action) = shortcut_action(&ev.key(), ctrl_or_meta) else {
                return;
            };
            // Never fire copy/cut/paste from inside a text field. Escape is
            // allowed to clear even from a field.
            if !matches!(action, ShortcutAction::Clear) && text_entry_focused() {
                return;
            }
            match action {
                ShortcutAction::Copy => {
                    if !op.selected_slide_ids.get_untracked().is_empty() {
                        ev.prevent_default();
                        copy_selection(ctx, op);
                    }
                }
                ShortcutAction::Cut => {
                    if !op.selected_slide_ids.get_untracked().is_empty() {
                        ev.prevent_default();
                        cut_selection(ctx, op);
                    }
                }
                ShortcutAction::Paste => {
                    if op.clipboard.get_untracked().is_some() {
                        ev.prevent_default();
                        paste_at_target_or_rearm(ctx, op);
                    }
                }
                ShortcutAction::Clear => {
                    if op.clipboard.get_untracked().is_some()
                        || !op.selected_slide_ids.get_untracked().is_empty()
                    {
                        clear_selection_and_clipboard(op);
                    }
                }
            }
        });
    let window = crate::utils::window::window();
    let _ = window.add_event_listener_with_callback("keydown", handler.as_ref().unchecked_ref());
    // Forget: the operator page has no client-side router, so this window
    // listener lives for the page's lifetime (same pattern as the settings
    // pollers — gloo Interval/Closure cannot ride `on_cleanup`, see
    // `.claude/skills/ui/SKILL.md`).
    handler.forget();
}

/// The sticky selection panel above the slide list (edit mode). Shows the count
/// and Copy / Cut / Paste / Clear, plus a draggable block handle when the
/// clipboard is non-empty. Visible only when something is selected OR the
/// clipboard is non-empty. #602 defect 2: each action button carries its
/// keyboard shortcut as VISIBLE text (not just a hover `title`) so the
/// clipboard actions are discoverable without prior knowledge the moment a
/// selection exists.
#[component]
pub fn SlideSelectionPanel() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    let mode = ctx.mode;
    let selected_slide_ids = op.selected_slide_ids;
    let clipboard = op.clipboard;
    let paste_target_gap = op.paste_target_gap;
    let visible = move || {
        mode.get() != "live"
            && (!selected_slide_ids.with(|s| s.is_empty()) || clipboard.get().is_some())
    };

    view! {
        <Show when=visible fallback=|| ()>
            <div class="operator__slide-selection" data-role="slide-selection-panel">
                <span
                    class="operator__slide-selection-count"
                    data-role="slide-selection-count"
                >
                    {move || format!("Vybrané: {}", selected_slide_ids.with(|s| s.len()))}
                </span>
                <button
                    type="button"
                    class="operator__list-action"
                    data-action="copy"
                    data-role="slide-copy"
                    title="Kopírovať vybrané snímky (Ctrl+C)"
                    on:click=move |_| copy_selection(ctx, op)
                >
                    "Kopírovať "
                    <span
                        class="operator__slide-selection-shortcut"
                        data-role="slide-selection-shortcut"
                    >"Ctrl+C"</span>
                </button>
                <button
                    type="button"
                    class="operator__list-action"
                    data-action="cut"
                    data-role="slide-cut"
                    title="Vystrihnúť vybrané snímky (Ctrl+X)"
                    on:click=move |_| cut_selection(ctx, op)
                >
                    "Vystrihnúť "
                    <span
                        class="operator__slide-selection-shortcut"
                        data-role="slide-selection-shortcut"
                    >"Ctrl+X"</span>
                </button>
                <button
                    type="button"
                    class="operator__list-action"
                    data-action="paste"
                    data-role="slide-paste"
                    // F3: this activation may just be ARMING the
                    // chooser (no gap highlighted yet) rather
                    // than pasting — the static "at the
                    // highlighted gap" wording was wrong for
                    // that first click. Reflect which state
                    // this button is actually in.
                    title=move || {
                        if paste_target_gap.get().is_some() {
                            "Vložiť na zvýraznené miesto (Ctrl+V)"
                        } else {
                            "Klikni na medzeru, kam vložiť, potom znova Vložiť (Ctrl+V)"
                        }
                    }
                    prop:disabled=move || clipboard.get().is_none()
                    on:click=move |_| paste_at_target_or_rearm(ctx, op)
                >
                    "Vložiť "
                    <span
                        class="operator__slide-selection-shortcut"
                        data-role="slide-selection-shortcut"
                    >"Ctrl+V"</span>
                </button>
                <button
                    type="button"
                    class="operator__list-action"
                    data-action="clear"
                    data-role="slide-clear"
                    title="Zrušiť výber a schránku (Esc)"
                    on:click=move |_| clear_selection_and_clipboard(op)
                >
                    "Zrušiť "
                    <span
                        class="operator__slide-selection-shortcut"
                        data-role="slide-selection-shortcut"
                    >"Esc"</span>
                </button>
                <Show when=move || clipboard.get().is_some() fallback=|| ()>
                    {
                        let dragging_clipboard = op.dragging_clipboard;
                        view! {
                            <span
                                class="operator__slide-selection-drag"
                                data-role="clipboard-drag"
                                draggable="true"
                                title="Pretiahni blok na medzeru"
                                on:dragstart=move |ev: web_sys::DragEvent| {
                                    if let Some(dt) = ev.data_transfer() {
                                        let _ = dt.set_data("application/x-slide-clipboard", "1");
                                        dt.set_effect_allowed("move");
                                    }
                                    dragging_clipboard.set(true);
                                }
                                on:dragend=move |_| dragging_clipboard.set(false)
                            >"\u{2195} Presunúť blok"</span>
                        }
                    }
                </Show>
            </div>
        </Show>
    }
}
