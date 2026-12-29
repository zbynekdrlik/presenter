//! "Preklad vety" (#852, owner 07.12 + 08.12.2026): the top of the right
//! column after the interpreter tapped an English word in the transcript —
//! the word, the Slovak translation of the sentence it was said in (Soniox's
//! one-way translation, `state::interpreter_words`), and the English sentence
//! with the tapped word marked. The newest tap is large, up to two older ones
//! below it, dimmed. The card is a slot of the side column: it stays visible
//! while he reads a place (he taps while he listens). Shown only after a tap;
//! its cross empties it. The translation follows the sentence live: an open sentence
//! fills in while the guest speaks, then the closed one keeps it.

use crate::components::icon::{icon, CROSS};
use crate::components::interpreter::{show, TranscriptModel};
use crate::components::talk::Talk;
use crate::state::interpreter_words::{
    mark_tapped, missing_translation_text, remember, TapView, TappedWord,
};
use leptos::html::Section;
use leptos::prelude::*;

/// The taps the card shows (newest first). `Copy` (a signal).
#[derive(Clone, Copy)]
pub struct WordsModel {
    taps: RwSignal<Vec<TappedWord>>,
    card: NodeRef<Section>,
}

impl WordsModel {
    pub fn new() -> Self {
        Self {
            taps: RwSignal::new(Vec::new()),
            card: NodeRef::new(),
        }
    }

    /// The column's tap handler.
    pub fn tap(self, tap: TappedWord) {
        self.taps.update(|taps| remember(taps, tap));
        show(self.card);
    }
}

impl Default for WordsModel {
    fn default() -> Self {
        Self::new()
    }
}

#[component]
pub fn WordCard(model: WordsModel, transcript: TranscriptModel) -> impl IntoView {
    let taps = model.taps;
    let shield = use_ctx!(Talk).shield;
    let close = move |_| {
        shield.raise();
        taps.set(Vec::new());
    };
    view! {
        <Show when=move || taps.with(|t| !t.is_empty())>
            <section class="interpreter-words" data-role="interpreter-words" node_ref=model.card>
                <header class="interpreter-head">
                    <h2>"Preklad vety"</h2>
                    <button type="button" class="ws-button ws-icon interpreter-key" data-role="interpreter-words-clear"
                        aria-label="Zavrieť preklad" on:click=close>{icon(CROSS)}</button>
                </header>
                <ol class="interpreter-words__list">
                    <For each=move || taps.get() key=|tap| tap.key let:tap>
                        <WordRow tap=tap transcript=transcript />
                    </For>
                </ol>
            </section>
        </Show>
    }
}

#[component]
fn WordRow(tap: TappedWord, transcript: TranscriptModel) -> impl IntoView {
    let tap = StoredValue::new(tap);
    let view_now = Memo::new(move |_| tap.with_value(|tap| transcript.tap_view(tap)));
    let state = move || {
        view_now.with(|v| match (&v.translation, v.open) {
            (Some(_), false) => "done",
            (Some(_), true) => "open",
            (None, true) => "pending",
            (None, false) => "none",
        })
    };
    view! {
        <li class="interpreter-word" data-role="interpreter-word" data-state=state>
            <p class="interpreter-word__en">{tap.with_value(|t| t.word.clone())}</p>
            <p class="interpreter-word__sk" data-role="interpreter-word-sk">
                {move || view_now.with(sk_text)}
            </p>
            <p class="interpreter-word__sentence" data-role="interpreter-word-sentence">
                {move || view_now.with(|v| tap.with_value(|t| english_with_mark(v, t)))}
            </p>
        </li>
    }
}

fn sk_text(view: &TapView) -> String {
    view.translation
        .clone()
        .unwrap_or_else(|| missing_translation_text(view.open).to_string())
}

/// The English sentence with the tapped word in `<mark>` — only when the
/// word at the tapped position is still that word (no guessed mark).
fn english_with_mark(view: &TapView, tap: &TappedWord) -> AnyView {
    mark_tapped(&view.english, tap.word_start, &tap.word)
        .into_iter()
        .map(|(run, marked)| {
            let run = run.to_owned();
            if marked {
                view! { <mark class="interpreter-word__mark" data-role="interpreter-word-mark">{run}</mark> }
                    .into_any()
            } else {
                run.into_any()
            }
        })
        .collect_view()
        .into_any()
}
