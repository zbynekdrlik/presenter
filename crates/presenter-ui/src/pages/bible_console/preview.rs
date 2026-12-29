//! How the ready passage is doing: it loads, it did not load, it came without
//! its second translation. A phone has no cards of the chapter, so there it is
//! also the slide itself, right under the field: a tap on it shows the verse
//! also when an iPhone's keyboard covers the bar. `data-ready="true"` only while
//! it shows the current target.

use leptos::prelude::*;

use super::{Console, Preview};
use crate::pages::bible_deck::{stand_above_the_keys, VerseCard};
use crate::state::bible_deck::{Card, CardKey};
use crate::utils::dom_attr::bool_attr;

#[component]
pub(in crate::pages) fn ConsolePreview() -> impl IntoView {
    let c = use_ctx!(Console);
    let state = move || c.preview.with(Preview::state);
    let reference = move || {
        c.preview
            .with(|p| p.slide().map(|s| s.bible_main_reference.clone()))
            .unwrap_or_default()
    };
    let part = move || c.part().unwrap_or_default();
    // While the next one loads, the last one stays, dim: on a phone everything
    // below it would jump twice otherwise.
    let card = Memo::new(move |last: Option<&Option<Card>>| {
        c.preview.with(|p| match p {
            Preview::Ready { slides, index, .. } => Some(Card {
                slide: slides.get(*index)?.clone(),
                ready: Some(*index),
            }),
            Preview::Loading { .. } => last.cloned().flatten(),
            _ => None,
        })
    });
    let key = Memo::new(move |_| {
        let of_sermon = c.prepared.with(Option::is_some);
        card.with(|card| Some(CardKey::of(&card.as_ref()?.slide, of_sermon)))
    });
    // What the key sends is seen over it, whole if it can be.
    Effect::new(move |_| {
        key.track();
        if c.phone.get() && c.ready.get() {
            stand_above_the_keys(c.input.with_untracked(String::is_empty));
        }
    });
    let slide = move || {
        key.get().filter(|_| c.phone.get())?;
        Some(view! { <VerseCard card=card /> })
    };
    let body = move || {
        c.preview.with(|p| match p {
            Preview::Ready { warning, .. } => {
                let warning = warning.clone();
                let said = warning.map(|text| {
                    view! { <p class="verse-warning" role="status">{text}</p> }
                });
                said.into_any()
            }
            Preview::Loading { .. } if key.with(Option::is_none) => {
                view! { <p class="verse-status">"Načítavam\u{2026}"</p> }.into_any()
            }
            Preview::Failed { message, .. } => view! {
                <p class="verse-error" data-role="console-preview-error" role="alert">
                    {message.clone()}
                </p>
            }
            .into_any(),
            Preview::Loading { .. } | Preview::Empty => ().into_any(),
        })
    };

    view! {
        <section
            class="verse-ready"
            data-role="console-preview"
            data-state=state
            data-ready=move || bool_attr(c.ready.get())
            data-preview-for=move || c.preview.with(|p| p.key().unwrap_or_default().to_string())
            data-reference=reference
            data-slide-index=move || part().0.to_string()
            data-slide-count=move || part().1.to_string()
            hidden=move || state() == "empty"
        >
            {slide}
            {body}
        </section>
    }
}
