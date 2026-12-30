//! The reader's own questions about a place (#1101): the box, the answers with
//! "Zapracovať do informácií o mieste", and the answers that already are part
//! of the information, shown inside the article.

use presenter_api::study::sheets::Reader;
use presenter_api::study::stories::{
    AskQuestion, DropQuestion, Keep, KeepQuestion, Question, ReadQuestions,
};
use std::future::Future;

use leptos::prelude::*;
use presenter_core::bible::place_story::{
    clean_question, PlaceQuestion, QuestionList, StoryStatus, MAX_QUESTION,
};
use presenter_core::bible::text_refs::TextLink;

use super::place_article::{paragraphs, sources_view};
use crate::api::call::call;
use crate::api::ApiError;
use crate::state::study_place_story::{poll_delay_ms, MAX_POLLS};

/// So many answers are shown at once, the newest first.
const SHOWN: usize = 3;

/// The first read is tried so many times before the sheet says it failed.
const FIRST_READS: u32 = 3;

/// The questions of the open sheet.
#[derive(Clone, Copy)]
pub(super) struct Questions {
    place: StoredValue<String>,
    reader: StoredValue<String>,
    held: RwSignal<Option<QuestionList>>,
    /// One reading loop at a time.
    following: StoredValue<bool>,
    /// Counts the changes sent and answered: a read that crossed one is old.
    changes: StoredValue<u32>,
    refusal: RwSignal<Option<String>>,
    sending: RwSignal<bool>,
    /// The reading ended without the answer: offer to look again.
    stalled: RwSignal<bool>,
    /// An answer just went into the article above: say where it is.
    moved: RwSignal<bool>,
    draft: RwSignal<String>,
    /// "Staršie otázky" was opened.
    all: RwSignal<bool>,
}

impl Questions {
    /// Read the place's questions; `reader` = the translation being read.
    pub(super) fn open(place: &str, reader: &str) -> Self {
        let questions = Self {
            place: StoredValue::new(place.to_string()),
            reader: StoredValue::new(reader.to_string()),
            held: RwSignal::new(None),
            following: StoredValue::new(false),
            changes: StoredValue::new(0),
            refusal: RwSignal::new(None),
            sending: RwSignal::new(false),
            stalled: RwSignal::new(false),
            moved: RwSignal::new(false),
            draft: RwSignal::new(String::new()),
            all: RwSignal::new(false),
        };
        questions.follow();
        questions
    }

    /// The first read is over (well or not).
    pub(super) fn settled(self) -> bool {
        self.held.with(Option::is_some) || self.stalled.get()
    }

    /// What Back must bring back: the unsent text and "Staršie otázky".
    pub(super) fn left(self) -> (String, bool) {
        (self.draft.get_untracked(), self.all.get_untracked())
    }

    pub(super) fn restore(self, (draft, all): (String, bool)) {
        self.draft.set(draft);
        self.all.set(all);
    }

    fn names(self) -> Option<(String, String)> {
        Some((self.place.try_get_value()?, self.reader.try_get_value()?))
    }

    fn change(self) {
        let _ = self.changes.try_update_value(|changes| *changes += 1);
    }

    /// Read the list, again while a job looks for an answer. Ends when the
    /// sheet is gone.
    fn follow(self) {
        if self.following.try_get_value() != Some(false) {
            return;
        }
        self.following.set_value(true);
        self.stalled.set(false);
        leptos::task::spawn_local(async move {
            let done = self.read_until_answered().await;
            let _ = self
                .following
                .try_update_value(|following| *following = false);
            let _ = self.stalled.try_set(!done);
        });
    }

