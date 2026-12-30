//! The text of one saved place, to read and to edit: the same in a bookmark
//! folder (#1110) and in a sermon (#1111, owner 24.12.2026: one edit mode, to
//! be told from reading at first sight by the background of the text).
//!
//! The edit mode is plain text (owner 23.12.2026: "cely vers bol editovatelny a
//! ja som si odmazal co mi nevyhovuje, prepisal slovo"): a place has ONE text,
//! all its verses together, never a field per verse. The arrows go from one
//! text to the next. The marks of the text are
//! `presenter_core::bible::running_text`'s.
//!
//! The field grows with its text by CSS alone: a hidden copy of the text shares
//! its grid cell, so nothing is measured and the page never jumps.

use crate::components::icon::{self, icon};
use leptos::prelude::*;
use presenter_core::bible::running_text::Side;
use presenter_core::bible::running_text::{blocks, TextLine};
use wasm_bindgen::JsCast;
use web_sys::HtmlTextAreaElement;

/// The text as it reads: capitals made, the verse numbers small, a gap where
/// the reader left an empty line. All inline, so the folding counts its lines.
pub(super) fn shown_text(text: &str, verses: (u16, u16)) -> impl IntoView {
    let line = |line: TextLine| {
        let number = line.number.map(|number| view! { <sup>{number}</sup> });
        view! { {number} {line.text} " " }
    };
    blocks(text, verses)
        .into_iter()
        .enumerate()
        .map(|(at, block)| {
            let gap = (at > 0).then(|| {
                view! {
                    <br />
                    <span class="saved-place__gap"></span>
                    <br />
                }
            });
            view! { {gap} {block.into_iter().map(line).collect_view()} }
        })
        .collect_view()
}

/// How the text is written, over the places.
#[component]
pub(super) fn EditHint(role: &'static str) -> impl IntoView {
    view! {
        <p class="study-bookmarks__tip" data-role=role>
            "Píš priamo do textu. " <b>"Prázdny riadok"</b>
            " = nový slajd na stene. Veľké písmená: " <code>"#slovo#"</code> "."
        </p>
    }
}

/// The next text of the same page down from the end of one, the text above
/// from its start.
fn walk(ev: &web_sys::KeyboardEvent, role: &str) {
    let down = match ev.key().as_str() {
        "ArrowDown" => true,
        "ArrowUp" => false,
        _ => return,
    };
    let Some(field) = ev
        .target()
        .and_then(|target| target.dyn_into::<HtmlTextAreaElement>().ok())
    else {
        return;
    };
    let length = field.value().encode_utf16().count() as u32;
    let at = |place: Result<Option<u32>, _>| place.ok().flatten();
    let edge = if down {
        at(field.selection_start()) == Some(length)
    } else {
        at(field.selection_end()) == Some(0)
    };
    if !edge || ev.shift_key() {
        return;
    }
    let Ok(fields) =
        crate::utils::window::document().query_selector_all(&format!("[data-role=\"{role}\"]"))
    else {
        return;
    };
    let all: Vec<HtmlTextAreaElement> = (0..fields.length())
        .filter_map(|index| fields.item(index)?.dyn_into().ok())
        .collect();
    let Some(held) = all.iter().position(|other| *other == field) else {
        return;
    };
    let next = if down {
        Some(held + 1)
    } else {
        held.checked_sub(1)
    };
    if let Some(next) = next.and_then(|index| all.get(index)) {
        ev.prevent_default();
        let _ = next.focus();
        let caret = if down {
            0
        } else {
            next.value().encode_utf16().count() as u32
        };
        let _ = next.set_selection_range(caret, caret);
    }
}

/// The usage roles of one page's edit mode: every control has its own.
#[derive(Clone, Copy)]
pub(super) struct EditRoles {
    pub(super) field: &'static str,
    pub(super) original: &'static str,
    pub(super) delete: &'static str,
    pub(super) before: &'static str,
    pub(super) after: &'static str,
}

/// What the reader did to the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PlaceEdit {
    Typed(String),
    /// "Pôvodný": the Bible's text again.
    Original,
    Delete,
    Grow(Side),
}

