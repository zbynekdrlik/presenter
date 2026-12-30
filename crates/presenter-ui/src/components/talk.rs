//! What a page says to whoever works on it, and what it asks them. A page has
//! it once: [`Talk`] in its context and [`TalkParts`] at its end.
//!
//! The question is ours, not the browser's: a browser's own one stops the whole
//! page while it is open, and with it the live line of the hall.

use std::sync::Arc;

use leptos::prelude::*;
use wstack_look::page::{Dialog, How, Message, Said};

use crate::api::ApiError;
use crate::state::tap_shield::TapShield;
use crate::utils::dom_attr::bool_attr;
use crate::utils::keyboard::{let_go_of_the_pressed_button, press_once_with_a_held_enter};
use crate::utils::tap::is_from_keyboard;

#[derive(Clone, Copy, Default)]
pub struct Talk {
    said: RwSignal<Option<Said>>,
    undo: StoredValue<UndoKey>,
    /// What was said while „Späť“ could be pressed waits until that is over.
    later: StoredValue<Vec<Waiting>>,
    question: RwSignal<Option<Question>>,
    name: RwSignal<Option<NameWanted>>,
    /// What is written in the field of the name.
    typed: RwSignal<String>,
    /// Up for a moment whenever something comes or goes over the page.
    pub shield: TapShield,
}

#[derive(Clone, Copy, Default)]
struct UndoKey {
    seen: Option<u32>,
    last: u32,
}

#[derive(Clone)]
struct Waiting {
    said: Said,
    undo: Option<u32>,
}

/// One message with „Späť“, for [`Talk::withdraw`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undoable(u32);

/// What is done with the answer. The row it was asked from may be drawn anew
/// before the answer comes, and a `Callback` would be gone with the row.
type Then<T> = Arc<dyn Fn(T) + Send + Sync>;

#[derive(Clone)]
struct Question {
    words: String,
    /// What else is to be known before the answer; a line of its own for each.
    more: String,
    /// On the key that does it.
    yes: &'static str,
    then: Then<()>,
}

#[derive(Clone)]
struct NameWanted {
    title: &'static str,
    /// So many letters the server takes.
    limit: usize,
    /// Why the name written before was refused.
    refused: String,
    then: Then<String>,
}

/// So many letters the name of a song or of a list may have.
const NAME_LIMIT: usize = 160;

impl Talk {
    pub fn good(self, words: impl Into<String>) {
        self.say(How::Good, words);
    }

    pub fn bad(self, words: impl Into<String>) {
        self.say(How::Bad, words);
    }

    pub fn plain(self, words: impl Into<String>) {
        self.say(How::Plain, words);
    }

    /// `what` ("Zmazanie zlyhalo") did not work out because of `err`.
    pub fn failed(self, what: &str, err: &ApiError) {
        leptos::logging::log!("{what}: {err:?}");
        self.bad(err.told(what));
    }

    fn say(self, how: How, words: impl Into<String>) {
        self.say_or_wait(Said::new(how, words), None);
    }

    fn say_or_wait(self, said: Said, undo: Option<u32>) {
        let waits = self.undo.with_value(|undo| undo.seen.is_some())
            || self.later.with_value(|later| !later.is_empty());
        if waits {
            // Every failure is told once; of the rest the newest is enough.
            self.later.update_value(|later| {
                later.retain(|one| one.said.how == How::Bad && one.said.words != said.words);
                later.push(Waiting { said, undo });
            });
        } else {
            self.undo.update_value(|now| now.seen = undo);
            self.said.set(Some(said));
        }
    }

    /// What failed, until it is pressed, [taken away](Self::hush) or something else is said.
    pub fn bad_until_next(self, words: impl Into<String>) {
        self.said.set(Some(Said::new(How::Bad, words).staying()));
    }

    /// Nothing is said any more.
    pub fn hush(self) {
        self.later.set_value(Vec::new());
        if self.said.with_untracked(Option::is_some) {
            self.said.set(None);
        }
    }

