//! A slide of the open song. In Naživo a tap puts it on the wall, in Úprava its
//! texts are fields and it can be moved, copied and deleted.

use std::cell::Cell;
use std::rc::Rc;

use leptos::prelude::*;
use presenter_api::library::slides::{DeleteSlide, DuplicateSlide};
use presenter_core::{PresentationId, Slide, SlideId};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::state::operator::{OperatorState, SaveStatus};
use crate::state::show_slide::show_slide;
use crate::state::slide_fields::{save_fields, typing};
use crate::state::slide_saves::SlideAt;
use crate::utils::dom_attr::bool_attr;

use super::icon::{icon, BIN, HANDLE, LONG, TWO};
use super::slide_list::SongView;
use super::slide_list_utils::{field_has_warning, format_multiline, longest_line, moved_past_tap};
use super::slide_selection::{cut_memo, render_select_checkbox, selected_memo};
use super::slide_stage_layout_picker::SlideStageLayoutControl;

/// A mouse shows the slide as it is pressed; the click of the same press comes
/// within this and shows nothing more.
const CLICK_AFTER_PRESS_MS: f64 = 250.0;

#[component]
pub(super) fn SlideCard(
    song: SongView,
    /// The song the slide is of.
    at: PresentationId,
    slide: Slide,
    index: usize,
    is_edit: bool,
    line_limit: u32,
) -> impl IntoView {
    let SongView { ctx, op, .. } = song;
    let id = slide.id;
    let group = Memo::new(move |_| {
        song.groups
            .with(|groups| groups.get(&id).cloned().unwrap_or_default())
    });
    let is_live = move || song.on_stage.get() == Some(id);
    let is_picked = selected_memo(op, id);
    let is_cut = cut_memo(op, id);

    let show = move || {
        op.triggering_slide_id.set(Some(id));
        let shown = show_slide(ctx, at, id);
        leptos::task::spawn_local(async move {
            shown.await;
            op.triggering_slide_id.set(None);
        });
    };
    // Where the pointer went down, so a finger that scrolled is no tap (#850).
    let down_at = Rc::new(Cell::new(None::<(i32, i32)>));
    let on_press = {
        let down_at = down_at.clone();
        move |ev: web_sys::PointerEvent| {
            if ev.button() != 0 || is_on_control(&ev) {
                return;
            }
            down_at.set(Some((ev.client_x(), ev.client_y())));
            // Touch and pen wait for the click, which a scroll never makes.
            if !is_edit && ev.pointer_type() == "mouse" {
                let until = js_sys::Date::now() + CLICK_AFTER_PRESS_MS;
                op.skip_click_trigger.set(Some((id, until)));
                show();
            }
        }
    };
    let on_click = move |ev: web_sys::MouseEvent| {
        if is_on_control(&ev) {
            return;
        }
        focused(op, id);
        let to = (ev.client_x(), ev.client_y());
        let was_scrolled = down_at.take().is_some_and(|from| moved_past_tap(from, to));
        let was_shown = op
            .skip_click_trigger
            .get_untracked()
            .is_some_and(|(shown, until)| shown == id && js_sys::Date::now() < until);
        if !is_edit && !was_scrolled && !was_shown {
            show();
        }
    };

    let [main, translation, stage] = [
        &slide.content.main,
        &slide.content.translation,
        &slide.content.stage,
    ]
    .map(|text| text.value().to_string());
    // The text for the stage is read by the speaker: any length is right (#515).
    let longest = [
        RwSignal::new(longest_line(&main)),
        RwSignal::new(longest_line(&translation)),
    ];
    let face = if is_edit {
        let group = slide.content.group.as_ref();
        let own_group = group.map(|group| group.name().to_string());
        let fields = Fields {
            song,
            at: SlideAt {
                song: at,
                slide: id,
            },
            line_limit,
        };
        view! {
            <div class="slide-face" on:input=move |_| typing(ctx, op, at, id)>
                {fields.text("main", "Hlavný text", main, Some(longest[0]))}
                {fields.text("translation", "Preklad", translation, Some(longest[1]))}
                {fields.text("stage", "Pódium", stage, None)}
            </div>
            <footer class="slide-foot">
                <span class="slide-number" data-role="slide-number">{index + 1}</span>
                {fields.group(own_group, move || group_placeholder(song, id))}
                {long_line(longest, line_limit)}
                {live_tag()}
            </footer>
        }
        .into_any()
    } else {
        view! {
            <div class="slide-face">
                {shown("main", main, line_limit)}
                {shown("translation", translation, line_limit)}
                {shown("stage", stage, 0)}
            </div>
            <footer class="slide-foot">
                <span class="slide-number" data-role="slide-number">{index + 1}</span>
                <Show when=move || group.with(|group| group.badge_text.is_some())>
                    <span class="slide-part" data-role="slide-group">
                        {move || group.get().badge_text}
                    </span>
                </Show>
                <SlideStageLayoutControl pres_id=at slide_id=id is_edit=false markers=song.markers />
                {long_line(longest, line_limit)}
                {live_tag()}
            </footer>
        }
        .into_any()
    };

    view! {
        <article
            class="slide"
            class:is-active=is_live
            class:is-focused=move || op.focused_slide_id.get() == Some(id)
            class:is-loading=move || op.triggering_slide_id.get() == Some(id)
            class:is-picked=move || is_picked.get()
            class:is-cut=move || is_cut.get()
            class:is-edited=is_edit
            style=move || song.style_of(group.get().badge_text.as_deref())
            data-slide-id=id.to_string()
            data-slide-index=index
            data-group-inherited=move || bool_attr(group.with(|group| group.badge_inherited))
            on:click=on_click
            on:pointerdown=on_press
        >
            {is_edit.then(|| tools(song, at, id, index))}
            {face}
        </article>
    }
}

