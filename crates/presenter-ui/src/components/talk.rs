//! What a page says to whoever works on it, and what it asks them. A page has
//! it once: [`Talk`] in its context and [`TalkParts`] at its end.
//!
//! The question is ours, not the browser's: a browser's own one stops the whole
//! page while it is open, and with it the live line of the hall.

use leptos::prelude::*;
use wstack_look::page::{Dialog, How, Message, Said};

use crate::utils::dom_attr::bool_attr;

#[derive(Clone, Copy, Default)]
pub struct Talk {
    said: RwSignal<Option<Said>>,
    question: RwSignal<Option<Question>>,
    name: RwSignal<Option<NameWanted>>,
    /// What is written in the field of the name.
    typed: RwSignal<String>,
}

#[derive(Clone)]
struct Question {
    words: String,
    /// What else is to be known before the answer.
    more: &'static str,
    /// On the key that does it.
    yes: &'static str,
    then: Callback<()>,
}

#[derive(Clone)]
struct NameWanted {
    title: &'static str,
    then: Callback<String>,
}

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

    fn say(self, how: How, words: impl Into<String>) {
        self.said.set(Some(Said::new(how, words)));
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
        more: &'static str,
        yes: &'static str,
        then: impl Fn() + Send + Sync + 'static,
    ) {
        self.question.set(Some(Question {
            words: words.into(),
            more,
            yes,
            then: Callback::new(move |()| then()),
        }));
    }

    /// `then` gets the name that was written, never an empty one.
    pub fn ask_name(
        self,
        title: &'static str,
        now: &str,
        then: impl Fn(String) + Send + Sync + 'static,
    ) {
        self.typed.set(now.to_string());
        self.name.set(Some(NameWanted {
            title,
            then: Callback::new(then),
        }));
    }

    /// Whether it waits for an answer: the keys of the page are not for it then.
    pub fn is_asking(self) -> bool {
        self.question.with_untracked(Option::is_some) || self.name.with_untracked(Option::is_some)
    }
}

#[component]
pub fn TalkParts() -> impl IntoView {
    let talk = use_ctx!(Talk);
    let Talk {
        said,
        question,
        name,
        typed,
    } = talk;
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

    let answered = move |_| {
        let asked = question.get_untracked();
        question.set(None);
        if let Some(asked) = asked {
            asked.then.run(());
        }
    };
    let named = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let written = typed.with_untracked(|typed| typed.trim().to_string());
        if written.is_empty() {
            return;
        }
        let wanted = name.get_untracked();
        name.set(None);
        if let Some(wanted) = wanted {
            wanted.then.run(written);
        }
    };
    let cross = |role: &'static str| vec![role_of(role)];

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
            {move || {
                let more = question.with(|one| one.as_ref().map_or("", |one| one.more));
                (!more.is_empty()).then(|| view! { <p>{more}</p> })
            }}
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
                    // Enter held on the key that asked is no answer.
                    on:keydown=move |ev| if ev.repeat() { ev.prevent_default() }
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
                        data-role="name-field"
                        data-ws-first=""
                        autocomplete="off"
                        required
                        maxlength="160"
                        prop:value=typed
                        on:input=move |ev| typed.set(event_target_value(&ev))
                    />
                </label>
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
        <Message
            said=said
            attr:data-role="toast"
            attr:data-visible=move || bool_attr(said.with(Option::is_some))
            attr:data-variant=variant
        />
    }
}

/// The name of a control that a part of wstack draws, for the usage log.
pub fn role_of(role: &'static str) -> leptos::attr::any_attribute::AnyAttribute {
    use leptos::attr::any_attribute::IntoAnyAttribute;
    leptos::attr::custom::custom_attribute("data-role", role).into_any_attr()
}