/// One place in the edit mode. Every signal may be gone before a reader it woke
/// runs (a row deleted or left), so all of them are read by `try_*`.
#[derive(Clone, Copy)]
pub(super) struct EditedPlace {
    pub(super) label: Memo<String>,
    pub(super) tag: Memo<String>,
    /// The reader's text, else the Bible's.
    pub(super) text: Memo<String>,
    pub(super) rewritten: Memo<bool>,
    /// The verses it may grow by.
    pub(super) around: Memo<(Option<u16>, Option<u16>)>,
    /// A write of this place on its way: the text waits for it.
    pub(super) busy: RwSignal<bool>,
}

#[component]
pub(super) fn EditPlace(
    roles: EditRoles,
    place: EditedPlace,
    act: Callback<PlaceEdit>,
    /// The field was left: what is typed goes out now. The PAGE's own function:
    /// Chrome fires `blur` also as the field goes away with its view, when
    /// nothing of the row (`act` too) may be touched any more.
    left: impl Fn() + Copy + 'static,
    /// More of the page's own actions, after "+ verš".
    #[prop(optional, into)]
    more: Option<ViewFn>,
) -> impl IntoView {
    let off = move || place.busy.try_get().unwrap_or(true);
    let label = move || place.label.try_get().unwrap_or_default();
    // Everything deleted, the next words still to come: the field stays empty
    // until it is left (a place without a text of its own shows the Bible's).
    let blank = RwSignal::new(None::<String>);
    let text = Memo::new(move |_| {
        blank
            .get()
            .unwrap_or_else(|| place.text.try_get().unwrap_or_default())
    });
    let on_input = move |ev| {
        let typed = event_target_value(&ev);
        blank.set(typed.trim().is_empty().then(|| typed.clone()));
        act.run(PlaceEdit::Typed(typed));
    };
    let grow = move |verse: Option<u16>, side: Side| {
        let (role, name) = match side {
            Side::Before => (roles.before, "pred"),
            Side::After => (roles.after, "za"),
        };
        verse.map(|verse| {
            view! {
                <button
                    type="button"
                    class="ws-button ws-quiet study-link"
                    data-role=role
                    disabled=off
                    on:click=move |_| {
                        blank.set(None);
                        act.run(PlaceEdit::Grow(side));
                    }
                >
                    {format!("+ verš {verse} {name}")}
                </button>
            }
        })
    };
    view! {
        <div class="saved-place__head">
            <span class="saved-place__place">
                <span class="saved-place__label">{label}</span>
                <span class="saved-place__tag">{move || place.tag.try_get()}</span>
            </span>
            {move || {
                place
                    .rewritten
                    .try_get()
                    .unwrap_or(false)
                    .then(|| {
                        view! {
                            <button
                                type="button"
                                class="ws-button ws-quiet study-link"
                                data-role=roles.original
                                disabled=off
                                on:click=move |_| act.run(PlaceEdit::Original)
                            >
                                {icon(icon::UNDO)}
                                <span>"Pôvodný"</span>
                            </button>
                        }
                    })
            }}
            <button
                type="button"
                class="ws-button ws-icon study-link--delete"
                data-role=roles.delete
                aria-label=move || format!("Zmazať {}", label())
                disabled=off
                on:click=move |_| act.run(PlaceEdit::Delete)
            >
                {icon(icon::BIN)}
            </button>
        </div>
        <div class="saved-place__grow">
            // The trailing space gives a last empty line its height.
            <div class="saved-place__copy" aria-hidden="true">{move || text.try_get()} " "</div>
            <textarea
                class="saved-place__field"
                data-role=roles.field
                rows="1"
                aria-label=label
                readonly=off
                prop:value=move || text.try_get().unwrap_or_default()
                on:input=on_input
                on:blur=move |_| {
                    if blank.try_get_untracked().flatten().is_some() {
                        blank.try_set(None);
                    }
                    left();
                }
                on:keydown=move |ev| walk(&ev, roles.field)
            ></textarea>
        </div>
        <div class="saved-place__more">
            {move || {
                let (before, after) = place.around.try_get()?;
                Some((grow(before, Side::Before), grow(after, Side::After)))
            }}
            {more.map(|more| more.run())}
        </div>
    }
}