    /// What was done, with the key „Späť“, which runs `undo`. It takes the place
    /// of another such key at once; one that has failed before comes back after it.
    pub fn undoable(
        self,
        words: impl Into<String>,
        undo: impl Fn() + Send + Sync + 'static,
    ) -> Undoable {
        let (said, number) = self.with_undo(How::Good, words, undo);
        let before = self.undo.with_value(|undo| undo.seen);
        let failed = self.said.get_untracked();
        if let (Some(_), Some(failed)) = (before, failed.filter(|one| one.how == How::Bad)) {
            let failed = Waiting {
                said: failed,
                undo: before,
            };
            self.later.update_value(|later| later.insert(0, failed));
        }
        self.undo.update_value(|undo| undo.seen = Some(number));
        self.said.set(Some(said));
        Undoable(number)
    }

    /// It could not be taken back; „Späť“ tries it again. It waits behind the
    /// key of what was done meanwhile.
    pub fn undo_failed(
        self,
        words: impl Into<String>,
        undo: impl Fn() + Send + Sync + 'static,
    ) -> Undoable {
        let (said, number) = self.with_undo(How::Bad, words, undo);
        self.say_or_wait(said, Some(number));
        Undoable(number)
    }

    fn with_undo(
        self,
        how: How,
        words: impl Into<String>,
        undo: impl Fn() + Send + Sync + 'static,
    ) -> (Said, u32) {
        let number = self.undo.with_value(|undo| undo.last).wrapping_add(1);
        self.undo.update_value(|undo| undo.last = number);
        let said = Said::new(how, words).with_key("Späť", move || {
            self.undo.update_value(|undo| undo.seen = None);
            undo();
        });
        (said, number)
    }

    /// `undoable` would take back something else by now.
    pub fn withdraw(self, undoable: Undoable) {
        let number = Some(undoable.0);
        self.later
            .update_value(|later| later.retain(|one| one.undo != number));
        if self.undo.with_value(|undo| undo.seen == number) {
            self.said.set(None);
        }
    }

    /// The last message is over: the next one comes, if one waits.
    fn go_on(self) {
        let next = self.later.try_update_value(|later| {
            let is_one = !later.is_empty();
            is_one.then(|| later.remove(0))
        });
        let next = next.flatten();
        let undo = next.as_ref().and_then(|next| next.undo);
        self.undo.update_value(|now| now.seen = undo);
        if let Some(next) = next {
            self.said.set(Some(next.said));
        }
    }

    /// `then` runs when the key `yes` is pressed, and not at all otherwise.
    pub fn ask(
        self,
        words: impl Into<String>,
        yes: &'static str,
        then: impl Fn() + Send + Sync + 'static,
    ) {
        self.ask_with(words, "", yes, then);
    }

    /// The same, with a sentence more under the question.
    pub fn ask_with(
        self,
        words: impl Into<String>,
        more: impl Into<String>,
        yes: &'static str,
        then: impl Fn() + Send + Sync + 'static,
    ) {
        self.come_up();
        self.question.set(Some(Question {
            words: words.into(),
            more: more.into(),
            yes,
            then: Arc::new(move |()| then()),
        }));
    }

    /// `then` gets the name that was written, never an empty one.
    pub fn ask_name(
        self,
        title: &'static str,
        now: &str,
        then: impl Fn(String) + Send + Sync + 'static,
    ) {
        self.ask_name_within(NAME_LIMIT, title, now, then);
    }

    /// The same for a name of at most `limit` letters.
    pub fn ask_name_within(
        self,
        limit: usize,
        title: &'static str,
        now: &str,
        then: impl Fn(String) + Send + Sync + 'static,
    ) {
        self.ask_name_again(limit, title, now, "", then);
    }

    /// The same after the server refused `now`: the name written before is still
    /// there, with the reason under it.
    pub fn ask_name_again(
        self,
        limit: usize,
        title: &'static str,
        now: &str,
        refused: &str,
        then: impl Fn(String) + Send + Sync + 'static,
    ) {
        self.come_up();
        self.typed.set(now.to_string());
        self.name.set(Some(NameWanted {
            title,
            limit,
            refused: refused.to_string(),
            then: Arc::new(then),
        }));
    }

    /// One question may come out of the answer to another: the second tap of a
    /// double tap must not answer that one too.
    fn come_up(self) {
        let_go_of_the_pressed_button();
        self.shield.raise();
    }

