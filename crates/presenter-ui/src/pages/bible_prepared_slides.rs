//! The slides of the open prepared presentation, also of a sermon (#1150): a
//! card shows its slide, in Edit mode it is written, moved, deleted and gets an
//! empty slide after it. An empty slide is a band over the whole row, so the
//! groups of verses are seen at a glance; shown, it takes the verse off the
//! wall. Of a sermon's slide only the main text is written; its whole text is
//! behind the link of the bar.

use std::future::Future;

use leptos::prelude::*;
use presenter_api::bible::prepared::{
    AppendSlides, DeleteSlide, EditSlide, NewSlide, NewSlides, OrderSlides, Prepared, ReadPrepared,
    SlideOrder, SlideText,
};
use presenter_api::bible::wall::{ShowPreparedSlide, TapAsk};
use presenter_core::{BiblePresentationId, BibleSlideId};

use crate::api::call::call;
use crate::api::ApiError;
use crate::pages::bible_prepared_list::show_slides_on_phone;
use crate::pages::bible_slides::{
    card_editor, tell_shown, text_of, trigger_zone_content, CardFields,
};
use crate::state::bible::BibleState;
use crate::state::bible_grid::slide_caption;
use crate::state::newest::Newest;
use crate::state::sermon_list::sermon_badge;
use crate::state::AppContext;

/// The open presentation's slides and every change of them.
#[derive(Clone, Copy)]
pub(super) struct Cards {
    bs: BibleState,
    ctx: AppContext,
}

impl Cards {
    pub(super) fn new(bs: BibleState, ctx: AppContext) -> Self {
        Self { bs, ctx }
    }

    fn is_open(self, id: BiblePresentationId) -> bool {
        self.bs.active_presentation_id.get_untracked() == Some(id)
    }

    fn ask(self) -> u64 {
        let answers = self.bs.active_slides_answers;
        answers.try_update_untracked(Newest::ask).unwrap_or(0)
    }

    /// Show the answer to question `number`, unless a newer one is shown.
    fn show(self, id: BiblePresentationId, number: u64, answer: Prepared) {
        let answers = self.bs.active_slides_answers;
        let newest = answers.try_update_untracked(|answers| answers.is_newest(number));
        if self.is_open(id) && newest == Some(true) {
            self.bs.active_presentation_slides.set(answer.slides);
        }
    }

    /// Read the open presentation again; true = the cards are as new as this
    /// question.
    async fn read(self, id: BiblePresentationId) -> bool {
        let number = self.ask();
        let Ok(answer) = call(ReadPrepared, id, ()).await else {
            return false;
        };
        self.show(id, number, answer);
        self.is_open(id)
    }

    /// One change of the open presentation, `told` when it is made. A refused
    /// one says why, and the cards go back to what is stored.
    fn change<F>(self, what: &'static str, told: Option<&'static str>, change: F)
    where
        F: Future<Output = Result<Prepared, ApiError>> + 'static,
    {
        let Some(id) = self.bs.active_presentation_id.get_untracked() else {
            return;
        };
        let number = self.ask();
        leptos::task::spawn_local(async move {
            match change.await {
                Ok(answer) => {
                    self.show(id, number, answer);
                    if let Some(told) = told {
                        self.ctx.show_toast(told, "success");
                    }
                }
                Err(err) => {
                    self.ctx.show_toast(&err.user_text(what), "error");
                    self.read(id).await;
                }
            }
        });
    }

    /// An empty slide after `after`, or at the end.
    pub(super) fn add_empty(self, after: Option<BibleSlideId>) {
        let Some(id) = self.bs.active_presentation_id.get_untracked() else {
            return;
        };
        let empty = NewSlide {
            text: SlideText::default(),
            metadata: None,
        };
        let ask = NewSlides {
            slides: vec![empty],
            after,
        };
        self.change(
            "Pridanie snímky",
            Some("Pridaná prázdna snímka"),
            call(AppendSlides, id, ask),
        );
    }

    /// Only a slide with a text asks first.
    fn delete(self, slide: BibleSlideId) {
        let Some(id) = self.bs.active_presentation_id.get_untracked() else {
            return;
        };
        let holds_text = self.held(slide, |_, slide| !slide.is_empty());
        let sure = || {
            crate::utils::window::window()
                .confirm_with_message("Zmazať túto snímku?")
                .unwrap_or(false)
        };
        if holds_text.unwrap_or(false) && !sure() {
            return;
        }
        self.change(
            "Zmazanie snímky",
            Some("Snímka zmazaná"),
            call(DeleteSlide, (id, slide), ()),
        );
    }

    /// `moved` goes where `onto` stands. The cards move at once.
    fn move_onto(self, moved: BibleSlideId, onto: BibleSlideId) {
        let Some(id) = self.bs.active_presentation_id.get_untracked() else {
            return;
        };
        let mut slides = self.bs.active_presentation_slides.get_untracked();
        let at = |id: BibleSlideId| slides.iter().position(|slide| slide.id == id);
        let (Some(from), Some(to)) = (at(moved), at(onto)) else {
            return;
        };
        if from == to {
            return;
        }
        let slide = slides.remove(from);
        slides.insert(to, slide);
        let slide_ids = slides.iter().map(|slide| slide.id).collect();
        self.bs.active_presentation_slides.set(slides);
        self.change(
            "Presunutie snímky",
            None,
            call(OrderSlides, id, SlideOrder { slide_ids }),
        );
    }

