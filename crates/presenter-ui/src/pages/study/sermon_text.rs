//! "Upraviť": the whole sermon as ONE text (#1150, owner 27.12.2026: verses
//! "editovatelne samostatne" was a fail). A plain text field lies over a copy of
//! its text; the copy gives it its height and its colours, the field the caret,
//! the selection and the system's own undo. Both break their lines alike, so
//! what is read is what is written.

use leptos::html::Textarea;
use leptos::prelude::*;
use presenter_core::bible::running_text::pieces;
use presenter_core::bible::sermon::{rows, Row};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::HtmlTextAreaElement;

use super::sermon_state::{save_now, Editor};
use crate::components::icon::{self, icon};
use crate::state::sermon_edit::{caret_in, empty_slide_at};

/// iOS 12 and older put 3 px beside the text of every field, which no style
/// takes away. They are the ones without pointer events.
fn is_old_safari() -> bool {
    !js_sys::Reflect::has(&crate::utils::window::window(), &"PointerEvent".into()).unwrap_or(true)
}

/// Text typed by the page as if by the preacher: Ctrl+Z takes it back.
fn insert(e: Editor, field: &HtmlTextAreaElement, at: usize, text: &str) {
    let at = u32::try_from(at).unwrap_or(u32::MAX);
    let _ = field.focus();
    let _ = field.set_selection_range(at, at);
    let document = crate::utils::window::document().unchecked_into::<web_sys::HtmlDocument>();
    let typed = document.exec_command_with_show_ui_and_value("insertText", false, text);
    if typed != Ok(true) {
        let _ = field.set_range_text_with_start_and_end(text, at, at);
        e.write(field.value());
    }
}

#[component]
pub(super) fn WritingBar(e: Editor, field: NodeRef<Textarea>) -> impl IntoView {
    let add = move |_| {
        if let Some(field) = field.get_untracked() {
            let caret = field.selection_end().ok().flatten().unwrap_or(0);
            let (at, text) = empty_slide_at(&field.value(), caret as usize);
            insert(e, &field, at, &text);
        }
    };
    view! {
        <div class="sermon-tip">
            <p class="sermon-tip__text" data-role="sermon-edit-hint">
                <b>"Prázdny riadok"</b> " = ďalší slajd. " <b>"Dva prázdne riadky"</b>
                " = prázdny slajd medzi témami. Veľké písmená: " <code>"#slovo#"</code> "."
            </p>
            <button
                type="button"
                class="ws-button"
                data-role="sermon-empty-slide"
                // The field keeps the caret and the phone its keyboard.
                on:mousedown=move |ev| ev.prevent_default()
                on:click=add
            >
                {icon(icon::PLUS)}
                <span>"Prázdny slajd"</span>
            </button>
        </div>
    }
}

fn row_kind(row: Row) -> &'static str {
    match row {
        Row::Place => "place",
        Row::OwnText => "own",
        Row::Text { .. } => "text",
        Row::Cut => "cut",
        Row::EmptySlide => "empty",
        Row::Blank => "blank",
    }
}

fn copy_row(line: &str, row: Row, place: Option<usize>) -> impl IntoView {
    let number = match row {
        Row::Text { number } => number,
        _ => 0,
    };
    let (number, words) = line.split_at(number);
    let number = (!number.is_empty()).then(|| {
        view! { <span class="sermon-text__number">{number.to_string()}</span> }
    });
    // Every letter of the field is here too, so also the hashtags.
    let words = pieces(words)
        .into_iter()
        .map(|piece| {
            if piece.marked {
                let text = format!("#{}#", piece.text);
                view! { <span class="sermon-text__caps">{text}</span> }.into_any()
            } else {
                piece.text.to_string().into_any()
            }
        })
        .collect_view();
    view! {
        <div class="sermon-text__row" data-row=row_kind(row) data-place=place>
            {number}
            {words}
        </div>
    }
}

#[component]
pub(super) fn SermonText(e: Editor, field: NodeRef<Textarea>) -> impl IntoView {
    let copy = move || {
        e.text.with(|text| {
            let mut places = 0..;
            text.split('\n')
                .zip(rows(text))
                .map(|(line, row)| {
                    let place = (row == Row::Place).then(|| places.next()).flatten();
                    copy_row(line, row, place)
                })
                .collect_view()
        })
    };
    // Another device's words: the caret stays with the text around it.
    Effect::new(move |_| {
        let Some(field) = field.get() else {
            return;
        };
        let now = e.text.get();
        let held = field.value();
        if held == now {
            return;
        }
        let caret = |at: Result<Option<u32>, JsValue>| {
            let at = at.ok().flatten().unwrap_or(0) as usize;
            u32::try_from(caret_in(&held, &now, at)).unwrap_or(u32::MAX)
        };
        let (from, to) = (caret(field.selection_start()), caret(field.selection_end()));
        field.set_value(&now);
        let focused = crate::utils::window::document().active_element();
        if focused.is_some_and(|focused| focused == **field) {
            let _ = field.set_selection_range(from, to);
        }
    });
    view! {
        <div class="sermon-text" data-old-safari=is_old_safari().then_some("true")>
            <div class="sermon-text__copy" data-role="sermon-text-copy" aria-hidden="true">{copy}</div>
            <textarea
                class="sermon-text__field"
                data-role="sermon-text-edit"
                node_ref=field
                rows="1"
                aria-label="Text celej kázne"
                placeholder="Sem píš text kázne"
                spellcheck="false"
                autocapitalize="off"
                autocomplete="off"
                on:input=move |ev| e.write(event_target_value(&ev))
                on:blur=move |_| save_now(e)
            ></textarea>
        </div>
    }
}