    /// Whether it waits for an answer: the keys of the page are not for it then.
    pub fn is_asking(self) -> bool {
        untrack(|| self.asked()) > 0
    }

    /// How many of its boxes are open.
    pub fn asked(self) -> u32 {
        u32::from(self.question.with(Option::is_some)) + u32::from(self.name.with(Option::is_some))
    }

    /// Ask no more, as with Zrušiť. False when nothing was asked.
    pub fn take_back(self) -> bool {
        let was_asking = self.is_asking();
        self.question.set(None);
        self.name.set(None);
        was_asking
    }
}

#[component]
pub fn TalkParts() -> impl IntoView {
    let talk = use_ctx!(Talk);
    let Talk {
        question,
        name,
        typed,
        shield,
        ..
    } = talk;
    press_once_with_a_held_enter();
    let asked = Memo::new(move |_| talk.asked());
    Effect::new(move |was: Option<()>| {
        asked.get();
        if was.is_some() {
            shield.raise();
        }
    });
    let answered = move |_| {
        let asked = question.get_untracked();
        question.set(None);
        if let Some(asked) = asked {
            (asked.then)(());
        }
    };
    let field = NodeRef::<leptos::html::Input>::new();
    let named = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let written = typed.with_untracked(|typed| typed.trim().to_string());
        if written.is_empty() {
            // The browser says at an empty field that it has to be filled in.
            typed.set(String::new());
            if let Some(field) = field.get_untracked() {
                field.set_value("");
                field.report_validity();
            }
            return;
        }
        let wanted = name.get_untracked();
        name.set(None);
        if let Some(wanted) = wanted {
            (wanted.then)(written);
        }
    };
    let cross = |role: &'static str| vec![role_of(role)];
    let more =
        move || question.with(|one| one.as_ref().map_or(String::new(), |one| one.more.clone()));

    let refused = move || {
        name.with(|one| {
            one.as_ref()
                .map_or(String::new(), |one| one.refused.clone())
        })
    };

    view! {
        <Dialog
            name=Signal::derive(move || question.with(|one| one.as_ref().map_or(String::new(), |one| one.words.clone())))
            open=Signal::derive(move || question.with(Option::is_some))
            close=move || question.set(None)
            closes="Zavrieť"
            cross=cross("question-close")
            attr:data-role="question"
            attr:data-open=move || bool_attr(question.with(Option::is_some))
        >
            <p id="question-more" hidden=move || more().is_empty()>{more}</p>
            <div class="ws-foot">
                <button
                    type="button"
                    class="ws-button"
                    data-role="question-no"
                    on:click=move |_| question.set(None)
                >"Zrušiť"</button>
                <button
                    type="button"
                    class="ws-button ws-main ws-bad"
                    data-role="question-yes"
                    data-ws-first=""
                    aria-describedby="question-more"
                    on:click=answered
                >
                    {move || question.with(|one| one.as_ref().map(|one| one.yes))}
                </button>
            </div>
        </Dialog>
        <Dialog
            name=Signal::derive(move || name.with(|one| one.as_ref().map_or(String::new(), |one| one.title.to_string())))
            open=Signal::derive(move || name.with(Option::is_some))
            close=move || name.set(None)
            closes="Zavrieť"
            cross=cross("name-close")
            attr:data-role="name-wanted"
            attr:data-open=move || bool_attr(name.with(Option::is_some))
        >
            <form on:submit=named>
                <label class="ws-named">
                    <span>"Názov"</span>
                    <input
                        type="text"
                        class="ws-field"
                        node_ref=field
                        data-role="name-field"
                        data-ws-first=""
                        autocomplete="off"
                        aria-describedby="name-refused"
                        required
                        maxlength=move || {
                            name.with(|one| one.as_ref().map_or(NAME_LIMIT, |one| one.limit)).to_string()
                        }
                        prop:value=typed
                        on:input=move |ev| typed.set(event_target_value(&ev))
                    />
                </label>
                <p id="name-refused" role="alert" hidden=move || refused().is_empty()>{refused}</p>
                <div class="ws-foot">
                    <button
                        type="button"
                        class="ws-button"
                        data-role="name-no"
                        on:click=move |_| name.set(None)
                    >"Zrušiť"</button>
                    <button type="submit" class="ws-button ws-main" data-role="name-yes">"Uložiť"</button>
                </div>
            </form>
        </Dialog>
        <TalkMessage talk=talk />
    }
}

