//! Carrying out what the controller of texts ([`Saves`]) asks for: a save that
//! outlives the page, a timer, a line in the log.

use std::fmt::Display;
use std::future::Future;
use std::hash::Hash;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;

use super::{Commit, SaveOutcome, Saves, Sending, Step};
use crate::api::ApiError;

/// The pause in the typing after which a text goes out: a shorter one would
/// write after every word.
const TYPING_PAUSE_MS: u32 = 800;

/// The controller of one [`Kept`], where the page holds it.
pub type SavesOf<S> = StoredValue<Saves<<S as Kept>::Key, <S as Kept>::Text>>;

/// Where the texts of one kind are kept, and what the page shows of it.
pub trait Kept: Copy + 'static {
    type Key: Copy + Eq + Hash + Display + Send + Sync + 'static;
    type Text: Clone + PartialEq + Send + Sync + 'static;
    type Answer: 'static;

    /// One of the things, in the log of the page.
    const WHAT: &'static str;
    /// The server takes a save of a thing also while another one is on its
    /// way. Not when a save names the revision it was written on.
    const MAY_GO_BESIDE: bool;

    fn saves(self) -> SavesOf<Self>;

    /// Send `text`. It must be on its way before this returns: nothing is
    /// polled on a page that is gone.
    fn send(
        self,
        key: Self::Key,
        text: Self::Text,
    ) -> impl Future<Output = Result<Self::Answer, ApiError>> + 'static;

    /// The server took `sent`.
    fn taken(
        self,
        key: Self::Key,
        sent: Sending<Self::Text>,
        _answer: Self::Answer,
    ) -> Option<Step<Self::Text>> {
        let finish = |saves: &mut Saves<Self::Key, Self::Text>| {
            saves.finish(key, sent.token, SaveOutcome::Saved, true)
        };
        self.saves().try_update_value(finish).flatten()
    }

    /// Something about the saves of `key` changed; `step` is what comes next.
    /// `error` is why the save that was just answered was not taken.
    fn changed(self, key: Self::Key, step: &Step<Self::Text>, error: Option<&ApiError>);
}

/// Somebody is typing `text`; it goes out in the next pause. `saved` is what
/// the page last had from the server.
pub fn typed<S: Kept>(s: S, key: S::Key, text: S::Text, saved: S::Text) {
    act(s, key, |saves| {
        saves.typed(key, text, saved, TYPING_PAUSE_MS)
    });
}

/// Somebody finished `text`. `saved` is what the page last had from the server.
pub fn commit<S: Kept>(s: S, key: S::Key, text: S::Text, saved: S::Text) {
    act(s, key, |saves| {
        let (commit, step) = saves.commit(key, text, saved, false);
        if commit == Commit::Waits {
            leptos::logging::log!("{} {key}: waits for the save on its way", S::WHAT);
        }
        step
    });
}

/// Send the text of `key` now if it only waits for a pause or another try.
pub fn go<S: Kept>(s: S, key: S::Key) {
    act(s, key, |saves| saves.go(key));
}

/// The network, the page or the server is back: everything that waits goes.
pub fn go_all<S: Kept>(s: S, why: &str) {
    let waiting = s.saves().try_with_value(Saves::waiting);
    for key in waiting.unwrap_or_default() {
        leptos::logging::log!("{} {key}: goes now ({why})", S::WHAT);
        go(s, key);
    }
}

/// The page is being hidden or closed: every text goes, now.
pub(super) fn leave<S: Kept>(s: S) {
    go_all(s, "the page is hidden or closed");
    if !S::MAY_GO_BESIDE {
        return;
    }
    let beside = s
        .saves()
        .try_update_value(|saves| saves.send_beside(|_| true));
    for (key, step) in beside.unwrap_or_default() {
        run(s, key, step, None);
    }
}

/// The page read what the server has of `key` ([`Saves::read`]).
pub fn read<S: Kept>(s: S, key: S::Key, on_server: S::Text, newest: S::Text) {
    act(s, key, |saves| saves.read(key, on_server, newest));
}

/// Another write of `key` starts; its texts wait for [`free`].
pub fn hold<S: Kept>(s: S, key: S::Key) {
    let _ = s.saves().try_update_value(|saves| saves.hold(key));
}

pub fn free<S: Kept>(s: S, key: S::Key) {
    act(s, key, |saves| saves.free(key));
}

fn act<S: Kept>(
    s: S,
    key: S::Key,
    what: impl FnOnce(&mut Saves<S::Key, S::Text>) -> Step<S::Text>,
) {
    if let Some(step) = s.saves().try_update_value(what) {
        run(s, key, step, None);
    }
}

fn run<S: Kept>(s: S, key: S::Key, step: Step<S::Text>, error: Option<&ApiError>) {
    if let Some(sending) = step.send.clone() {
        let sent = s.send(key, sending.text.clone());
        leptos::task::spawn_local(async move {
            let answer = sent.await;
            answered(s, key, sending, answer);
        });
    }
    if let Some((pause, wait_ms)) = step.wake_in {
        let wake = move || act(s, key, |saves| saves.woken(key, pause));
        Timeout::new(wait_ms, wake).forget();
    }
    s.changed(key, &step, error);
}

fn answered<S: Kept>(
    s: S,
    key: S::Key,
    sent: Sending<S::Text>,
    answer: Result<S::Answer, ApiError>,
) {
    let (step, error) = match answer {
        Ok(answer) => (s.taken(key, sent, answer), None),
        Err(error) => {
            let outcome = SaveOutcome::of_error(&error);
            leptos::logging::log!("{} {key}: not stored ({outcome:?}): {error}", S::WHAT);
            let finish =
                |saves: &mut Saves<S::Key, S::Text>| saves.finish(key, sent.token, outcome, true);
            (s.saves().try_update_value(finish).flatten(), Some(error))
        }
    };
    if let Some(step) = step {
        run(s, key, step, error.as_ref());
    }
}
