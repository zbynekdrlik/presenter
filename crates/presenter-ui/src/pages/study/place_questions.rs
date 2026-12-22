//! The reader's own questions about a place (#1101): the box, the answers with
//! "Zapracovať do informácií o mieste", and the answers that already are part
//! of the information, shown inside the article.

use leptos::prelude::*;
use presenter_core::bible::place_story::{PlaceQuestion, StoryStatus, MAX_QUESTION};
use presenter_core::bible::text_refs::TextLink;

use super::place_article::{paragraphs, sources_view};
use super::study_error;
use crate::api::study::{ask_question, drop_question, keep_question, load_questions};
use crate::api::ApiError;
use crate::state::study_place_story::{poll_delay_ms, MAX_POLLS};

/// So many answers are shown at once, the newest first.
const SHOWN: usize = 3;

/// The questions of the open sheet.
#[derive(Clone, Copy)]
pub(super) struct Questions {
    place: StoredValue<String>,
    reader: StoredValue<String>,
    held: RwSignal<Option<Vec<PlaceQuestion>>>,
    /// One reading loop at a time.
    following: StoredValue<bool>,
    refusal: RwSignal<Option<String>>,
    sending: RwSignal<bool>,
    /// An answer just went into the article above: say where it is.
    moved: RwSignal<bool>,
}

impl Questions {
    /// Read the place's questions; `reader` = the translation being read.
    pub(super) fn open(place: &str, reader: &str) -> Self {
        let questions = Self {
            place: StoredValue::new(place.to_string()),
            reader: StoredValue::new(reader.to_string()),
            held: RwSignal::new(None),
            following: StoredValue::new(false),
            refusal: RwSignal::new(None),
            sending: RwSignal::new(false),
            moved: RwSignal::new(false),
        };
        questions.follow();
        questions
    }

    /// The first read is over (well or not).
    pub(super) fn settled(self) -> bool {
        self.held.with(Option::is_some)
    }

    fn names(self) -> Option<(String, String)> {
        Some((self.place.try_get_value()?, self.reader.try_get_value()?))
    }

    /// Read the list, again while a job looks for an answer. Ends when the
    /// sheet is gone.
    fn follow(self) {
        if self.following.try_get_value() != Some(false) {
            return;
        }
        self.following.set_value(true);
        leptos::task::spawn_local(async move {
            for attempt in 0..MAX_POLLS {
                let Some((place, reader)) = self.names() else {
                    return;
                };
                let running = match load_questions(&place, &reader).await {
                    Ok(list) => {
                        let running = list.iter().any(|q| q.state == StoryStatus::Running);
                        if self.held.try_set(Some(list)).is_some() {
                            return;
                        }
                        running
                    }
                    // A blip while an answer is awaited: ask again. At the
                    // first read the box works without the older answers.
                    Err(_) => match self.held.try_with_untracked(Option::is_some) {
                        Some(true) => true,
                        Some(false) => {
                            self.held.set(Some(Vec::new()));
                            false
                        }
                        None => return,
                    },
                };
                if !running {
                    break;
                }
                gloo_timers::future::TimeoutFuture::new(poll_delay_ms(attempt)).await;
            }
            let _ = self
                .following
                .try_update_value(|following| *following = false);
        });
    }

    /// Take a change's answer (the new list), or say why it was refused.
    fn take(self, answer: Result<Vec<PlaceQuestion>, ApiError>) -> bool {
        let _ = self.sending.try_set(false);
        match answer {
            Ok(list) => {
                let _ = self.refusal.try_set(None);
                let _ = self.held.try_set(Some(list));
                self.follow();
                true
            }
            Err(err) => {
                let _ = self.refusal.try_set(Some(study_error(&err)));
                false
            }
        }
    }

    /// Ask; `replaces` = a failed question this one stands for. `draft` is
    /// emptied only once the server took the question.
    fn ask(self, question: String, replaces: Option<i32>, draft: Option<RwSignal<String>>) {
        let Some((place, reader)) = self.names() else {
            return;
        };
        self.sending.set(true);
        self.moved.set(false);
        leptos::task::spawn_local(async move {
            let mut answer = ask_question(&place, &reader, &question).await;
            if let (Ok(_), Some(failed)) = (&answer, replaces) {
                answer = drop_question(&place, &reader, failed).await;
            }
            if self.take(answer) {
                if let Some(draft) = draft {
                    let _ = draft.try_set(String::new());
                }
            }
        });
    }

    fn keep(self, id: i32, kept: bool) {
        let Some((place, reader)) = self.names() else {
            return;
        };
        self.sending.set(true);
        leptos::task::spawn_local(async move {
            let done = self.take(keep_question(&place, &reader, id, kept).await);
            let _ = self.moved.try_set(done && kept);
        });
    }

    fn remove(self, id: i32) {
        let Some((place, reader)) = self.names() else {
            return;
        };
        self.sending.set(true);
        leptos::task::spawn_local(async move {
            self.take(drop_question(&place, &reader, id).await);
        });
    }

    fn list(self, kept: bool) -> Memo<Vec<PlaceQuestion>> {
        Memo::new(move |_| {
            self.held.with(|held| {
                held.iter()
                    .flatten()
                    .filter(|question| question.kept == kept)
                    .cloned()
                    .collect()
            })
        })
    }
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
                    <div class="study-place__added" data-role="place-added">
                        {answer_view(question, open)}
                        <p class="study-place__ai">
                            {format!("\u{2726} Doplnila AI na otázku: {} ", question.question)}
                            <button
                                type="button"
                                class="study-place__plain"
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
            class="study-button"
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
            <p class="study-place__ai">"\u{2726} Odpovedala AI · môže obsahovať chyby"</p>
            <div class="study-ask__buttons">
                <button
                    type="button"
                    class="study-button study-button--primary"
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
                        class="study-button"
                        data-role="place-question-retry"
                        disabled=busy
                        on:click=move |_| questions.ask(again.clone(), Some(id), None)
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
pub(super) fn PlaceQuestions(
    questions: Questions,
    /// This site makes no stories: no box.
    #[prop(into)]
    off: Signal<bool>,
    open: Callback<TextLink>,
) -> impl IntoView {
    let draft = RwSignal::new(String::new());
    let all = RwSignal::new(false);
    let waiting = questions.list(false);
    let empty = move || draft.with(|text| text.trim().is_empty());
    let send = move || {
        if !empty() && !questions.sending.get_untracked() {
            questions.ask(draft.get_untracked(), None, Some(draft));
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
                    class="study-place__plain"
                    data-role="place-questions-older"
                    on:click=move |_| all.set(true)
                >
                    {format!("Staršie otázky ({hidden})")}
                </button>
            }
        })
    };
    view! {
        <Show when=move || !off.get()>
            <section class="study-place__section study-place__article study-ask" data-role="place-ask">
                <h3 class="study-place__label">"Opýtať sa na toto miesto"</h3>
                <form
                    class="study-ask__form"
                    on:submit=move |ev| {
                        ev.prevent_default();
                        send();
                    }
                >
                    <textarea
                        class="study-ask__text"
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
                        class="study-button study-button--primary"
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
                        "\u{2713} Zapracované \u{2014} nájdeš to vyššie v informáciách o mieste."
                    </p>
                })}
                {cards}
                {older}
            </section>
        </Show>
    }
}