/// The slide the operator works with, also after the page is loaded again.
fn focused(op: OperatorState, slide: SlideId) {
    op.focused_slide_id.set(Some(slide));
    crate::state::session::set("focusedSlideId", &slide.to_string());
}

/// The press or click is on a button or a field of the card, not on the slide.
fn is_on_control(ev: &web_sys::MouseEvent) -> bool {
    let target = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    target.is_some_and(|target| {
        let control = target.closest("button, input, textarea, select, [data-action]");
        control.ok().flatten().is_some()
    })
}

/// A text as the wall shows it; an empty one takes no place.
fn shown(field: &'static str, text: String, line_limit: u32) -> impl IntoView {
    (!text.is_empty() || field == "main").then(|| {
        view! {
            <p
                class=format!("slide-{field}")
                data-field-display=field
                data-warning=bool_attr(field_has_warning(&text, line_limit))
                inner_html=format_multiline(&text, line_limit)
            ></p>
        }
    })
}

/// Shown by the card's `is-active`, so a move of the stage builds nothing here.
fn live_tag() -> impl IntoView {
    view! { <span class="slide-live" data-role="slide-live-tag">"Na stene"</span> }
}

/// How many characters the longest line has, when that is too many for the wall.
fn long_line(longest: [RwSignal<usize>; 2], line_limit: u32) -> impl IntoView {
    let length = move || longest[0].get().max(longest[1].get());
    let is_long = move || line_limit > 0 && length() > line_limit as usize;
    view! {
        <span
            class="slide-long"
            data-role="slide-warning"
            data-visible=move || bool_attr(is_long())
            title=format!("Riadok má viac ako {line_limit} znakov")
        >
            {icon(LONG)}
            {length}
        </span>
    }
}

/// The name of the part a slide without its own belongs to.
fn group_placeholder(song: SongView, slide: SlideId) -> String {
    let inherited = song.groups.with(|groups| {
        let group = groups.get(&slide);
        group
            .map(|group| group.edit_placeholder.clone())
            .unwrap_or_default()
    });
    if inherited.is_empty() {
        "Časť piesne".to_string()
    } else {
        inherited
    }
}

/// As many rows as lines, where a field does not grow by itself
/// (`field-sizing`).
fn rows_of(text: &str) -> u32 {
    text.split('\n').count() as u32
}

/// The fields of the slide's texts.
#[derive(Clone, Copy)]
struct Fields {
    song: SongView,
    at: SlideAt,
    line_limit: u32,
}