    /// `false` = gave up: no first list, or an answer that did not come.
    async fn read_until_answered(self) -> bool {
        for attempt in 0..MAX_POLLS {
            let (Some((place, reader)), Some(asked_at)) =
                (self.names(), self.changes.try_get_value())
            else {
                return true;
            };
            let answer = call(ReadQuestions, place, Reader::of(&reader)).await;
            // A change was sent or answered meanwhile: this list is old.
            let current = self.changes.try_get_value() == Some(asked_at);
            match answer {
                Ok(list) if current => {
                    let running = is_running(&list);
                    if self.held.try_set(Some(list)).is_some() || !running {
                        return true;
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    let Some(read) = self.held.try_with_untracked(Option::is_some) else {
                        return true;
                    };
                    if !read && attempt + 1 >= FIRST_READS {
                        return false;
                    }
                }
            }
            gloo_timers::future::TimeoutFuture::new(poll_delay_ms(attempt)).await;
        }
        false
    }

    /// Send a change; its answer is the new list, or why it was refused.
    /// `failed` says what was not done.
    async fn send(
        self,
        failed: &str,
        change: impl Future<Output = Result<QuestionList, ApiError>>,
    ) -> bool {
        self.change();
        let _ = self.sending.try_set(true);
        let _ = self.moved.try_set(false);
        let answer = change.await;
        self.change();
        let _ = self.sending.try_set(false);
        match answer {
            Ok(list) => {
                let running = is_running(&list);
                let _ = self.refusal.try_set(None);
                let gone = self.held.try_set(Some(list)).is_some();
                if running && !gone {
                    self.follow();
                }
                true
            }
            Err(err) => {
                let _ = self.refusal.try_set(Some(err.told(failed)));
                false
            }
        }
    }

    /// Ask; `replaces` = the failed question this one stands for.
    fn ask(self, question: String, replaces: Option<i32>) {
        let Some((place, reader)) = self.names() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let ask = Question {
                question: question.clone(),
                replaces,
                translation: Some(reader),
            };
            let sent = self
                .send("Otázka sa neodoslala", call(AskQuestion, place, ask))
                .await;
            // Only what was sent goes: the reader may have typed on meanwhile.
            let same = self.draft.try_with_untracked(|draft| *draft == question);
            if sent && same == Some(true) {
                let _ = self.draft.try_set(String::new());
            }
        });
    }

    fn keep(self, id: i32, kept: bool) {
        let Some((place, reader)) = self.names() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let ask = Keep {
                kept,
                translation: Some(reader),
            };
            let done = self
                .send("Odpoveď sa neuložila", call(KeepQuestion, (place, id), ask))
                .await;
            let _ = self.moved.try_set(done && kept);
        });
    }

    fn remove(self, id: i32) {
        let Some((place, reader)) = self.names() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let ask = Reader::of(&reader);
            self.send("Otázka sa nezmazala", call(DropQuestion, (place, id), ask))
                .await;
        });
    }

    fn list(self, kept: bool) -> Memo<Vec<PlaceQuestion>> {
        Memo::new(move |_| {
            self.held.with(|held| {
                held.iter()
                    .flat_map(|list| &list.questions)
                    .filter(|question| question.kept == kept)
                    .cloned()
                    .collect()
            })
        })
    }
}

fn is_running(list: &QuestionList) -> bool {
    list.questions
        .iter()
        .any(|question| question.state == StoryStatus::Running)
}

fn answer_view(question: &PlaceQuestion, open: Callback<TextLink>) -> impl IntoView {
    question.answer.as_ref().map(|answer| {
        view! {
            <h4>{answer.heading.clone()}</h4>
            {paragraphs(&answer.text, &question.links, open)}
            {sources_view(&answer.sources, "place-question-source")}
        }
    })
}

/// The answers that are part of the place's information (inside the article).
pub(super) fn added_view(questions: Questions, open: Callback<TextLink>) -> impl IntoView {
    let kept = questions.list(true);
    move || {
        kept.get()
            .iter()
            .map(|question| {
                let id = question.id;
                view! {
                    <div data-role="place-added">
                        {answer_view(question, open)}
                        <p class="study-place__ai">
                            {format!("Doplnila AI na otázku: {} ", question.question)}
                            <button
                                type="button"
                                class="ws-button ws-quiet study-link"
                                data-role="place-added-remove"
                                disabled=move || questions.sending.get()
                                on:click=move |_| questions.keep(id, false)
                            >
                                "Odobrať"
                            </button>
                        </p>
                    </div>
                }
            })
            .collect_view()
    }
}

