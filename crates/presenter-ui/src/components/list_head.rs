//! The heads of the lists on Piesne.

use leptos::prelude::*;

use super::icon::{icon, DOTS, PLUS};
use super::modal::{self, Dialog};
use super::unread::Unread;
use crate::state::catalog::Catalog;
use crate::state::operator::OperatorState;

/// "Knižnice" or "Playlisty", with the buttons for all of them and for a new one.
#[derive(Clone, Copy)]
pub struct Kind {
    pub title: &'static str,
    pub all: &'static str,
    pub all_role: &'static str,
    pub all_dialog: Dialog,
    pub new: &'static str,
    pub new_role: &'static str,
    pub new_dialog: Dialog,
}

/// `how_many` there are, also those the list does not show; None = not read.
pub fn list_head(
    op: OperatorState,
    kind: Kind,
    how_many: impl Fn() -> Option<usize> + Send + Sync + 'static,
) -> impl IntoView {
    let open = move |dialog| modal::open(op, dialog);
    view! {
        <header class="list-head">
            <h2>{kind.title}</h2>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role=kind.all_role
                aria-label=kind.all
                title=move || match how_many() {
                    Some(count) => format!("{} ({count})", kind.all),
                    None => kind.all.to_string(),
                }
                on:click=move |_| open(kind.all_dialog)
            >
                {icon(DOTS)}
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role=kind.new_role
                aria-label=kind.new
                title=kind.new
                on:click=move |_| open(kind.new_dialog)
            >
                {icon(PLUS)}
            </button>
        </header>
    }
}

/// A list that could not be read, instead of its rows.
pub fn unread(catalog: Catalog, role: &'static str, words: String) -> AnyView {
    let again = move |()| catalog.read_all();
    view! { <Unread role=role words=words again=again /> }.into_any()
}