impl Fields {
    fn text(
        self,
        field: &'static str,
        label: &'static str,
        text: String,
        longest: Option<RwSignal<usize>>,
    ) -> impl IntoView {
        let Self {
            song: SongView { ctx, op, .. },
            at,
            line_limit,
        } = self;
        let is_long = move || {
            line_limit > 0 && longest.is_some_and(|longest| longest.get() > line_limit as usize)
        };
        let rows = rows_of(&text);
        view! {
            <textarea
                class=format!("slide-{field}")
                data-field=field
                data-warning=move || bool_attr(is_long())
                aria-label=label
                placeholder=label
                rows=rows
                prop:value=text
                on:input=move |ev| {
                    let text = event_target_value(&ev);
                    event_target::<web_sys::HtmlTextAreaElement>(&ev).set_rows(rows_of(&text));
                    if let Some(longest) = longest {
                        longest.set(longest_line(&text));
                    }
                }
                on:blur=move |ev| save_fields(ctx, op, at, &ev)
                on:focus=move |_| focused(op, at.slide)
            />
        }
    }

    fn group(
        self,
        own: Option<String>,
        inherited: impl Fn() -> String + Send + Sync + 'static,
    ) -> impl IntoView {
        let Self {
            song: SongView { ctx, op, .. },
            at,
            ..
        } = self;
        view! {
            <input
                type="text"
                class="slide-part"
                data-field="group"
                aria-label="Časť piesne"
                title="Časť piesne"
                prop:value=own.unwrap_or_default()
                placeholder=inherited
                on:input=move |_| typing(ctx, op, at.song, at.slide)
                on:blur=move |ev| save_fields(ctx, op, at, &ev)
                on:focus=move |_| focused(op, at.slide)
            />
        }
    }
}

/// What can be done with a slide in Úprava.
fn tools(song: SongView, at: PresentationId, id: SlideId, index: usize) -> impl IntoView {
    let SongView { ctx, op, .. } = song;
    let on_drag = move |ev: web_sys::DragEvent| {
        if let Some(data) = ev.data_transfer() {
            let _ = data.set_data("application/x-slide-id", &id.to_string());
            data.set_effect_allowed("move");
        }
        op.dragging_slide_id.set(Some(id));
    };
    let on_delete = move |_| {
        let question = format!("Zmazať slajd {}?", index + 1);
        let window = crate::utils::window::window();
        if window.confirm_with_message(&question).unwrap_or(false) {
            song.change(at, call(DeleteSlide, (at, id), ()));
        }
    };
    view! {
        <header class="slide-tools">
            {render_select_checkbox(ctx, op, id, index)}
            <button
                type="button"
                class="slide-handle"
                data-role="slide-drag-handle"
                draggable="true"
                tabindex="-1"
                aria-label="Presunúť slajd"
                title="Presunúť slajd"
                on:dragstart=on_drag
                on:dragend=move |_| op.dragging_slide_id.set(None)
            >
                {icon(HANDLE)}
            </button>
            <SlideStageLayoutControl pres_id=at slide_id=id is_edit=true markers=song.markers />
            {save_note(op, id)}
            <span class="slide-tools-end">
                <button
                    type="button"
                    class="ws-button ws-quiet ws-icon"
                    data-action="duplicate"
                    aria-label="Duplikovať slajd"
                    title="Duplikovať slajd"
                    on:click=move |_| song.change(at, call(DuplicateSlide, (at, id), ()))
                >
                    {icon(TWO)}
                </button>
                <button
                    type="button"
                    class="ws-button ws-quiet ws-icon"
                    data-action="delete"
                    aria-label="Zmazať slajd"
                    title="Zmazať slajd"
                    on:click=on_delete
                >
                    {icon(BIN)}
                </button>
            </span>
        </header>
    }
}

/// What became of the text just written (#313).
fn save_note(op: OperatorState, slide: SlideId) -> impl IntoView {
    let status = Memo::new(move |_| {
        op.save_status
            .with(|notes| notes.get(&slide).map(|(status, _)| *status))
    });
    move || {
        let (name, words) = match status.get()? {
            SaveStatus::Saving => ("saving", "Ukladám…"),
            SaveStatus::Saved => ("saved", "Uložené ✓"),
            SaveStatus::Failed => ("failed", "Uloženie zlyhalo"),
        };
        Some(view! {
            <span class="slide-saved" data-role="slide-save-indicator" data-status=name>{words}</span>
        })
    }
}
