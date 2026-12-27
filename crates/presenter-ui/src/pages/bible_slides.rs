use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::SlideText;
use presenter_api::bible::wall::{ReadBroadcast, ShowSlide};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::api::ApiError;
use crate::components::slide_columns::SlideColumnsControl;
use crate::pages::bible_controls::SelectionControls;
use crate::pages::bible_prepared_slides::{Cards, PreparedSlides};
use crate::state::bible::{slide_char_count, BibleState};
use crate::state::bible_console::trigger_request;
use crate::state::bible_grid::{is_on_wall, passage_title, slide_caption};
use crate::state::AppContext;

// ---------------------------------------------------------------------------
// Slides column
// ---------------------------------------------------------------------------

#[component]
pub fn BibleSlidesColumn() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let bible_tab = bs.bible_tab;
    let phone = use_ctx!(AppContext).phone_shell;
    let title = worktop_title(&bs);

    view! {
        <section
            class="operator__slides-column operator__slides-column--minimal"
            data-role="slides-column"
        >
            // #875 mockup v3 section 3: on a desktop this row is the work
            // area's top, as on Piesne — the loaded passage (or the open
            // presentation) bold on the left, the controls and "Snímok v
            // riadku − N +" on the right. The phone keeps its "+" and stepper.
            <div class="operator__slides-toolbar operator__slides-toolbar--minimal operator__worktop operator__worktop--bible">
                <Show when=move || !phone.get()>
                    <span class="operator__worktop-title" data-role="bible-worktop-title">
                        {move || title.get()}
                    </span>
                </Show>
                // On a desktop "+ Snímka" goes into the open prepared
                // presentation, so it is offered on the Prepared tab only.
                <Show when=move || phone.get() || bible_tab.with(|t| t == "prepared")>
                    <AddEmptySlideButton />
                </Show>
                // Multi-select + add to a prepared presentation, over the grid
                // they act on (spec section 7.1: desktop only, until #851); not
                // over an empty grid, where there is nothing to select (#875).
                <Show when=move || {
                    !phone.get()
                        && bible_tab.with(|t| t == "live")
                        && bs.slides.with(|slides| !slides.is_empty())
                }>
                    <div class="bible__selection" data-role="bible-selection">
                        <SelectionControls />
                    </div>
                </Show>
                <SlideColumnsControl />
            </div>
            <div class="operator__slides" data-role="slides">
                {move || {
                    if bible_tab.with(|tab| tab == "prepared") {
                        view! { <PreparedSlides /> }.into_any()
                    } else {
                        view! { <LiveSlides /> }.into_any()
                    }
                }}
            </div>
        </section>
    }
}

/// The work area's title: the loaded passage with its translations on the
/// Live tab ("Ján 3:16-18 · SEB + KJV"), the open presentation's name on the
/// Prepared tab; empty while there is nothing to name.
fn worktop_title(bs: &BibleState) -> Memo<String> {
    let bs = *bs;
    Memo::new(move |_| {
        if bs.bible_tab.with(|t| t == "prepared") {
            let Some(id) = bs.active_presentation_id.get() else {
                return String::new();
            };
            return bs.presentations.with(|list| {
                list.iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default()
            });
        }
        let main = bs.selected_translation.get();
        let secondary = bs.secondary_translation.get();
        bs.slides
            .with(|slides| passage_title(slides, main.as_deref(), secondary.as_deref()))
            .unwrap_or_default()
    })
}

#[component]
fn AddEmptySlideButton() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let phone = ctx.phone_shell;

    let on_click = move |_| {
        if bs.active_presentation_id.with_untracked(Option::is_none) {
            ctx.show_toast("Najprv vyber prezentáciu", "error");
            return;
        }
        Cards::new(bs, ctx).add_empty(None);
    };

    view! {
        // Desktop: the Piesne "+ Snímka" button of the title row (#875 v3).
        <button
            type="button"
            class=move || {
                if phone.get() {
                    "operator__slides-add operator__list-action"
                } else {
                    "operator__slides-add operator__worktop-add"
                }
            }
            data-role="add-empty-slide"
            title="Pridať prázdnu snímku do otvorenej prezentácie"
            on:click=on_click
        >{move || if phone.get() { "+" } else { "+ Snímka" }}</button>
    }
}

