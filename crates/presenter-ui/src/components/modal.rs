//! The dialogs of Piesne and Biblia: one at a time, each with what it is about.

use std::future::Future;

use leptos::prelude::*;
use presenter_core::{BiblePresentationId, LibraryId, PlaylistId, PresentationId};
use wasm_bindgen::JsCast;

use super::icon::{icon, CROSS};
use crate::api::ApiError;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::utils::dom_attr::bool_attr;
use crate::utils::window;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    Libraries,
    NewLibrary,
    Library(LibraryId),
    Playlists,
    NewPlaylist,
    Playlist(PlaylistId),
    NewSong,
    Song(PresentationId),
    NewPrepared,
    Prepared(BiblePresentationId),
    PutVerses,
}

/// The box of one dialog over the darkened page. Its content stays in the page
/// while it is closed. A tap beside it closes it where nothing can be lost
/// (`beside_closes`): over a list, not over what somebody is writing.
#[component]
pub fn DialogBox(
    role: &'static str,
    #[prop(into)] open: Signal<bool>,
    #[prop(into)] title: Signal<&'static str>,
    #[prop(optional)] title_role: Option<&'static str>,
    #[prop(optional, into)] mode: Option<Signal<&'static str>>,
    /// The name of its cross in the usage log.
    #[prop(default = "dialog-close")]
    close_role: &'static str,
    #[prop(default = Signal::stored(false), into)] beside_closes: Signal<bool>,
    children: Children,
) -> impl IntoView {
    let dialog = use_ctx!(OperatorState).dialog;
    view! {
        <div
            class="ask"
            data-role=role
            data-mode=move || mode.map(|mode| mode.get())
            data-open=move || bool_attr(open.get())
            style:display=move || if open.get() { "flex" } else { "none" }
            on:click=move |ev| {
                if beside_closes.get_untracked() && ev.target() == ev.current_target() {
                    dialog.set(None);
                }
            }
        >
            <section class="ask-box" role="dialog" aria-modal="true" aria-label=move || title.get()>
                <header class="ask-head">
                    <h2 data-role=title_role>{move || title.get()}</h2>
                    <button
                        type="button"
                        class="ws-button ws-icon"
                        data-role=close_role
                        aria-label="Zavrieť"
                        on:click=move |_| dialog.set(None)
                    >
                        {icon(CROSS)}
                    </button>
                </header>
                {children()}
            </section>
        </div>
    }
}

/// Send what a dialog asks for. None of it may be sent twice (#570, #571), so a
/// second tap while it is on its way does nothing. When it is done the dialog
/// closes and says what `change` answered; when it failed the dialog stays open
/// with what was typed in it.
pub fn submit(
    ctx: AppContext,
    op: OperatorState,
    failed: &'static str,
    change: impl Future<Output = Result<String, ApiError>> + 'static,
) {
    if op.submitting.get_untracked() {
        return;
    }
    op.submitting.set(true);
    leptos::task::spawn_local(async move {
        let done = change.await;
        op.submitting.set(false);
        match done {
            Ok(said) => {
                op.dialog.set(None);
                ctx.show_toast(&said, "success");
            }
            Err(err) => ctx.show_toast(&format!("{failed}: {err}"), "error"),
        }
    });
}

/// Show a browser confirm dialog and return the result.
pub fn confirm(message: &str) -> bool {
    window::window()
        .confirm_with_message(message)
        .unwrap_or(false)
}

/// Ask for a name; `None` = cancelled or empty.
pub fn ask_for_name(message: &str) -> Option<String> {
    let typed = window::window().prompt_with_message(message).ok()??;
    let name = typed.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Whether the box an event came from is ticked.
pub fn ticked(ev: &leptos::ev::Event) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        .is_some_and(|input| input.checked())
}
