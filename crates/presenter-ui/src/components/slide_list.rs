use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::library::slides::{
    AddSlide, DeleteSlide, DuplicateSlide, Position, ReadGroupColors,
};
use presenter_core::{resolve_sequence, PresentationId, ResolvedSlide, Slide, SlideId};
use wasm_bindgen::JsCast;

use crate::api;
use crate::api::call::call;
use crate::api::ApiError;
use crate::state::operator::{OperatorState, SaveStatus};
use crate::state::AppContext;
use crate::utils::color::group_pill_style;

use super::slide_columns::SlideColumnsControl;
use super::slide_list_scroll::{
    handle_wheel_event, scroll_slide_into_view, setup_scroll_on_song_shown,
};
use super::slide_list_utils::{
    field_has_warning, format_multiline, is_interactive_tag, moved_past_tap, resolve_group_display,
    slide_has_any_warning,
};
use super::slide_reorder::{handle_slide_drop, render_song_bubble};
use super::slide_save::{change_slides, save_fields};
use super::slide_selection::{
    cut_memo, render_insertion_bar, render_select_checkbox, selected_memo,
    setup_clipboard_keyboard, setup_paste_chooser_clear_on_live, setup_selection_clear_on_switch,
    SlideSelectionPanel,
};

#[component]
pub fn SlideList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    let group_colors = RwSignal::new(HashMap::<String, String>::new());
    leptos::task::spawn_local(async move {
        if let Ok(colors) = call(ReadGroupColors, (), ()).await {
            group_colors.set(colors);
        }
    });

    // #515: per-slide stage-layout markers of the open presentation
    // (slide_id → layout_code), maintained by the picker module (clears on
    // presentation switch + stale-response guard).
    let slide_stage_markers =
        crate::components::slide_stage_layout_picker::use_slide_stage_markers(ctx);

    // Scroll active slide into view when stage's current slide changes —
    // in Live mode only. #853: in Edit mode the operator owns the scroll; AbleSet
    // advancing the stage every few seconds must not drag the list away from the
    // slide being edited. The mode is read untracked, so switching modes never
    // scrolls by itself.
    {
        let stage_snapshot = ctx.stage_snapshot;
        let mode = ctx.mode;
        Effect::new(move |prev_id: Option<Option<SlideId>>| {
            let current_id =
                stage_snapshot.with(|stage| stage.as_ref().and_then(|s| s.current_slide_id));
            let is_live = mode.get_untracked() == "live";
            if is_live && current_id != prev_id.flatten() {
                if let Some(slide_id) = current_id {
                    gloo_timers::callback::Timeout::new(0, move || {
                        scroll_slide_into_view(slide_id);
                    })
                    .forget();
                }
            }
            current_id
        });
    }

    // #271 / #853: scroll a newly shown song to its top, or to the stage slide.
    setup_scroll_on_song_shown(ctx);

    // #554: clear selection/clipboard on song switch + the window C/X/V/Escape
    // shortcut listener. F1: also disarm the paste-target chooser on a
    // switch to live mode (Escape/Clear can't reach it there — see
    // `setup_paste_chooser_clear_on_live`). All one-time setups.
    setup_selection_clear_on_switch(ctx, op);
    setup_clipboard_keyboard(ctx, op);
    setup_paste_chooser_clear_on_live(ctx, op);

    let trigger_slide = move |song: PresentationId, slide: SlideId, next: Option<SlideId>| {
        let playlist_id = ctx.catalog.playlist_id();
        // #496: send the selected playlist-entry index so the server marks the
        // triggered occurrence of a repeated song active (None outside a playlist).
        let entry_index = ctx.selected_entry_index.get_untracked();
        op.triggering_slide_id.set(Some(slide));
        leptos::task::spawn_local(async move {
            let _ = api::stage::update_state(&api::stage::StageStateRequest {
                presentation_id: song,
                current_slide_id: slide,
                next_slide_id: next,
                playlist_id,
                entry_index,
            })
            .await;
            op.triggering_slide_id.set(None);
        });
    };

    let add_slide = move |_: web_sys::MouseEvent| {
        let song = ctx.selected_presentation;
        if let Some(song) = song.with_untracked(|song| song.as_ref().map(|song| song.id)) {
            change(ctx, op, song, call(AddSlide, song, Position::default()));
        }
    };

    view! {
        <section class="operator__slides-column">
            // #875 mockup v3: on a desktop this row is the work area's top —
            // the song title (bold, draggable into a playlist), "+ snímka"
            // and "Snímok v riadku − N +". The phone keeps its sticky bubble
            // and the floating "+" over the slides.
            <div class="operator__slides-toolbar operator__slides-toolbar--minimal operator__worktop">
                {render_song_bubble(ctx, op, false)}
                <Show
                    when=move || {
                        !ctx.phone_shell.get() && ctx.selected_presentation.with(|p| p.is_some())
                    }
                    fallback=|| ()
                >
                    <button
                        type="button"
                        class="operator__worktop-add"
                        data-role="add-slide"
                        title="Pridať snímku"
                        aria-label="Pridať snímku"
                        on:click=add_slide
                    >
                        "+ Snímka"
                    </button>
                </Show>
                <SlideColumnsControl />
            </div>
            <div class="operator__slides-area">
                <Show
                    when=move || {
                        ctx.phone_shell.get() && ctx.selected_presentation.with(|p| p.is_some())
                    }
                    fallback=|| ()
                >
                    <button
                        type="button"
                        class="operator__slides-add-floating"
                        data-role="add-slide"
                        title="Pridať snímku"
                        aria-label="Pridať snímku"
                        on:click=add_slide
                    >
                        "+"
                    </button>
                </Show>
                <SlideSelectionPanel />
                {
                    let choosing_paste_target_for_class = op.choosing_paste_target;
                    view! {
                        <div
                            // #554/#602: single column while ACTIVELY CHOOSING a
                            // paste target so every inter-slide gap is one
                            // unambiguous full-width "paste here" bar. Bound to
                            // `choosing_paste_target`, NOT to "a clipboard
                            // exists" (#602 defect 3) — a completed Copy-paste
                            // deliberately keeps the clipboard non-empty for a
                            // re-paste, which used to leave this grid stuck in
                            // single-column forever.
                            class=move || {
                                if choosing_paste_target_for_class.get() {
                                    "operator__slides operator__slides--clipboard"
                                } else {
                                    "operator__slides"
                                }
                            }
                            data-role="slides"
                            on:wheel=handle_wheel_event
                        on:dragover=move |ev: web_sys::DragEvent| {
                            if op.dragging_slide_id.get_untracked().is_some() {
                                ev.prevent_default();
                            }
                        }
                        // #552/#556 F1/F4: the whole guarded reorder round-trip
                        // (failure badge, slide_edit_seq staleness guard,
                        // order-merge reconciliation, in-flight-typing flush +
                        // focus restore) lives in `slide_reorder::handle_slide_drop`.
                        on:drop=move |ev: web_sys::DragEvent| {
                            handle_slide_drop(ev, ctx, op);
                        }
                    >
                    // #556 F5: the song bubble is now an IN-FLOW, sticky first
                    // child of this same scrolling grid (see the
                    // `.operator__slides-bubble` / `.operator__slides` CSS)
                    // instead of an absolutely-positioned overlay pinned to a
                    // fixed screen position. A fixed overlay only ever
                    // protected whatever slide happened to render at that
                    // exact spot (row 1, at scrollTop=0) — every OTHER row
                    // that later scrolled to that same physical position was
                    // silently covered, stealing its drag handle. Being a
                    // real grid item that reserves its own row means no
                    // slide card is ever laid out underneath it, regardless
                    // of scroll position.
                    {render_song_bubble(ctx, op, true)}
                    {
                    move || {
                    let mode = ctx.mode.get();
                    let pres = ctx.selected_presentation.get();
                    // NOTE: stage_snapshot is NOT read here (no .get()) to prevent
                    // slide save from triggering full re-render. Slide save calls
                    // broadcast_stage_snapshots() on server → LiveEvent::Stage via WS
                    // → stage_snapshot.set(). Each slide card reads stage_snapshot
                    // reactively in its class= closure, which only updates the class
                    // attribute without destroying textarea DOM elements.
                    let line_limit = op.line_limit.get();

                    let Some(presentation) = pres else {
                        return view! { <p class="empty">"Vyber pieseň vľavo."</p> }.into_any();
                    };

                    let song = presentation.id;
                    let raw_slides = presentation.slides;
                    let resolved: Vec<ResolvedSlide> = resolve_sequence(&raw_slides);
                    let is_live = mode == "live";
                    let is_edit = !is_live;
                    // #554/#602: the ONE tracked read in this render closure —
                    // actively CHOOSING a paste target re-renders the list
                    // with "paste here" bars in every gap (deliberate,
                    // infrequent, never racing in-flight typing: shortcuts are
                    // guarded and the panel buttons blur+save first). Bound to
                    // `choosing_paste_target`, not `clipboard.is_some()`, so
                    // the bars disappear the moment a paste completes even
                    // when Copy deliberately keeps the clipboard alive.
                    let clipboard_active = op.choosing_paste_target.get();
                    let order: Vec<SlideId> = raw_slides.iter().map(|slide| slide.id).collect();
                    let slide_count = order.len();

                    let mut prev_effective: Option<String> = None;

                    let cards = raw_slides
                        .into_iter()
                        .zip(resolved)
                        .enumerate()
                        .map(|(i, (raw_slide, resolved_slide))| {
                        let slide = resolved_slide.id;
                        let main_text = resolved_slide.main.value().to_string();
                        let translation_text = resolved_slide.translation.value().to_string();
                        let stage_text = resolved_slide.stage.value().to_string();

                        // The explicit group for this slide (None if inherited).
                        let explicit_group_name = raw_slide
                            .content
                            .group
                            .as_ref()
                            .map(|g| g.name().to_string());

                        // The effective (inherited or explicit) group for display.
                        let effective_group_name = resolved_slide
                            .effective_group
                            .as_ref()
                            .map(|g| g.name().to_string());

                        // Is this slide the first one showing this effective group?
                        let group_is_new = effective_group_name != prev_effective;
                        prev_effective = effective_group_name.clone();
                        let group_inherited =
                            effective_group_name.is_some() && !group_is_new;

                        // Edit-mode group input's OWN value (empty if this
                        // slide doesn't have an explicit group) — the user's
                        // own typed content, tied to the initial DOM render;
                        // it never needs to react to a DIFFERENT slide's
                        // group cascade.
                        let group_edit_value = explicit_group_name.clone().unwrap_or_default();

                        // #556 F2: the header badge text/inherited-flag and
                        // the Group input's placeholder (ghost text showing
                        // what this slide would inherit) DO depend on the
                        // whole presentation's group cascade, which can
                        // change from ANOTHER slide's save without this
                        // per-slide-list render pass re-running at all — the
                        // Group save path is deliberately untracked (see
                        // `slide_save.rs`). Recompute both from a fresh
                        // `resolve_group_display` call inside a small
                        // fine-grained Memo, gated on `groups_version`
                        // (bumped after every save) — the same isolation
                        // trick this file already uses for `stage_snapshot`.
                        let selected_pres_for_group = ctx.selected_presentation;
                        let groups_version = op.groups_version;
                        let group_display = Memo::new(move |_| {
                            let _ = groups_version.get();
                            selected_pres_for_group
                                .read_untracked()
                                .as_ref()
                                .map(|p| resolve_group_display(p, slide))
                                .unwrap_or_default()
                        });

                        // is_active is now computed reactively in the class= closure
                        // using ctx.stage_snapshot.get() directly (see class closure below)
                        let main_warning = field_has_warning(&main_text, line_limit);
                        let translation_warning = field_has_warning(&translation_text, line_limit);
                        // #515: the stage field is free-form speaker/reading
                        // text (it feeds the fullscreen "stage" layout) and
                        // is explicitly EXEMPT from the lyrics per-line
                        // character-limit warning — it may run longer than
                        // a projected lyric line.
                        let stage_warning = false;
                        let any_warning =
                            slide_has_any_warning(&main_text, &translation_text, line_limit);

                        // Format text with HTML for live mode display. The
                        // stage field never gets the overflow highlight
                        // (limit 0 disables it) for the same reason.
                        let main_html = format_multiline(&main_text, line_limit);
                        let translation_html = format_multiline(&translation_text, line_limit);
                        let stage_html = format_multiline(&stage_text, 0);

                        let next_slide = order.get(i + 1).copied();
                        // #850 §6.5: where this card's pointer went down, so a
                        // finger that scrolled is not taken for a tap.
                        let down_at = std::rc::Rc::new(std::cell::Cell::new(None::<(i32, i32)>));
                        let down_at_click = down_at.clone();

                        // #554: per-card selection/cut markers — fine-grained
                        // Memos so checking a box never rebuilds the list.
                        let selected_marker = selected_memo(op, slide);
                        let cut_marker = cut_memo(op, slide);

                        // #554: a "paste here" bar before this card while the
                        // clipboard is active (gap i = before slide i).
                        let insertion_bar =
                            clipboard_active.then(|| render_insertion_bar(ctx, op, i));

                        view! {
                            {insertion_bar}
                            <article
                                class=move || {
                                    let mut c = "operator__slide-card operator__slide-card--worship".to_string();
                                    // Read stage_snapshot reactively HERE (in class closure)
                                    // so it only updates this element's class, not the entire view.
                                    // Compared inside `with`: no clone of the whole snapshot
                                    // per card per stage change (#853).
                                    let is_active = ctx.stage_snapshot.with(|snap| {
                                        snap.as_ref()
                                            .and_then(|s| s.current_slide_id)
                                            == Some(slide)
                                    });
                                    if is_active {
                                        c.push_str(" is-active");
                                    }
                                    // #853: is-focused is derived here too (not poked into
                                    // the DOM), so a stage event rewriting this class can't
                                    // drop it; only this attribute updates on a focus change.
                                    if op.focused_slide_id.get() == Some(slide) {
                                        c.push_str(" is-focused");
                                    }
                                    // Add is-loading class during trigger operation
                                    if op.triggering_slide_id.get() == Some(slide) {
                                        c.push_str(" is-loading");
                                    }
                                    // #554: selection + cut marking.
                                    if selected_marker.get() {
                                        c.push_str(" operator__slide-card--selected");
                                    }
                                    if cut_marker.get() {
                                        c.push_str(" operator__slide-card--cut");
                                    }
                                    c
                                }
                                data-slide-id=slide.to_string()
                                data-slide-index=i
                                data-group-inherited=if group_inherited { "true" } else { "false" }
                                on:click={
                                    move |ev: web_sys::MouseEvent| {
                                        // Skip if click target is an interactive element
                                        if let Some(target) = ev.target() {
                                            if let Ok(el) = target.dyn_into::<web_sys::Element>() {
                                                let tag = el.tag_name().to_lowercase();
                                                if is_interactive_tag(&tag) {
                                                    return;
                                                }
                                                if el.get_attribute("data-action").is_some() {
                                                    return;
                                                }
                                            }
                                        }

                                        // CRITICAL #4 fix: Always update focused_slide_id (both modes)
                                        focused(op, slide);

                                        // A finger that moved more than 10 px scrolled (#850).
                                        let moved = down_at_click.take().is_some_and(|from| {
                                            moved_past_tap(from, (ev.client_x(), ev.client_y()))
                                        });
                                        // Only trigger in live mode
                                        if is_live && !moved {
                                            // CRITICAL #3: Skip-click-trigger debounce check
                                            if let Some((skip_id, expires)) = op.skip_click_trigger.get_untracked() {
                                                if skip_id == slide && js_sys::Date::now() < expires {
                                                    return;
                                                }
                                            }
                                            trigger_slide(song, slide, next_slide);
                                        }
                                    }
                                }
                                on:pointerdown={
                                    move |ev: web_sys::PointerEvent| {
                                        // Skip if not left click
                                        if ev.button() != 0 { return; }
                                        // Skip interactive elements
                                        if let Some(target) = ev.target() {
                                            if let Ok(el) = target.dyn_into::<web_sys::Element>() {
                                                let tag = el.tag_name().to_lowercase();
                                                if is_interactive_tag(&tag) {
                                                    return;
                                                }
                                            }
                                        }

                                        down_at.set(Some((ev.client_x(), ev.client_y())));
                                        // Only a mouse triggers on press; touch and pen wait
                                        // for the click, which a scroll never produces (#850).
                                        if is_live && ev.pointer_type() == "mouse" {
                                            let now = js_sys::Date::now();
                                            op.skip_click_trigger.set(Some((slide, now + 250.0)));
                                            trigger_slide(song, slide, next_slide);
                                        }
                                    }
                                }
                            >
                                <header class="operator__slide-header">
                                    <div class="operator__slide-header-left">
                                        // #554: multi-select checkbox (edit mode only)
                                        {is_edit.then(|| render_select_checkbox(ctx, op, slide, i))}
                                        // BLOCKER #5: Drag handle for reordering
                                        {is_edit.then(|| {
                                            view! {
                                                <button
                                                    type="button"
                                                    class="operator__slide-handle"
                                                    data-role="slide-drag-handle"
                                                    draggable="true"
                                                    tabindex="-1"
                                                    aria-label="Presunúť snímku"
                                                    on:dragstart=move |ev: web_sys::DragEvent| {
                                                        if let Some(dt) = ev.data_transfer() {
                                                            let _ = dt.set_data("application/x-slide-id", &slide.to_string());
                                                            dt.set_effect_allowed("move");
                                                        }
                                                        op.dragging_slide_id.set(Some(slide));
                                                    }
                                                    on:dragend=move |_| {
                                                        op.dragging_slide_id.set(None);
                                                    }
                                                >
                                                    "\u{2195}"
                                                </button>
                                            }
                                        })}
                                        <span class="operator__slide-index">
                                            {i + 1}
                                            {any_warning.then(|| view! {
                                                <sup>"!"</sup>
                                            })}
                                        </span>
                                    </div>
                                    {
                                        // #556 F2: reactive — see `group_display` above.
                                        // `<Show>`'s fallback renders nothing at all
                                        // (same as the old `Option::map` returning
                                        // `None`), preserving "no badge for a slide
                                        // with no group" exactly.
                                        view! {
                                            <Show when=move || group_display.get().badge_text.is_some() fallback=|| ()>
                                                {move || {
                                                    let display = group_display.get();
                                                    let g = display.badge_text.unwrap_or_default();
                                                    let color_style = group_colors.get()
                                                        .get(&g)
                                                        .map(|c| group_pill_style(c))
                                                        .unwrap_or_default();
                                                    let class = if display.badge_inherited {
                                                        "operator__slide-group operator__slide-group--inherited"
                                                    } else {
                                                        "operator__slide-group"
                                                    };
                                                    view! {
                                                        <span class=class style=color_style data-role="slide-group">{g}</span>
                                                    }
                                                }}
                                            </Show>
                                        }
                                    }
                                    // #875 mockup v3: "… · NA STENE" in the caption of
                                    // the slide on the wall; shown by the card's
                                    // `is-active` class (CSS), so a stage change
                                    // re-renders nothing here.
                                    <span class="operator__slide-live-tag" data-role="slide-live-tag">
                                        "NA STENE"
                                    </span>
                                    // #515: per-slide stage-layout marker —
                                    // selector in edit mode, badge in live mode.
                                    <crate::components::slide_stage_layout_picker::SlideStageLayoutControl
                                        pres_id=song
                                        slide_id=slide
                                        is_edit=is_edit
                                        markers=slide_stage_markers
                                    />
                                    {
                                        // Memo: derives this slide's status from the shared map.
                                        // The body runs whenever any slide saves, but the Memo
                                        // only NOTIFIES subscribers when THIS slide's value
                                        // changes — so `<Show>` and its render closure only
                                        // re-evaluate when our own status changes.
                                        let save_status = op.save_status;
                                        let badge_status = Memo::new(move |_| {
                                            save_status.with(|notes| notes.get(&slide).map(|(status, _)| *status))
                                        });
                                        view! {
                                            <Show when=move || badge_status.get().is_some()>
                                                {move || {
                                                    let Some(status) = badge_status.get() else {
                                                        return view! { <span></span> }.into_any();
                                                    };
                                                    match status {
                                                        SaveStatus::Saving => view! {
                                                            <span
                                                                class="operator__slide-save-indicator"
                                                                data-role="slide-save-indicator"
                                                                data-status="saving"
                                                            >"Ukladám…"</span>
                                                        }.into_any(),
                                                        SaveStatus::Saved => view! {
                                                            <span
                                                                class="operator__slide-save-indicator"
                                                                data-role="slide-save-indicator"
                                                                data-status="saved"
                                                            >"Uložené ✓"</span>
                                                        }.into_any(),
                                                        SaveStatus::Failed => view! {
                                                            <span
                                                                class="operator__slide-save-indicator"
                                                                data-role="slide-save-indicator"
                                                                data-status="failed"
                                                            >"Uloženie zlyhalo"</span>
                                                        }.into_any(),
                                                    }
                                                }}
                                            </Show>
                                        }
                                    }
                                    {is_edit.then(|| view! {
                                        <div class="operator__slide-controls">
                                            <button type="button" data-action="duplicate"
                                                on:click=move |_| {
                                                    change(ctx, op, song, call(DuplicateSlide, (song, slide), ()));
                                                }
                                            >"Duplikovať"</button>
                                            <button type="button" data-action="delete"
                                                on:click=move |_| {
                                                    let question = format!("Zmazať snímku {}?", i + 1);
                                                    let window = crate::utils::window::window();
                                                    if window.confirm_with_message(&question).unwrap_or(false) {
                                                        change(ctx, op, song, call(DeleteSlide, (song, slide), ()));
                                                    }
                                                }
                                            >"Zmazať"</button>
                                        </div>
                                    })}
                                </header>
                                <section class="operator__slide-bodies">
                                    {if is_live {
                                        view! {
                                            <div
                                                class="operator__slide-text operator__slide-text--main"
                                                data-field-display="main"
                                                data-warning=if main_warning { "true" } else { "false" }
                                                inner_html=main_html
                                            >
                                            </div>
                                            {(!translation_text.is_empty()).then(|| view! {
                                                <div
                                                    class="operator__slide-text operator__slide-text--translation"
                                                    data-field-display="translation"
                                                    data-warning=if translation_warning { "true" } else { "false" }
                                                    inner_html=translation_html
                                                >
                                                </div>
                                            })}
                                            {(!stage_text.is_empty()).then(|| view! {
                                                <div
                                                    class="operator__slide-text operator__slide-text--stage"
                                                    data-field-display="stage"
                                                    data-warning=if stage_warning { "true" } else { "false" }
                                                    inner_html=stage_html
                                                >
                                                </div>
                                            })}
                                            <div class="operator__slide-warning" data-role="slide-warning"
                                                data-visible=move || if any_warning { "true" } else { "false" }
                                            >
                                                {format!("Riadok má viac ako {line_limit} znakov")}
                                            </div>
                                        }.into_any()
                                    } else {
                                        // Create reactive warning signals for real-time updates
                                        let main_warn_sig = RwSignal::new(main_warning);
                                        let trans_warn_sig = RwSignal::new(translation_warning);
                                        let stage_warn_sig = RwSignal::new(stage_warning);
                                        let any_warn_sig = RwSignal::new(any_warning);

                                        view! {
                                            <div
                                                class="operator__slide-text operator__slide-text--main"
                                                data-field-display="main"
                                                data-warning=move || if main_warn_sig.get() { "true" } else { "false" }
                                                inner_html=main_html.clone()
                                            >
                                            </div>
                                            {(!translation_text.is_empty()).then(|| view! {
                                                <div
                                                    class="operator__slide-text operator__slide-text--translation"
                                                    data-field-display="translation"
                                                    data-warning=move || if trans_warn_sig.get() { "true" } else { "false" }
                                                    inner_html=translation_html.clone()
                                                >
                                                </div>
                                            })}
                                            {(!stage_text.is_empty()).then(|| view! {
                                                <div
                                                    class="operator__slide-text operator__slide-text--stage"
                                                    data-field-display="stage"
                                                    data-warning=move || if stage_warn_sig.get() { "true" } else { "false" }
                                                    inner_html=stage_html.clone()
                                                >
                                                </div>
                                            })}
                                            <div class="operator__slide-warning" data-role="slide-warning"
                                                data-visible=move || if any_warn_sig.get() { "true" } else { "false" }
                                            >
                                                {format!("Riadok má viac ako {line_limit} znakov")}
                                            </div>
                                            <div class="operator__slide-editor">
                                                <label>
                                                    <span>"Hlavný text"</span>
                                                    <textarea
                                                        data-field="main"
                                                        rows="2"
                                                        prop:value=main_text.clone()
                                                        on:input=move |ev| {
                                                                // CRITICAL #2: Real-time warning update
                                                                let val = event_target_value(&ev);
                                                                main_warn_sig.set(field_has_warning(&val, line_limit));
                                                                let t = trans_warn_sig.get_untracked();
                                                                let s = stage_warn_sig.get_untracked();
                                                                any_warn_sig.set(main_warn_sig.get_untracked() || t || s);
                                                            }
                                                        on:blur=move |_| save_fields(ctx, op, song, slide)
                                                        on:focus=move |_| focused(op, slide)
                                                    />
                                                </label>
                                                <label>
                                                    <span>"Preklad"</span>
                                                    <textarea
                                                        data-field="translation"
                                                        rows="2"
                                                        prop:value=translation_text.clone()
                                                        on:input=move |ev| {
                                                                let val = event_target_value(&ev);
                                                                trans_warn_sig.set(field_has_warning(&val, line_limit));
                                                                let m = main_warn_sig.get_untracked();
                                                                let s = stage_warn_sig.get_untracked();
                                                                any_warn_sig.set(m || trans_warn_sig.get_untracked() || s);
                                                            }
                                                        on:blur=move |_| save_fields(ctx, op, song, slide)
                                                        on:focus=move |_| focused(op, slide)
                                                    />
                                                </label>
                                                <label>
                                                    <span>"Pódium"</span>
                                                    <textarea
                                                        data-field="stage"
                                                        rows="2"
                                                        prop:value=stage_text.clone()
                                                        on:input=move |_ev| {
                                                                // #515: stage text is free-form — it never
                                                                // contributes a line-limit warning, so
                                                                // stage_warn_sig stays at its initial `false`.
                                                                let m = main_warn_sig.get_untracked();
                                                                let t = trans_warn_sig.get_untracked();
                                                                any_warn_sig.set(m || t);
                                                            }
                                                        on:blur=move |_| save_fields(ctx, op, song, slide)
                                                        on:focus=move |_| focused(op, slide)
                                                    />
                                                </label>
                                                <label>
                                                    <span>"Skupina"</span>
                                                    <input
                                                        type="text"
                                                        data-field="group"
                                                        prop:value=group_edit_value.clone()
                                                        // CRITICAL #8 fix: Show inherited group as placeholder.
                                                        // #556 F2: reactive — see `group_display` above, so an
                                                        // earlier slide's group save updates this placeholder
                                                        // live instead of only after a reload.
                                                        placeholder=move || group_display.get().edit_placeholder
                                                        on:blur=move |_| save_fields(ctx, op, song, slide)
                                                        on:focus=move |_| focused(op, slide)
                                                    />
                                                </label>
                                            </div>
                                        }.into_any()
                                    }}
                                </section>
                            </article>
                        }
                    }).collect_view();

                    // #554: the trailing gap (after the last slide).
                    let trailing_bar = clipboard_active
                        .then(|| render_insertion_bar(ctx, op, slide_count));
                    view! {
                        {cards}
                        {trailing_bar}
                    }
                    .into_any()
                    }}
                    </div>
                    }
                }
            </div>
        </section>
    }
}

/// The slide the operator works with, also after the page is loaded again.
fn focused(op: OperatorState, slide: SlideId) {
    op.focused_slide_id.set(Some(slide));
    crate::state::session::set("focusedSlideId", &slide.to_string());
}

/// Sends a change of the slides; the operator is told when it was refused.
fn change(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    sent: impl std::future::Future<Output = Result<Vec<Slide>, ApiError>> + 'static,
) {
    leptos::task::spawn_local(async move {
        if let Err(err) = change_slides(ctx, op, song, sent).await {
            ctx.show_toast(&format!("Snímky sa nezmenili: {err}"), "error");
        }
    });
}
