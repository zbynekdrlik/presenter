//! "ČÍSLA A MENÁ" (#852 spec §8.2, the bottom of the right column): the
//! numbers and names of the last few closed sentences
//! (`state::interpreter_strip::numbers_and_names`), shown only when there are
//! some.

use crate::components::interpreter::TranscriptModel;
use crate::state::interpreter_strip::{numbers_and_names, STRIP_SENTENCES};
use leptos::prelude::*;

#[component]
pub fn NumbersStrip(transcript: TranscriptModel) -> impl IntoView {
    let texts = transcript.newest_texts(STRIP_SENTENCES);
    let items = Memo::new(move |_| texts.with(|t| numbers_and_names(t)));
    view! {
        <Show when=move || items.with(|i| !i.is_empty())>
            <section class="interpreter-numbers" data-role="interpreter-numbers">
                <h2 class="interpreter-numbers__title">"ČÍSLA A MENÁ"</h2>
                <p class="interpreter-numbers__items" data-role="interpreter-numbers-items">
                    {move || items.get().join(" · ")}
                </p>
            </section>
        </Show>
    }
}