#[component]
fn LiveSlides() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let slides = bs.slides;

    view! {
        {move || {
            let slide_list = slides.get();
            if slide_list.is_empty() {
                view! {
                    <p class="operator__slides-empty">"Načítaj verše a zobrazia sa tu snímky."</p>
                }.into_any()
            } else {
                slide_list.into_iter().enumerate().map(|(index, slide)| {
                    view! { <LiveSlideCard slide=slide index=index /> }
                }).collect_view().into_any()
            }
        }}
    }
}

/// #828: the small character-count badge of one slide text; warning-coloured
/// (`data-over="true"`) when the count is over the Bible character limit.
fn char_count_badge(field: &'static str, text: &str, limit: u32) -> impl IntoView {
    let (count, over) = slide_char_count(text, limit);
    let title = if over {
        format!("{count} znakov, viac ako limit {limit}")
    } else {
        format!("{count} znakov (limit {limit})")
    };
    view! {
        <span
            class="operator__slide-chars"
            class:operator__slide-chars--over=over
            data-role="slide-char-count"
            data-field=field
            data-over=if over { "true" } else { "false" }
            title=title
        >
            {count}
        </span>
    }
}

/// Render the slide body content (shared between live and prepared cards).
/// Bible slides have 4 fields: Main, Translation, Main Reference, Translation Reference.
/// Group is a worship field — not used here. `limit` is the Bible character
/// limit the count badges compare against (#828).
fn slide_body_view(text: SlideText, limit: u32) -> impl IntoView {
    let SlideText {
        bible_main: main,
        bible_translation: trans,
        bible_main_reference: main_ref,
        bible_translation_reference: trans_ref,
    } = text;
    let main_badge = char_count_badge("main", &main, limit);
    let translation_badge =
        (!trans.is_empty()).then(|| char_count_badge("translation", &trans, limit));
    view! {
        <section class="operator__slide-bodies operator__slide-bodies--bible">
            <div class="operator__slide-char-counts">{main_badge}{translation_badge}</div>
            <div class="operator__slide-text operator__slide-text--main">{main}</div>
            {if !trans.is_empty() {
                Some(view! {
                    <div class="operator__slide-text operator__slide-text--translation operator__slide-text--secondary">{trans}</div>
                })
            } else {
                None
            }}
            {if !main_ref.is_empty() || !trans_ref.is_empty() {
                Some(view! {
                    <footer class="operator__slide-footer">
                        {if !main_ref.is_empty() {
                            Some(view! { <span class="operator__slide-reference">{main_ref}</span> })
                        } else {
                            None
                        }}
                        {if !trans_ref.is_empty() {
                            Some(view! { <span class="operator__slide-reference operator__slide-reference--secondary">{trans_ref}</span> })
                        } else {
                            None
                        }}
                    </footer>
                })
            } else {
                None
            }}
        </section>
    }
}

/// The four texts of a card as they stand in it, also half-way through an edit.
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

    /// Whether the wall shows what this card would send.
    pub(super) fn on_wall(self, ctx: &AppContext) -> Memo<bool> {
        let on_air = ctx.active_bible_slide;
        Memo::new(move |_| {
            let (main, main_ref) = (self.main.get(), self.main_ref.get());
            on_air.with(|output| is_on_wall(output.as_ref(), &main, &main_ref))
        })
    }

    /// The texts to read.
    pub(super) fn body(self, limit: RwSignal<u32>) -> impl IntoView {
        move || slide_body_view(self.text(), limit.get())
    }
}

pub(super) fn text_of(slide: &BibleSlide) -> SlideText {
    SlideText {
        bible_main: slide.bible_main.clone(),
        bible_translation: slide.bible_translation.clone(),
        bible_main_reference: slide.bible_main_reference.clone(),
        bible_translation_reference: slide.bible_translation_reference.clone(),
    }
}

