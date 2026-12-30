//! The edit mode of a bookmark folder (#1110): every row is the shared
//! [`EditPlace`], its writes go through `bookmark_writes.rs`.

use leptos::prelude::*;
use presenter_api::study::bookmarks::Bookmark;

use super::add_to_sermon;
use super::bookmark_writes::{delete, extend, field_left, write_text};
use super::bookmarks::ListUi;
use super::place_text::{EditPlace, EditRoles, EditedPlace, PlaceEdit};
use crate::state::study_bookmarks::{label, own_text, row_tag, sermon_passage};

const ROLES: EditRoles = EditRoles {
    field: "bookmark-edit",
    original: "bookmark-original",
    delete: "bookmark-delete",
    before: "bookmark-verse-before",
    after: "bookmark-verse-after",
};

#[component]
pub(super) fn EditRow(ui: ListUi, id: i64, row: Memo<Option<Bookmark>>) -> impl IntoView {
    let s = ui.s;
    let folder = ui.folder;
    let of = move |read: fn(&Bookmark) -> String| {
        Memo::new(move |_| row.with(|row| row.as_ref().map(read)).unwrap_or_default())
    };
    let place = EditedPlace {
        label: of(label),
        tag: of(row_tag),
        text: of(|row| row.shown().to_string()),
        rewritten: Memo::new(move |_| {
            row.with(|row| row.as_ref().is_some_and(|row| row.edited.is_some()))
        }),
        around: Memo::new(move |_| {
            row.with(|row| row.as_ref().map(|row| (row.verse_before, row.verse_after)))
                .unwrap_or_default()
        }),
        busy: RwSignal::new(false),
    };
    let act = move |edit| match edit {
        PlaceEdit::Typed(typed) => {
            let own = row.with_untracked(|row| {
                own_text(&typed, row.as_ref().and_then(|row| row.text.as_deref()))
            });
            write_text(s, folder, id, own);
        }
        PlaceEdit::Original => {
            let mine = row.with_untracked(|row| row.as_ref().and_then(|row| row.edited.clone()));
            if let Some(text) = mine {
                write_text(s, folder, id, None);
                let undo = s.talk.undoable("Vrátený pôvodný text", move || {
                    write_text(s, folder, id, Some(text.clone()));
                });
                s.original_undo.set_value(Some((id, undo)));
            }
        }
        PlaceEdit::Delete => delete(s, folder, id, place.busy),
        PlaceEdit::Grow(side) => extend(s, folder, id, side, place.busy),
    };
    let to_sermon = move |_| {
        if let Some(row) = row.get_untracked() {
            add_to_sermon::add_bookmark(s, id, sermon_passage(&row));
        }
    };
    view! {
        <EditPlace
            roles=ROLES
            place=place
            act=Callback::new(act)
            left=move || field_left(s, folder, id)
            more=move || {
                view! {
                    <button
                        type="button"
                        class="ws-button ws-quiet study-link"
                        data-role="bookmark-to-sermon"
                        on:click=to_sermon
                    >
                        "Do kázne"
                    </button>
                }
            }
        />
    }
}
