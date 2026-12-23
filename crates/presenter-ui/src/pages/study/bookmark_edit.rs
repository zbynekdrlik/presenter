//! The edit mode of a bookmark folder (#1110, owner 23.12.2026: "cely vers bol
//! editovatelny a ja som si odmazal co mi nevyhovuje, prepisal slovo"): the
//! whole folder is one page of plain text. Each saved place has one text, all
//! its verses together, with no box around it; between two places stand only
//! the place, "Pôvodný", the bin and "+ verš". The arrows go from one text to
//! the next. The marks of the text are `presenter_core::bible::running_text`'s.
//!
//! The field grows with its text by CSS alone: a hidden copy of the text shares
//! its grid cell, so nothing is measured and the page never jumps.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlTextAreaElement;

use super::bookmark_writes::{delete, extend, flush, write_text};
use super::bookmarks::ListUi;
use super::Undo;
use crate::api::bookmarks::{Bookmark, Side};
use crate::state::study_bookmarks::{label, own_text, row_tag, verses_around};

const FIELD: &str = "[data-role=\"bookmark-edit\"]";

/// How the text is written, over the places.
#[component]
pub(super) fn EditHint() -> impl IntoView {
    view! {
        <p class="study-bookmarks__tip" data-role="bookmarks-edit-hint">
            "Píš priamo do textu. " <b>"Prázdny riadok"</b>
            " oddelí verš od ostatných. Veľké písmená: " <code>"#slovo#"</code> "."
        </p>
    }
}

/// The next text down from the end of one, the text above from its start.
fn walk(ev: &web_sys::KeyboardEvent) {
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
    let Ok(fields) = crate::utils::window::document().query_selector_all(FIELD) else {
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

#[component]
pub(super) fn EditRow(ui: ListUi, id: i64, row: Memo<Option<Bookmark>>) -> impl IntoView {
    let s = ui.s;
    let folder = ui.folder;
    // A delete or a "+ verš" of this place on its way: the text waits for it.
    let busy = RwSignal::new(false);
    // Every reader here is `try_*`: a row deleted or left while its readers are
    // already woken is gone before they run.
    let off = move || busy.try_get().unwrap_or(true);
    let of = move |read: fn(&Bookmark) -> String| {
        move || {
            row.try_with(|row| row.as_ref().map(read))
                .flatten()
                .unwrap_or_default()
        }
    };
    // Everything deleted, the next words still to come: the field stays empty
    // until it is left (a place without a text of its own shows the Bible's).
    let blank = RwSignal::new(None::<String>);
    let text = Memo::new(move |_| {
        blank
            .get()
            .unwrap_or_else(|| of(|row| row.shown().to_string())())
    });
    let around = Memo::new(move |_| {
        row.with(|row| row.as_ref().map(verses_around))
            .unwrap_or_default()
    });
    let rewritten = move || {
        row.try_with(|row| row.as_ref().is_some_and(|row| row.edited.is_some()))
            .unwrap_or(false)
    };
    let on_input = move |ev| {
        let typed = event_target_value(&ev);
        let own = row.with_untracked(|row| {
            own_text(&typed, row.as_ref().and_then(|row| row.text.as_deref()))
        });
        blank.set(typed.trim().is_empty().then_some(typed));
        write_text(s, folder, id, own);
    };
    let restore = move |_| {
        let mine = row.with_untracked(|row| row.as_ref().and_then(|row| row.edited.clone()));
        if let Some(text) = mine {
            write_text(s, folder, id, None);
            s.tell_undo(
                "Vrátený pôvodný text".to_string(),
                Undo::BookmarkText { folder, id, text },
            );
        }
    };
    let grow = move |side| {
        blank.set(None);
        if let Some(row) = row.get_untracked() {
            extend(s, folder, &row, side, busy);
        }
    };
    view! {
        <div class="study-bookmark__head">
            <span class="study-bookmark__place">
                <span class="study-bookmark__label">{of(label)}</span>
                <span class="study-bookmark__tag">{of(row_tag)}</span>
            </span>
            <Show when=rewritten>
                <button
                    type="button"
                    class="study-bookmark__link"
                    data-role="bookmark-original"
                    disabled=off
                    on:click=restore
                >
                    "\u{21BA} Pôvodný"
                </button>
            </Show>
            <button
                type="button"
                class="study-bookmark__bin"
                data-role="bookmark-delete"
                aria-label=move || format!("Zmazať {}", of(label)())
                disabled=off
                on:click=move |_| delete(s, folder, id, busy)
            >
                "\u{1F5D1}"
            </button>
        </div>
        <div class="study-bookmark__grow">
            // The trailing space gives a last empty line its height.
            <div class="study-bookmark__copy" aria-hidden="true">{move || text.try_get()} " "</div>
            <textarea
                class="study-bookmark__field"
                data-role="bookmark-edit"
                rows="1"
                aria-label=of(label)
                readonly=off
                prop:value=move || text.try_get().unwrap_or_default()
                on:input=on_input
                on:blur=move |_| {
                    if blank.try_get_untracked().flatten().is_some() {
                        blank.try_set(None);
                    }
                    flush(s);
                }
                on:keydown=move |ev| walk(&ev)
            ></textarea>
        </div>
        <div class="study-bookmark__more">
            {move || {
                around
                    .try_get()?
                    .0
                    .map(|verse| {
                        view! {
                            <button
                                type="button"
                                class="study-bookmark__link"
                                data-role="bookmark-verse-before"
                                disabled=off
                                on:click=move |_| grow(Side::Before)
                            >
                                {format!("+ verš {verse} pred")}
                            </button>
                        }
                    })
            }}
            {move || {
                around
                    .try_get()?
                    .1
                    .map(|verse| {
                        view! {
                            <button
                                type="button"
                                class="study-bookmark__link"
                                data-role="bookmark-verse-after"
                                disabled=off
                                on:click=move |_| grow(Side::After)
                            >
                                {format!("+ verš {verse} za")}
                            </button>
                        }
                    })
            }}
        </div>
    }
}