/// What was typed into a field or an area.
fn typed(ev: &web_sys::Event) -> Option<String> {
    let target = ev.target()?;
    match target.dyn_into::<web_sys::HtmlTextAreaElement>() {
        Ok(area) => Some(area.value()),
        Err(target) => Some(target.dyn_into::<web_sys::HtmlInputElement>().ok()?.value()),
    }
}

/// One text of a card to write into; `nothing` = what no text there means.
fn text_area(
    label: &'static str,
    nothing: Option<&'static str>,
    field: &'static str,
    role: &'static str,
    text: RwSignal<String>,
    on_blur: impl Fn(web_sys::FocusEvent) + 'static,
) -> impl IntoView {
    view! {
        <label>
            <span>{label}</span>
            <textarea
                data-field=field
                data-role=role
                placeholder=nothing
                rows="2"
                prop:value=move || text.get()
                on:input=move |ev: web_sys::Event| {
                    if let Some(value) = typed(&ev) {
                        text.set(value);
                    }
                }
                on:blur=on_blur
            ></textarea>
        </label>
    }
}

fn reference_field(
    label: &'static str,
    field: &'static str,
    role: &'static str,
    text: RwSignal<String>,
    on_blur: impl Fn(web_sys::FocusEvent) + 'static,
) -> impl IntoView {
    view! {
        <label>
            <span>{label}</span>
            <input
                type="text"
                data-field=field
                data-role=role
                prop:value=move || text.get()
                on:input=move |ev: web_sys::Event| {
                    if let Some(value) = typed(&ev) {
                        text.set(value);
                    }
                }
                on:blur=on_blur
            />
        </label>
    }
}

/// The card's texts to write into, the same on the Live and the Prepared tab.
/// Of a sermon's slide (`main_only`) only the main text: the reference and the
/// second language are computed from the sermon, so they are there to read.
pub(super) fn card_editor(
    fields: CardFields,
    main_only: bool,
    on_blur: impl Fn(web_sys::FocusEvent) + Clone + 'static,
) -> impl IntoView {
    let main = text_area(
        "Hlavný text",
        main_only.then_some("prázdna snímka"),
        "main",
        "slide-main-edit",
        fields.main,
        on_blur.clone(),
    );
    let others = if main_only {
        view! {
            <div class="bible__computed" data-role="slide-computed">
                <p>{move || fields.main_ref.get()}</p>
                <p>{move || fields.translation.get()}</p>
            </div>
        }
        .into_any()
    } else {
        view! {
            {text_area(
                "Preklad",
                None,
                "translation",
                "slide-translation-edit",
                fields.translation,
                on_blur.clone(),
            )}
            <div class="operator__slide-editor-grid">
                {reference_field(
                    "Odkaz hlavného textu",
                    "main-ref",
                    "slide-main-ref",
                    fields.main_ref,
                    on_blur.clone(),
                )}
                {reference_field(
                    "Odkaz prekladu",
                    "translation-ref",
                    "slide-translation-ref",
                    fields.translation_ref,
                    on_blur,
                )}
            </div>
        }
        .into_any()
    };
    view! {
        <section class="operator__slide-editor operator__slide-editor--bible">{main}{others}</section>
    }
}

/// Show a passage's slide with the texts as they stand in its card.
fn make_trigger_handler(
    ctx: &AppContext,
    slide: &BibleSlide,
    fields: CardFields,
    bs_translation: RwSignal<Option<String>>,
) -> impl Fn(web_sys::MouseEvent) + Clone + 'static {
    let ctx = *ctx;
    let slide = slide.clone();
    move |ev: web_sys::MouseEvent| {
        ev.stop_propagation();
        let text = untrack(|| fields.text());
        let edited = BibleSlide {
            bible_main: text.bible_main,
            bible_main_reference: text.bible_main_reference,
            bible_translation: text.bible_translation,
            bible_translation_reference: text.bible_translation_reference,
            ..slide.clone()
        };
        let main = bs_translation.get_untracked().unwrap_or_default();
        let ask = trigger_request(&edited, &main);
        leptos::task::spawn_local(async move {
            tell_shown(&ctx, call(ShowSlide, (), ask).await.map(drop)).await;
        });
    }
}

