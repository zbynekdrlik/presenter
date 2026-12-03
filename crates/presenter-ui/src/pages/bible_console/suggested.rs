//! "Návrhy AI" (#852 C4, spec §7.4): the verses heard from the mics, newest
//! first, shared by every device (`AppContext::bible_suggestions`, fed by
//! `LiveEvent::BibleSuggestions` and re-read on every connect). A tap only
//! PREVIEWS in the console's main translation; only ZOBRAZIŤ sends to the
//! wall — nothing is ever shown by itself. Hidden only while empty: the
//! operator is typing a verse exactly when the hint helps (#1024, owner
//! 2.12.2026), so text in the field never hides it.

use leptos::prelude::*;
use presenter_core::listen::detect::suggestions::SuggestionDto;

use super::{Console, Picked, Preview};
use crate::state::bible_console_step::rebase;
use crate::state::bible_console_suggested::{
    heard_line, suggestion_key, suggestion_target, NUMBERING_NOTE,
};
use crate::state::AppContext;

#[component]
pub(super) fn SuggestedSection(console: Console) -> impl IntoView {
    let c = console;
    let items = use_ctx!(AppContext).bible_suggestions;
    let visible = move || items.with(|i| !i.is_empty());
    view! {
        <Show when=visible>
            <section class="console-suggested" data-role="console-suggested">
                <h3 class="console-suggested__heading">"Návrhy AI"</h3>
                <For
                    each=move || items.get()
                    key=suggestion_key
                    children=move |item| suggestion_card(c, item)
                />
            </section>
        </Show>
    }
}

fn suggestion_card(c: Console, item: SuggestionDto) -> impl IntoView {
    let target = suggestion_target(&item);
    let code = target.book.code.clone();
    let segment = target.segment;
    let selected = Memo::new(move |_| {
        c.prepared.with(Option::is_none)
            && c.target.with(|now| {
                now.as_ref()
                    .is_some_and(|now| now.book.code == code && now.segment == segment)
            })
    });
    let translation = item.translation_code.clone();
    let label = item.label.clone();
    let ctx = use_ctx!(AppContext);
    let on_tap = move |_| {
        // A show on its way moves on from the preview when it lands (as ◀ / ▶).
        if c.showing.get_untracked() {
            return;
        }
        // The browser's main translation lacks this verse: say why, keep the
        // preview. In the label's own translation, or while books load, it stands.
        let foreign = c
            .main
            .with_untracked(|main| main.as_ref().is_some_and(|main| *main != translation));
        if foreign && c.structure.with_untracked(|s| rebase(&target, s)).is_none() {
            ctx.show_toast(&format!("Tento preklad verš {label} nemá"), "error");
            return;
        }
        c.prepared.set(None);
        c.after_show.set(false);
        c.at_end.set(false);
        c.picked.set(Some(Picked {
            input: c.input.get_untracked(),
            main: Some(translation.clone()),
            target: target.clone(),
        }));
        let key = c.target_key.get_untracked();
        c.preview.update(|p| {
            if let Preview::Ready {
                key: loaded, index, ..
            } = p
            {
                if key.as_deref() == Some(loaded.as_str()) {
                    *index = 0;
                }
            }
        });
    };
    let confidence = format!("{:?}", item.confidence).to_lowercase();
    let shown = item.already_shown;
    let numbering = item.numbering_may_differ;
    view! {
        <button
            type="button"
            class="console-row console-suggestion"
            class:console-suggestion--shown=shown
            data-role="console-suggestion"
            data-book-code=item.book_code.clone()
            data-chapter=item.chapter.to_string()
            data-confidence=confidence
            data-already-shown=if shown { "true" } else { "false" }
            aria-pressed=move || if selected.get() { "true" } else { "false" }
            on:click=on_tap
        >
            <span class="console-row__label">{item.label.clone()}</span>
            <Show when=move || shown>
                <span class="console-suggestion__mark">"už bolo na stene"</span>
            </Show>
            <small class="console-row__detail" data-role="console-suggestion-heard">
                {heard_line(&item)}
            </small>
            <Show when=move || numbering>
                <small class="console-suggestion__note" data-role="console-suggestion-numbering">
                    {NUMBERING_NOTE}
                </small>
            </Show>
        </button>
    }
}