/// What is said, and the shield. A page that asks nothing has only them.
#[component]
pub fn TalkMessage(talk: Talk) -> impl IntoView {
    let Talk { said, shield, .. } = talk;
    Effect::new(move |_| {
        if said.with(Option::is_none) {
            talk.go_on();
        }
    });
    let has = move |how: How| said.with(|said| said.as_ref().is_some_and(|one| one.how == how));
    let variant = move || {
        if has(How::Bad) {
            "error"
        } else if has(How::Good) {
            "success"
        } else {
            "info"
        }
    };
    view! {
        // Only one that something can be done with gets a press. The second one of a
        // double tap would fall on what lay under it, on the tablet on a verse.
        <Message
            said=said
            key_attrs=vec![role_of("undo")]
            attr:data-role="toast"
            attr:data-visible=move || bool_attr(said.with(Option::is_some))
            attr:data-variant=variant
            on:click=move |ev: web_sys::MouseEvent| {
                if !is_from_keyboard(&ev) {
                    shield.raise();
                }
            }
        />
        <Shield shield=shield />
    }
}

/// What a tap falls on while the page's [`TapShield`] is up: nothing.
#[component]
fn Shield(shield: TapShield) -> impl IntoView {
    view! {
        // A press on it leaves the focus where a dialog has just put it. A finger
        // that comes down on it makes no click at all: one that is still down when
        // the shield goes would click what lies under it.
        <div
            class="tap-shield"
            data-role="tap-shield"
            hidden=move || !shield.is_up()
            on:mousedown=|ev| ev.prevent_default()
            on:touchstart=|ev| ev.prevent_default()
        ></div>
    }
}

/// The name of a control that a part of wstack draws, for the usage log.
pub fn role_of(role: &'static str) -> leptos::attr::any_attribute::AnyAttribute {
    use leptos::attr::any_attribute::IntoAnyAttribute;
    leptos::attr::custom::custom_attribute("data-role", role).into_any_attr()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(said: Option<Said>) -> String {
        said.map_or(String::new(), |said| said.words)
    }

    #[test]
    fn what_is_said_beside_the_key_back_waits_behind_it() {
        let owner = Owner::new();
        owner.set();
        let talk = Talk::default();
        let seen = move || words(talk.said.get_untracked());

        talk.good("Záložka pridaná");
        let deleted = talk.undoable("Zmazané", || ());
        talk.good("Pridané do kázne");
        assert_eq!(seen(), "Zmazané");
        // Another key takes its place at once, and the old one is known no more.
        let moved = talk.undoable("Posunuté", || ());
        talk.withdraw(deleted);
        assert_eq!(seen(), "Posunuté");

        talk.withdraw(moved);
        assert_eq!(seen(), "");
        talk.go_on();
        assert_eq!(seen(), "Pridané do kázne");
        talk.go_on();
        talk.bad("Nepodarilo sa");
        assert_eq!(seen(), "Nepodarilo sa");
        talk.hush();
        assert_eq!(seen(), "");
    }

    #[test]
    fn nothing_that_failed_is_lost_behind_the_key_back() {
        let owner = Owner::new();
        owner.set();
        let talk = Talk::default();
        let seen = move || words(talk.said.get_untracked());

        talk.undoable("Zmazané B", || ());
        // The Späť of A fails while the one of B can still be pressed.
        talk.undo_failed("A sa nevrátilo", || ());
        talk.bad("Kázeň sa neuložila");
        talk.good("Pridané do kázne");
        assert_eq!(seen(), "Zmazané B");
        talk.go_on();
        assert_eq!(seen(), "A sa nevrátilo");
        // It can be tried again, so what comes now waits too.
        talk.good("Uložené");
        assert_eq!(seen(), "A sa nevrátilo");
        // Another deletion takes the place of the key, and the failure comes back.
        talk.undoable("Zmazané C", || ());
        assert_eq!(seen(), "Zmazané C");
        for next in ["A sa nevrátilo", "Kázeň sa neuložila", "Uložené", ""] {
            talk.said.set(None);
            talk.go_on();
            assert_eq!(seen(), next);
        }
    }
}
