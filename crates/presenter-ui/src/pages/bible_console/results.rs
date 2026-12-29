//! What the field may mean: rows, "Alebo" chips and the hint (spec §7.1 item 3,
//! §5.7). A tap on a row or an alternative makes it ready; a fix or a book chip
//! rewrites the field. Nothing here sends to the wall.

use leptos::prelude::*;

use super::{Console, Picked};
use crate::state::bible_console::{ConsoleRow, RowTarget};
use crate::utils::dom_attr::bool_attr;

#[component]
pub(super) fn ConsoleResults(console: Console) -> impl IntoView {
    let c = console;
    let rows = move || c.view.with(|v| v.rows.clone());
    let chips = move || c.view.with(|v| v.chips.clone());
    let has_chips = move || c.view.with(|v| !v.chips.is_empty());
    let hint = move || c.view.with(|v| v.hint.clone());

    view! {
        <header class="list-head" hidden=move || c.input.with(String::is_empty)>
            <h2>"Nájdené"</h2>
        </header>
        <div data-role="console-results">
            <For
                each=rows
                key=|row| row.key.clone()
                children=move |row| result(c, row, "console-row", "ws-row two")
            />
            <Show when=has_chips>
                <div class="verse-or" data-role="console-chips">
                    <span>"Alebo"</span>
                    <For
                        each=chips
                        key=|row| row.key.clone()
                        children=move |row| result(c, row, "console-alt-chip", "ws-button")
                    />
                </div>
            </Show>
            {move || {
                hint()
                    .map(|text| {
                        view! {
                            <p class="verse-status" data-role="console-hint" role="status">
                                {text}
                            </p>
                        }
                    })
            }}
        </div>
    }
}

/// The two lines of a row: what it is, and a quiet word about it.
pub(super) fn two_lines(label: String, why: impl IntoView) -> impl IntoView {
    view! {
        <span>
            <b data-role="console-row-label">{label}</b>
            <span class="why">{why}</span>
        </span>
    }
}

fn result(c: Console, row: ConsoleRow, role: &'static str, class: &'static str) -> impl IntoView {
    let preview_of = match &row.target {
        RowTarget::Preview(target) => Some(target.clone()),
        RowTarget::Complete(_) => None,
    };
    let number = |of: fn(&presenter_core::bible::resolver::Segment) -> Option<u16>| {
        let target = preview_of.as_ref();
        let number = target.and_then(|target| of(&target.segment));
        number.map(|number| number.to_string()).unwrap_or_default()
    };
    let (chapter, verse_start, verse_end) = (
        number(|segment| Some(segment.chapter)),
        number(|segment| segment.verse_start),
        number(|segment| segment.verse_end),
    );
    let book_code = preview_of.as_ref().map(|target| target.book.code.clone());
    let selected = Memo::new(move |_| {
        preview_of
            .as_ref()
            .is_some_and(|mine| c.target.with(|current| current.as_ref() == Some(mine)))
    });
    let target = row.target.clone();
    let on_tap = move |_| match &target {
        RowTarget::Preview(preview) => c.picked.set(Some(Picked {
            input: c.input.get_untracked(),
            main: c.main.get_untracked(),
            target: preview.clone(),
        })),
        RowTarget::Complete(text) => {
            c.input.set(text.clone());
            if let Some(field) = c.field.get_untracked() {
                let _ = field.focus();
            }
        }
    };
    let words = if role == "console-row" {
        two_lines(row.label.clone(), row.detail.clone()).into_any()
    } else {
        view! { <span>{row.label.clone()}</span> }.into_any()
    };

    view! {
        <button
            type="button"
            class=class
            data-role=role
            data-kind=row.kind
            data-key=row.key.clone()
            data-book-code=book_code.unwrap_or_default()
            data-chapter=chapter
            data-verse-start=verse_start
            data-verse-end=verse_end
            data-default=bool_attr(row.default)
            aria-pressed=move || bool_attr(selected.get())
            on:click=on_tap
        >
            {words}
        </button>
    }
}