    /// Something of the slide `id` and its place in the list, read reactively.
    fn held<T>(
        self,
        id: BibleSlideId,
        read: impl FnOnce(usize, &presenter_api::bible::console::BibleSlide) -> T,
    ) -> Option<T> {
        self.bs.active_presentation_slides.with(|slides| {
            let at = slides.iter().position(|slide| slide.id == id)?;
            Some(read(at, &slides[at]))
        })
    }
}

/// `Kázeň · ne 19. 10.` of the open presentation, while it is a sermon.
fn open_sermon(bs: BibleState) -> Memo<Option<String>> {
    Memo::new(move |_| {
        let id = bs.active_presentation_id.get()?;
        bs.presentations.with(|list| {
            let open = list.iter().find(|presentation| presentation.id == id)?;
            open.sermon_date.map(sermon_badge)
        })
    })
}

#[component]
pub(super) fn PreparedSlides() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let cards = Cards::new(bs, ctx);
    let open = bs.active_presentation_id;
    let version = ctx.bible_presentations_version;
    // Another one was opened, or this one was changed: here, on another device
    // or in the sermon's own editor.
    Effect::new(
        move |before: Option<Option<BiblePresentationId>>| -> Option<BiblePresentationId> {
            version.track();
            let now = open.get();
            let is_opened = before.is_some_and(|before| before != now);
            if is_opened {
                // Cards of the one before must not be shown under the new id.
                bs.active_presentation_slides.set(Vec::new());
            }
            if let Some(id) = now {
                leptos::task::spawn_local(async move {
                    if cards.read(id).await && is_opened {
                        show_slides_on_phone(bs, ctx.phone_shell, id);
                    }
                });
            }
            now
        },
    );
    let sermon = open_sermon(bs);
    let is_sermon = Memo::new(move |_| sermon.with(Option::is_some));
    let dragged = RwSignal::new(None::<BibleSlideId>);
    let slides = bs.active_presentation_slides;
    let nothing = move || {
        slides.with(Vec::is_empty).then(|| {
            let text = if open.with(Option::is_none) {
                "Vyber prezentáciu vľavo."
            } else {
                "Zatiaľ bez snímok."
            };
            view! { <p class="operator__slides-empty">{text}</p> }
        })
    };
    view! {
        {move || sermon.get().map(|badge| view! { <SermonBar badge=badge open=open /> })}
        {nothing}
        <For
            each=move || slides.with(|slides| slides.iter().map(|slide| slide.id).collect::<Vec<_>>())
            key=|id| *id
            children=move |id| {
                view! { <PreparedCard cards=cards id=id sermon=is_sermon dragged=dragged /> }
            }
        />
    }
}

/// Whose slides they are, and the way to the whole text.
#[component]
fn SermonBar(badge: String, open: RwSignal<Option<BiblePresentationId>>) -> impl IntoView {
    let link = move || {
        let id = open.get()?;
        Some(format!("/ui/study?view=sermon&id={id}"))
    };
    view! {
        <div class="bible__sermon-bar" data-role="sermon-bar">
            <span class="bible__sermon-badge" data-role="sermon-badge">{badge}</span>
            <a class="bible__sermon-link" data-role="sermon-edit-link" href=link>
                "Celá kázeň ako text"
            </a>
        </div>
    }
}

/// The texts of a card: they follow the stored slide until something is
/// written here, and are stored when the field is left. A refused or lost one
/// stays in the card.
#[derive(Clone, Copy)]
struct Writing {
    cards: Cards,
    id: BibleSlideId,
    fields: CardFields,
    /// The text the fields were filled with, or the last one stored from here.
    known: StoredValue<SlideText>,
}

impl Writing {
    fn new(cards: Cards, id: BibleSlideId, stored: Memo<SlideText>) -> Self {
        let writing = Self {
            cards,
            id,
            fields: CardFields::new(stored.get_untracked()),
            known: StoredValue::new(stored.get_untracked()),
        };
        Effect::new(move |_| {
            let stored = stored.get();
            if writing.is_untouched() {
                writing.fields.set(stored.clone());
            }
            writing.known.set_value(stored);
        });
        writing
    }

    fn is_untouched(self) -> bool {
        untrack(|| self.fields.text()) == self.known.get_value()
    }

    fn store(self) {
        let open = self.cards.bs.active_presentation_id.get_untracked();
        let (Some(presentation), false) = (open, self.is_untouched()) else {
            return;
        };
        let written = untrack(|| self.fields.text());
        leptos::task::spawn_local(async move {
            let at = (presentation, self.id);
            if let Err(err) = call(EditSlide, at, written.clone()).await {
                let ctx = self.cards.ctx;
                ctx.show_toast(&err.user_text("Uloženie snímky"), "error");
                return;
            }
            self.known.try_set_value(written);
            // A sermon may have made more slides of it, and new references.
            self.cards.read(presentation).await;
            self.follow();
        });
    }

