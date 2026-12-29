//! Carrying out what the controller of texts ([`Saves`]) asks for: a save that
//! outlives the page, a timer, a look at the server, a line in the log.

use std::fmt::Display;
use std::future::{Future, Ready};
use std::hash::Hash;

use gloo_timers::callback::Timeout;
use leptos::logging::log;
use leptos::prelude::*;

use super::{Commit, End, SaveOutcome, Saves, Sending, Step, There};
use crate::api::ApiError;

/// The pause in the typing after which a text goes out: a shorter one would
/// write after every word.
const TYPING_PAUSE_MS: u32 = 800;

/// A look ([`Kept::look`]) that hangs would hold back the next try.
pub const LOOK_WITHIN_MS: u32 = 15_000;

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

    /// What the server has now; `Ok(None)` = the thing is gone. `None` for a
    /// kind whose save names the revision it was written on: there the server
    /// says itself that somebody else was first.
    fn look(self, _key: Self::Key) -> Option<impl Future<Output = Looked<Self::Text>> + 'static> {
        None::<Ready<Looked<Self::Text>>>
    }

    /// A field of the page still holds the text of `key`.
    fn is_held(self, _key: Self::Key) -> bool {
        true
    }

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
    /// `error` is why the save that was just answered was not taken, or why
    /// the page could not look.
    fn changed(self, key: Self::Key, step: &Step<Self::Text>, error: Option<&ApiError>);
}

/// What a look at the server found.
pub type Looked<V> = Result<Option<V>, ApiError>;

/// Somebody is typing `text`; it goes out in the next pause. `saved` is what
/// the server is known to have.
pub fn typed<S: Kept>(s: S, key: S::Key, text: S::Text, saved: Option<S::Text>) {
    act(s, key, |saves| {
        saves.typed(key, text, saved, TYPING_PAUSE_MS)
    });
}

/// Somebody finished `text`. `saved` is what the server is known to have.
pub fn commit<S: Kept>(s: S, key: S::Key, text: S::Text, saved: Option<S::Text>) {
    act(s, key, |saves| {
        told::<S>(key, saves.commit(key, text, saved))
    });
}

/// The field of `key` goes away and the page stays ([`Saves::field_gone`]).
pub fn field_gone<S: Kept>(s: S, key: S::Key, text: Option<S::Text>, saved: Option<S::Text>) {
    act(s, key, |saves| {
        told::<S>(key, saves.field_gone(key, text, saved))
    });
}

/// What became of a text, into the log.
fn told<S: Kept>(key: S::Key, (commit, step): (Commit, Step<S::Text>)) -> Step<S::Text> {
    match commit {
        Commit::Sent => {}
        Commit::Waits => log!("{} {key}: waits for the save on its way", S::WHAT),
        Commit::OnItsWay => log!("{} {key}: this text is on its way", S::WHAT),
        Commit::Unchanged => log!("{} {key}: nothing to save", S::WHAT),
        Commit::NothingNew => log!("{} {key}: nothing new since it failed", S::WHAT),
    }
    step
}

/// `text` stands in a field nobody left, and the page is being hidden or
/// closed (`page::look_after`).
pub fn hand_over<S: Kept>(s: S, key: S::Key, text: S::Text, saved: Option<S::Text>) {
    let hand_over = |saves: &mut Saves<S::Key, S::Text>| saves.hand_over(key, text, saved);
    let _ = s.saves().try_update_value(hand_over);
}

/// The field of `key` was left, with nothing new in it ([`Saves::left`]).
pub fn left<S: Kept>(s: S, key: S::Key) {
    act(s, key, |saves| {
        let step = saves.left(key);
        if step.look.is_some() {
            log!("{} {key}: nothing new since it failed", S::WHAT);
        }
        step
    });
}

/// Somebody types in the field of `key` ([`Saves::touched`]).
pub fn touched<S: Kept>(s: S, key: S::Key) {
    let _ = s.saves().try_update_value(|saves| saves.touched(key));
}

/// Somebody asks for it: the text of `key` goes now if it only waits.
pub fn go<S: Kept>(s: S, key: S::Key) {
    act(s, key, |saves| saves.go(key));
}

/// The network, the page or the server is back: everything that waits goes.
pub fn again<S: Kept>(s: S, why: &str) {
    let waiting = s.saves().try_with_value(Saves::waiting);
    for key in waiting.unwrap_or_default() {
        log!("{} {key}: goes again ({why})", S::WHAT);
        act(s, key, |saves| saves.again(key));
    }
}

/// The page is being hidden or closed: every text goes, now.
pub(super) fn leave<S: Kept>(s: S) {
    let steps = s
        .saves()
        .try_update_value(|saves| saves.leave(S::MAY_GO_BESIDE));
    for (key, step) in steps.unwrap_or_default() {
        log!("{} {key}: the page is hidden or closed", S::WHAT);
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
    let is_busy = s.saves().try_with_value(|saves| saves.is_busy(key));
    if step == Step::default() && is_busy != Some(true) {
        // Nothing was here, and nothing is.
        return;
    }
    if let Some(sending) = step.send.clone() {
        log!("{} {key}: sent", S::WHAT);
        let sent = s.send(key, sending.text.clone());
        leptos::task::spawn_local(async move {
            let answer = sent.await;
            answered(s, key, sending, answer);
        });
    }
    if let Some((number, wait_ms)) = step.wake_in {
        if step.waits_after_failure {
            log!("{} {key}: tries again in {wait_ms} ms", S::WHAT);
        }
        let wake = move || act(s, key, |saves| saves.woken(key, number));
        Timeout::new(wait_ms, wake).forget();
    }
    if step.is_overtaken {
        log!(
            "{} {key}: somebody else wrote it meanwhile; waits for who writes it here",
            S::WHAT
        );
    }
    s.changed(key, &step, error);
    if let Some(number) = step.look {
        look(s, key, number);
    }
}

fn look<S: Kept>(s: S, key: S::Key, number: u64) {
    let Some(look) = s.look(key) else {
        go(s, key);
        return;
    };
    log!("{} {key}: looks what the server has", S::WHAT);
    leptos::task::spawn_local(async move {
        let answer = look.await;
        let error = answer.as_ref().err();
        if let Some(error) = error {
            log!("{} {key}: could not look: {error:?}", S::WHAT);
        }
        let there = There::of(answer.as_ref().map(Option::clone));
        let held = s.is_held(key);
        let looked = |saves: &mut Saves<S::Key, S::Text>| saves.looked(key, number, there, held);
        if let Some(step) = s.saves().try_update_value(looked) {
            run(s, key, step, error);
        }
    });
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
            log!("{} {key}: not stored ({outcome:?}): {error:?}", S::WHAT);
            let held = s.is_held(key);
            let finish =
                |saves: &mut Saves<S::Key, S::Text>| saves.finish(key, sent.token, outcome, held);
            (s.saves().try_update_value(finish).flatten(), Some(error))
        }
    };
    let Some(step) = step else {
        log!("{} {key}: an answer of a forgotten save", S::WHAT);
        return;
    };
    if matches!(step.end, Some(End::Stored(_))) {
        log!("{} {key}: stored; nothing left to send", S::WHAT);
    } else if error.is_none() && step.on_its_way && step.send.is_none() {
        log!("{} {key}: stored; a save is still on its way", S::WHAT);
    }
    run(s, key, step, error.as_ref());
}
