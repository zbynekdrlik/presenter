//! How the ready passage is doing: it loads, it did not load, it came without
//! its second translation. A phone has no cards of the chapter, so there it is
//! also the slide itself, right under the field: a tap on it shows the verse
//! also when an iPhone's keyboard covers the bar. `data-ready="true"` only while
//! it shows the current target.

use leptos::prelude::*;

use super::{Console, Preview};
use crate::pages::bible_deck::VerseCard;
use crate::state::bible_deck::Card;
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
    let card = Memo::new(move |_| {
        c.preview.with(|p| match p {
            Preview::Ready { slides, index, .. } => Some(Card {
                slide: slides.get(*index)?.clone(),
                ready: Some(*index),
            }),
            _ => None,
        })
    });
    let id = Memo::new(move |_| card.with(|card| Some(card.as_ref()?.slide.id)));
    let slide = move || {
        id.get().filter(|_| c.phone.get())?;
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
            Preview::Loading { .. } => {
                view! { <p class="verse-status">"Načítavam\u{2026}"</p> }.into_any()
            }
            Preview::Failed { message, .. } => view! {
                <p class="verse-error" data-role="console-preview-error" role="alert">
                    {message.clone()}
                </p>
            }
            .into_any(),
            Preview::Empty => ().into_any(),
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