    /// The slide as it is stored now, unless it is written on.
    fn follow(self) {
        let stored = untrack(|| self.cards.held(self.id, |_, slide| text_of(slide)));
        let known = self.known.try_get_value();
        let (Some(stored), Some(known)) = (stored, known) else {
            return;
        };
        if untrack(|| self.fields.text()) == known {
            self.known.set_value(stored.clone());
            self.fields.set(stored);
        }
    }
}

#[component]
fn PreparedCard(
    cards: Cards,
    id: BibleSlideId,
    sermon: Memo<bool>,
    dragged: RwSignal<Option<BibleSlideId>>,
) -> impl IntoView {
    let ctx = cards.ctx;
    let stored = Memo::new(move |_| {
        cards
            .held(id, |_, slide| text_of(slide))
            .unwrap_or_default()
    });
    let caption = Memo::new(move |_| cards.held(id, slide_caption).unwrap_or_default());
    let is_empty = Memo::new(move |_| cards.held(id, |_, slide| slide.is_empty()).unwrap_or(false));
    let editing = Memo::new(move |_| ctx.mode.with(|mode| mode == "edit"));
    let writing = Writing::new(cards, id, stored);
    let on_wall = writing.fields.on_wall(&ctx);

    let on_show = move |_| {
        let open = cards.bs.active_presentation_id.get_untracked();
        let (Some(presentation), false) = (open, editing.get_untracked()) else {
            return;
        };
        leptos::task::spawn_local(async move {
            let answer = call(ShowPreparedSlide, (presentation, id), TapAsk::default()).await;
            tell_shown(&ctx, answer.map(drop)).await;
        });
    };

    let over = RwSignal::new(false);
    let on_dragstart = move |ev: web_sys::DragEvent| {
        dragged.set(Some(id));
        if let Some(data) = ev.data_transfer() {
            let _ = data.set_data("text/plain", &id.to_string());
            data.set_effect_allowed("move");
        }
    };
    let on_dragover = move |ev: web_sys::DragEvent| {
        ev.prevent_default();
        over.set(true);
        if let Some(data) = ev.data_transfer() {
            data.set_drop_effect("move");
        }
    };
    let on_drop = move |ev: web_sys::DragEvent| {
        ev.prevent_default();
        over.set(false);
        let moved = dragged.get_untracked();
        dragged.set(None);
        if let Some(moved) = moved {
            cards.move_onto(moved, id);
        }
    };

    let body = move || {
        if editing.get() {
            let on_blur = move |_: web_sys::FocusEvent| writing.store();
            let main_only = sermon.get() || is_empty.get();
            return card_editor(writing.fields, main_only, on_blur).into_any();
        }
        let shown_ref = stored.with(|text| text.bible_main_reference.clone());
        let zone = view! {
            <div
                class="operator__slide-trigger-zone operator__slide-trigger-zone--full"
                data-role="slide-trigger-zone"
                title="Kliknutím zobrazíš snímku na stene"
            >
                {trigger_zone_content(shown_ref, caption.get())}
            </div>
        };
        if is_empty.get() {
            return view! {
                {zone}
                <p class="bible__empty-slide" data-role="empty-slide">"prázdna snímka"</p>
            }
            .into_any();
        }
        view! {
            {zone}
            {writing.fields.body(cards.bs.character_limit)}
        }
        .into_any()
    };

    view! {
        <div
            class="operator__slide-card operator__slide-card--bible"
            class:operator__slide-card--drag-over=move || over.get()
            class:operator__slide-card--edit=move || editing.get()
            class:is-on-wall=move || on_wall.get()
            data-on-wall=move || if on_wall.get() { "true" } else { "false" }
            data-role="slide-card"
            data-slide-id=id.to_string()
            data-empty=move || is_empty.get().then_some("true")
            on:click=on_show
            on:dragover=on_dragover
            on:dragleave=move |_| over.set(false)
            on:drop=on_drop
        >
            <div
                class="bible__slide-handle"
                data-role="slide-drag-handle"
                draggable="true"
                title="Potiahnutím zmeníš poradie"
                on:dragstart=on_dragstart
                on:click=|ev| ev.stop_propagation()
            >
                "\u{2630}"
            </div>
            {body}
            <Show when=move || editing.get()>
                <CardActions cards=cards id=id />
            </Show>
        </div>
    }
}

/// An empty slide after this one, and its end.
#[component]
fn CardActions(cards: Cards, id: BibleSlideId) -> impl IntoView {
    view! {
        <div class="operator__slide-actions">
            <button
                type="button"
                class="bible__add-empty"
                data-role="slide-add-empty"
                title="Pridať prázdnu snímku za túto"
                on:click=move |_| cards.add_empty(Some(id))
            >
                "+ Prázdna"
            </button>
            <button
                type="button"
                class="operator__slide-delete-btn"
                data-action="delete"
                data-role="slide-delete"
                title="Zmazať snímku"
                aria-label="Zmazať snímku"
                on:click=move |_| cards.delete(id)
            >
                "\u{2715}"
            </button>
        </div>
    }
}
