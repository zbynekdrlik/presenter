//! The dialogs of Piesne and Biblia: one at a time, each with what it is about.

use std::future::Future;

use leptos::prelude::*;
use presenter_core::{BiblePresentationId, LibraryId, PlaylistId, PresentationId};
use wasm_bindgen::JsCast;
use wstack_look::page::Dialog as Frame;

use super::talk::role_of;
use crate::api::ApiError;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::utils::dom_attr::bool_attr;
use crate::utils::keyboard::let_go_of_the_pressed_button;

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

/// Open `dialog`, also in place of another.
pub fn open(op: OperatorState, dialog: Dialog) {
    let_go_of_the_pressed_button();
    op.dialog.set(Some(dialog));
}

/// One dialog: wstack's box, open while `dialog` says so. Its content stays in
/// the page while it is closed. A tap beside it closes it where nothing can be
/// lost (`beside_closes`): over a list, not over what somebody is writing.
#[component]
pub fn DialogBox(
    role: &'static str,
    #[prop(into)] open: Signal<bool>,
    #[prop(into)] title: Signal<&'static str>,
    /// The name of its cross in the usage log.
    #[prop(default = "dialog-close")]
    close_role: &'static str,
    #[prop(default = Signal::stored(false), into)] beside_closes: Signal<bool>,
    children: Children,
) -> impl IntoView {
    let dialog = use_ctx!(OperatorState).dialog;
    view! {
        <Frame
            name=Signal::derive(move || title.get().to_string())
            open=open
            close=move || dialog.set(None)
            closes="Zavrieť"
            beside=beside_closes
            cross=vec![role_of(close_role)]
            attr:data-role=role
            attr:data-open=move || bool_attr(open.get())
        >
            {children()}
        </Frame>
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
                ctx.talk.good(said);
            }
            Err(err) => ctx.talk.bad(format!("{failed}: {err}")),
        }
    });
}

/// `data-ws-first` of the field a dialog begins with. On a phone the keyboard
/// would hide what else the dialog offers, so there it waits for a tap.
pub fn first_on_a_computer(ctx: AppContext) -> impl Fn() -> Option<&'static str> + Copy {
    move || (!ctx.phone_shell.get()).then_some("")
}

/// Whether the box an event came from is ticked.
pub fn ticked(ev: &leptos::ev::Event) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        .is_some_and(|input| input.checked())
}