fn card(questions: Questions, question: &PlaceQuestion, open: Callback<TextLink>) -> impl IntoView {
    let id = question.id;
    let busy = move || questions.sending.get();
    let drop = view! {
        <button
            type="button"
            class="ws-button"
            data-role="place-question-drop"
            disabled=busy
            on:click=move |_| questions.remove(id)
        >
            "Zahodiť"
        </button>
    };
    let body = match question.state {
        StoryStatus::Running => view! {
            <p class="study-place__busy" data-role="place-question-running">
                <span class="study-place__spin"></span>"Hľadám odpoveď\u{2026}"
            </p>
        }
        .into_any(),
        StoryStatus::Ready => view! {
            {answer_view(question, open)}
            <p class="study-place__ai">"Odpovedala AI, môže obsahovať chyby."</p>
            <div class="study-ask__buttons">
                <button
                    type="button"
                    class="ws-button ws-main"
                    data-role="place-question-keep"
                    disabled=busy
                    on:click=move |_| questions.keep(id, true)
                >
                    "Zapracovať do informácií o mieste"
                </button>
                {drop}
            </div>
        }
        .into_any(),
        StoryStatus::Failed => {
            let again = question.question.clone();
            view! {
                <p class="study-place__warning" role="alert">{question.error.clone()}</p>
                <div class="study-ask__buttons">
                    <button
                        type="button"
                        class="ws-button"
                        data-role="place-question-retry"
                        disabled=busy
                        on:click=move |_| questions.ask(again.clone(), Some(id))
                    >
                        "Skúsiť znova"
                    </button>
                    {drop}
                </div>
            }
            .into_any()
        }
    };
    view! {
        <article class="study-ask__card" data-role="place-question" data-question-state=question.state.as_str()>
            <p class="study-ask__question">{question.question.clone()}</p>
            {body}
        </article>
    }
}

/// The box and the answers that are not part of the information (yet).
#[component]
pub(super) fn PlaceQuestions(questions: Questions, open: Callback<TextLink>) -> impl IntoView {
    let (draft, all) = (questions.draft, questions.all);
    // No box where this site answers no questions.
    let allowed = Memo::new(move |_| {
        questions
            .held
            .with(|held| held.as_ref().is_some_and(|list| list.allowed))
    });
    let waiting = questions.list(false);
    let empty = move || draft.with(|text| clean_question(text).is_none());
    let send = move || {
        if !empty() && !questions.sending.get_untracked() {
            questions.ask(draft.get_untracked(), None);
        }
    };
    let cards = move || {
        let limit = if all.get() { usize::MAX } else { SHOWN };
        waiting.with(|list| {
            list.iter()
                .rev()
                .take(limit)
                .map(|question| card(questions, question, open))
                .collect_view()
        })
    };
    let older = move || {
        let hidden = waiting.with(Vec::len).saturating_sub(SHOWN);
        (hidden > 0 && !all.get()).then(|| {
            view! {
                <button
                    type="button"
                    class="ws-button ws-quiet study-link"
                    data-role="place-questions-older"
                    on:click=move |_| all.set(true)
                >
                    {format!("Staršie otázky ({hidden})")}
                </button>
            }
        })
    };
    view! {
        <Show when=move || questions.stalled.get()>
            <p class="study-place__warning" data-role="place-questions-stalled" role="alert">
                "Otázky k miestu sa nepodarilo načítať. "
                <button
                    type="button"
                    class="ws-button ws-quiet study-link"
                    on:click=move |_| questions.follow()
                >
                    "Skontrolovať znova"
                </button>
            </p>
        </Show>
        <Show when=move || allowed.get()>
            <section class="study-place__section study-place__article" data-role="place-ask">
                <h3 class="study-place__label">"Opýtať sa na toto miesto"</h3>
                <form
                    class="study-ask__form"
                    on:submit=move |ev| {
                        ev.prevent_default();
                        send();
                    }
                >
                    <textarea
                        class="ws-field study-ask__text"
                        data-role="place-question-text"
                        rows="2"
                        maxlength=MAX_QUESTION.to_string()
                        aria-label="Otázka o tomto mieste"
                        placeholder="Čo ťa ešte zaujíma?"
                        prop:value=move || draft.get()
                        on:input=move |ev| draft.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" && !ev.shift_key() && !ev.is_composing() {
                                ev.prevent_default();
                                send();
                            }
                        }
                    ></textarea>
                    <button
                        type="submit"
                        class="ws-button ws-main"
                        data-role="place-question-ask"
                        disabled=move || empty() || questions.sending.get()
                    >
                        "Opýtať sa AI"
                    </button>
                </form>
                {move || questions.refusal.get().map(|reason| view! {
                    <p class="study-place__warning" data-role="place-question-refused" role="alert">{reason}</p>
                })}
                {move || questions.moved.get().then(|| view! {
                    <p class="study-ask__moved" data-role="place-question-moved" role="status">
                        "Zapracované, nájdeš to vyššie v informáciách o mieste."
                    </p>
                })}
                {cards}
                {older}
            </section>
        </Show>
    }
}