/// How a show from the grid ended.
pub(super) async fn tell_shown(ctx: &AppContext, answer: Result<(), ApiError>) {
    match answer {
        Ok(()) => {
            ctx.show_toast("Zobrazené na stene", "success");
            if let Ok(broadcast) = call(ReadBroadcast, (), ()).await {
                ctx.active_bible_broadcast.set(broadcast);
            }
        }
        Err(err) => ctx.show_toast(&format!("Zobrazenie zlyhalo: {err}"), "error"),
    }
}

/// The trigger zone's content. The phone shows "▶ Ján 3:16-18 (SEB)" as
/// before; the desktop (#875 v3) shows the mockup's caption instead,
/// "1 · Ján 3:16", plus "NA STENE" while the card is on the wall (CSS picks).
pub(super) fn trigger_zone_content(main_ref: String, caption: String) -> impl IntoView {
    let shown_ref = if main_ref.is_empty() {
        "Zobraziť".to_string()
    } else {
        main_ref
    };
    view! {
        <span class="operator__slide-trigger-icon">"\u{25B6}"</span>
        <span class="operator__slide-trigger-ref">{shown_ref}</span>
        <span class="operator__slide-caption" data-role="slide-caption">{caption}</span>
        <span class="operator__slide-live-tag" data-role="slide-live-tag">"NA STENE"</span>
    }
}

// ---------------------------------------------------------------------------
// Live slide card — broadcast trigger + selection checkboxes
// ---------------------------------------------------------------------------

#[component]
fn LiveSlideCard(slide: BibleSlide, index: usize) -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let mode = ctx.mode;

    let slide_id = slide.id;
    let main_ref = slide.bible_main_reference.clone();
    let fields = CardFields::new(text_of(&slide));
    let caption = slide_caption(index, &slide);
    let on_wall = fields.on_wall(&ctx);

    let is_selected = move || {
        bs.selected_slide_ids
            .with(|selected| selected.contains(&slide_id))
    };

    let on_trigger = make_trigger_handler(&ctx, &slide, fields, bs.selected_translation);

    let on_select = move |_| {
        bs.selected_slide_ids.update(|selected| {
            if !selected.remove(&slide_id) {
                selected.insert(slide_id);
            }
        });
    };

    view! {
        <div
            class="operator__slide-card operator__slide-card--bible"
            class:operator__slide-card--edit=move || mode.get() == "edit"
            class:is-selected=is_selected
            class:is-on-wall=move || on_wall.get()
            data-on-wall=move || if on_wall.get() { "true" } else { "false" }
            data-role="slide-card"
            data-slide-id=slide_id.to_string()
        >
            <div
                class="operator__slide-trigger-zone"
                data-role="slide-trigger-zone"
                on:click=on_trigger.clone()
                title="Kliknutím zobrazíš snímku na stene"
            >
                {trigger_zone_content(main_ref.clone(), caption)}
            </div>
            <div
                class="operator__slide-select-zone"
                data-role="slide-select-zone"
                on:click=on_select
            >
                <header class="operator__slide-header">
                    <div class="operator__slide-header-left">
                        <label class="operator__slide-index operator__slide-index--select">
                            <input type="checkbox"
                                data-role="slide-select"
                                prop:checked=is_selected
                                on:change=move |_| {}
                            />
                        </label>
                    </div>
                    <div class="operator__slide-controls operator__slide-controls--compact">
                        <button type="button"
                            class="operator__list-action operator__list-action--primary"
                            data-role="slide-trigger"
                            on:click=on_trigger.clone()
                        >"Zobraziť"</button>
                    </div>
                </header>
                {card_editor(fields, false, |_: web_sys::FocusEvent| {})}
                {fields.body(bs.character_limit)}
            </div>
        </div>
    }
}
