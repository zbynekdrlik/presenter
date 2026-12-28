//! The dialogs of Piesne: one at a time, each with what it is about.

use std::future::Future;

use leptos::prelude::*;
use presenter_core::{LibraryId, PlaylistId, PresentationId};
use wasm_bindgen::JsCast;

use crate::api::ApiError;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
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

/// A tap beside the dialog, on the element of `class` that covers the page.
pub fn is_beside(ev: &web_sys::MouseEvent, class: &str) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|tapped| tapped.class_list().contains(class))
}

/// Whether the box an event came from is ticked.
pub fn ticked(ev: &leptos::ev::Event) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        .is_some_and(|input| input.checked())
}
