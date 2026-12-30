//! A slide of the Bible page, the same on Verše and on Pripravené: black as on
//! the wall, its reference in the foot. In Úprava its texts are fields. An empty
//! slide is a line across the row: it parts two topics and clears the wall.

use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::SlideText;
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::bible::slide_char_count;
use crate::state::bible_grid::is_on_wall;
use crate::utils::dom_attr::bool_attr;

/// The four texts of a slide as they stand in its card, also half-way through an
/// edit.
#[derive(Clone, Copy)]
pub(super) struct CardFields {
    main: RwSignal<String>,
    translation: RwSignal<String>,
    main_ref: RwSignal<String>,
    translation_ref: RwSignal<String>,
}

impl CardFields {
    pub(super) fn new(text: SlideText) -> Self {
        Self {
            main: RwSignal::new(text.bible_main),
            translation: RwSignal::new(text.bible_translation),
            main_ref: RwSignal::new(text.bible_main_reference),
            translation_ref: RwSignal::new(text.bible_translation_reference),
        }
    }

    pub(super) fn text(&self) -> SlideText {
        SlideText {
            bible_main: self.main.get(),
            bible_translation: self.translation.get(),
            bible_main_reference: self.main_ref.get(),
            bible_translation_reference: self.translation_ref.get(),
        }
    }

    pub(super) fn set(&self, text: SlideText) {
        self.main.set(text.bible_main);
        self.translation.set(text.bible_translation);
        self.main_ref.set(text.bible_main_reference);
        self.translation_ref.set(text.bible_translation_reference);
    }

    /// The texts to write into. Of a sermon's slide (`main_only`) only the main
    /// text: the reference and the second language are computed from the sermon,
    /// so they are there to read.
    pub(super) fn written(self, main_only: bool, on_blur: Callback<()>) -> impl IntoView {
        let nothing = if main_only { "Prázdny slajd" } else { "Text" };
        let main = area(
            ("Hlavný text", nothing),
            ("slide-main", "main", "slide-main-edit"),
            self.main,
            on_blur,
        );
        let others = if main_only {
            view! {
                <div class="slide-computed" data-role="slide-computed">
                    <p class="slide-translation">{move || self.translation.get()}</p>
                </div>
            }
            .into_any()
        } else {
            view! {
                {area(
                    ("Preklad", "Preklad"),
                    ("slide-translation", "translation", "slide-translation-edit"),
                    self.translation,
                    on_blur,
                )}
                {line(
                    "Odkaz prekladu",
                    ("slide-ref", "translation-ref", "slide-translation-ref"),
                    self.translation_ref,
                    on_blur,
                )}
            }
            .into_any()
        };
        view! { <div class="slide-face">{main}{others}</div> }
    }

    /// The reference in the foot of a card that is written in.
    pub(super) fn written_reference(self, on_blur: Callback<()>) -> impl IntoView {
        line(
            "Odkaz hlavného textu",
            ("slide-part", "main-ref", "slide-main-ref"),
            self.main_ref,
            on_blur,
        )
    }
}

/// The texts of a card to read.
pub(super) fn face(text: Memo<SlideText>) -> impl IntoView {
    let texts = move || {
        text.with(|text| shown_texts(text.bible_main.clone(), text.bible_translation.clone()))
    };
    view! {
        <div class="slide-face" data-role="slide-trigger-zone">
            {texts}
        </div>
    }
}

/// How many characters its two texts have; more than the limit warns (#828).
pub(super) fn counts(text: Memo<SlideText>, limit: RwSignal<Option<u32>>) -> impl IntoView {
    let count = move |field: &'static str, of: fn(&SlideText) -> &str| {
        count(
            field,
            Memo::new(move |_| text.with(|text| slide_char_count(of(text), limit.get()))),
            limit,
        )
    };
    view! {
        <span class="slide-chars">
            {count("main", |text| &text.bible_main)}
            <Show when=move || text.with(|text| !text.bible_translation.is_empty())>
                {count("translation", |text| &text.bible_translation)}
            </Show>
        </span>
    }
}

/// Whether the wall shows what this card would send.
pub(super) fn is_live(ctx: AppContext, text: Memo<SlideText>) -> Memo<bool> {
    Memo::new(move |_| {
        text.with(|text| {
            let on_air = ctx.on_now.verse;
            let (main, reference) = (&text.bible_main, &text.bible_main_reference);
            on_air.with(|output| is_on_wall(output.as_ref(), main, reference))
        })
    })
}

/// Whether the wall shows this slide.
pub(super) fn shown_now(ctx: AppContext, slide: &BibleSlide) -> bool {
    let on_air = ctx.on_now.verse;
    let (main, reference) = (&slide.bible_main, &slide.bible_main_reference);
    on_air.with(|output| is_on_wall(output.as_ref(), main, reference))
}

/// The two texts as the wall shows them.
fn shown_texts(main: String, translation: String) -> impl IntoView {
    let translation =
        (!translation.is_empty()).then(|| view! { <p class="slide-translation">{translation}</p> });
    view! {
        <p class="slide-main">{main}</p>
        {translation}
    }
}

/// Said in the foot of the slide that is on the wall (the style sheet shows it).
pub(super) fn live_tag() -> impl IntoView {
    view! { <span class="slide-live" data-role="slide-live-tag">"Na stene"</span> }
}

fn count(
    field: &'static str,
    now: Memo<(usize, bool)>,
    limit: RwSignal<Option<u32>>,
) -> impl IntoView {
    let title = move || {
        let (count, is_over) = now.get();
        match limit.get() {
            Some(limit) if is_over => format!("{count} znakov, viac ako limit {limit}"),
            Some(limit) => format!("{count} znakov (limit {limit})"),
            None => format!("{count} znakov"),
        }
    };
    view! {
        <span
            data-role="slide-char-count"
            data-field=field
            data-over=move || bool_attr(now.get().1)
            title=title
        >
            {move || now.get().0}
        </span>
    }
}

/// A field was left, or went with its card: then there is nobody to tell.
fn left(on_blur: Callback<()>) {
    let _ = on_blur.try_run(());
}

/// What was typed into a field or an area.
fn typed(ev: &web_sys::Event) -> Option<String> {
    let target = ev.target()?;
    match target.dyn_into::<web_sys::HtmlTextAreaElement>() {
        Ok(area) => Some(area.value()),
        Err(target) => Some(target.dyn_into::<web_sys::HtmlInputElement>().ok()?.value()),
    }
}

fn area(
    (label, nothing): (&'static str, &'static str),
    (class, field, role): (&'static str, &'static str, &'static str),
    text: RwSignal<String>,
    on_blur: Callback<()>,
) -> impl IntoView {
    view! {
        <textarea
            class=class
            data-field=field
            data-role=role
            aria-label=label
            placeholder=nothing
            rows="2"
            prop:value=move || text.get()
            on:input=move |ev: web_sys::Event| {
                if let Some(value) = typed(&ev) {
                    text.set(value);
                }
            }
            on:blur=move |_| left(on_blur)
        ></textarea>
    }
}

fn line(
    label: &'static str,
    (class, field, role): (&'static str, &'static str, &'static str),
    text: RwSignal<String>,
    on_blur: Callback<()>,
) -> impl IntoView {
    view! {
        <input
            type="text"
            class=class
            data-field=field
            data-role=role
            aria-label=label
            title=label
            placeholder=label
            prop:value=move || text.get()
            on:input=move |ev: web_sys::Event| {
                if let Some(value) = typed(&ev) {
                    text.set(value);
                }
            }
            on:blur=move |_| left(on_blur)
        />
    }
}
