//! The slides of the open prepared presentation, also of a sermon (#1150): a
//! tap shows a slide, in Úprava it is written, moved, deleted and gets an empty
//! slide after it. An empty slide is a line over the whole row, so the topics
//! are seen at a glance; shown, it takes the verse off the wall. Of a sermon's
//! slide only the main text is written; its whole text is behind the link.

use std::future::Future;

use leptos::prelude::*;
use presenter_api::bible::prepared::{
    AppendSlides, DeleteSlide, EditSlide, NewSlide, NewSlides, OrderSlides, Prepared, ReadPrepared,
    SlideOrder, SlideText,
};
use presenter_api::bible::wall::{ShowPreparedSlide, TapAsk};
use presenter_core::{BiblePresentationId, BibleSlideId};
use wasm_bindgen::JsCast;

use super::bible_card::{live_tag, shown_now, text_of, CardFields};
use super::bible_deck::keep_in_sight;
use crate::api::call::call;
use crate::api::ApiError;
use crate::components::icon::{icon, BIN, HANDLE, PLUS};
use crate::components::slide_columns::SlideColumnsControl;
use crate::components::slide_list_scroll::handle_wheel_event;
use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;
use crate::state::bible_deck::{topics, Topic};
use crate::state::bible_grid::slide_verse_label;
use crate::state::newest::Newest;
use crate::state::phone_over;
use crate::state::sermon_list::sermon_badge;
use crate::utils::dom_attr::bool_attr;
use crate::utils::tap::is_on_control;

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
            "Pridanie slajdu",
            Some("Pridaný prázdny slajd"),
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
                .confirm_with_message("Zmazať tento slajd?")
                .unwrap_or(false)
        };
        if holds_text.unwrap_or(false) && !sure() {
            return;
        }
        self.change(
            "Zmazanie slajdu",
            Some("Slajd zmazaný"),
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
            "Presunutie slajdu",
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

/// The right side of Pripravené: the name, the map by topics and the slides.
#[component]
pub(super) fn PreparedDeck() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let cards = Cards::new(bs, ctx);
    let open = bs.active_presentation_id;
    // Another one was opened, or something was changed: here, on another device
    // or in the sermon's own editor.
    Effect::new(
        move |before: Option<Option<BiblePresentationId>>| -> Option<BiblePresentationId> {
            bs.presentation_lists_read.track();
            let now = open.get();
            if before.is_some_and(|before| before != now) {
                // Cards of the one before must not be shown under the new id.
                bs.active_presentation_slides.set(Vec::new());
            }
            if let Some(id) = now {
                leptos::task::spawn_local(async move {
                    if cards.read(id).await {
                        phone_over::prepared_shown(ctx, id);
                    }
                });
            }
            now
        },
    );
    let sermon = open_sermon(bs);
    let is_sermon = Memo::new(move |_| sermon.with(Option::is_some));
    let editing = Memo::new(move |_| ctx.mode.with(|mode| mode == "edit"));
    let dragged = RwSignal::new(None::<BibleSlideId>);
    let slides = bs.active_presentation_slides;
    let nothing = move || {
        slides.with(Vec::is_empty).then(|| {
            let text = if open.with(Option::is_none) {
                "Vyber prezentáciu vľavo."
            } else {
                "Zatiaľ bez slajdov."
            };
            view! { <p class="song-none">{text}</p> }
        })
    };
    let ids = Memo::new(move |_| {
        slides.with(|slides| slides.iter().map(|slide| slide.id).collect::<Vec<_>>())
    });
    view! {
        <header class="song-head" hidden=move || open.with(Option::is_none)>
            <div class="song-title" data-edit=move || bool_attr(editing.get())>
                <h1>
                    <span data-role="bible-worktop-title">{move || ctx.prepared_name.get()}</span>
                </h1>
                <SlideColumnsControl />
                <button
                    type="button"
                    class="ws-button"
                    data-role="add-empty-slide"
                    title="Pridať prázdny slajd na koniec"
                    on:click=move |_| cards.add_empty(None)
                >
                    {icon(PLUS)}
                    <span>"Slajd"</span>
                </button>
            </div>
            <TopicMap cards=cards />
            {move || sermon.get().map(|badge| view! { <SermonBar badge=badge open=open /> })}
        </header>
        <div class="slides verse-slides" data-role="slides" on:wheel=handle_wheel_event>
            {nothing}
            <For
                each=move || ids.get()
                key=|id| *id
                children=move |id| {
                    view! { <PreparedCard cards=cards id=id sermon=is_sermon dragged=dragged /> }
                }
            />
        </div>
    }
}

/// A piece for each slide, together by topics: an empty slide parts them. What
/// is on the wall is red; a tap on a piece finds its slide.
#[component]
fn TopicMap(cards: Cards) -> impl IntoView {
    let map = Memo::new(move |_| cards.bs.active_presentation_slides.with(|all| topics(all)));
    let topic = move |topic: Topic| {
        let width = format!("--slides:{};", topic.slides.len());
        let name = topic.name;
        let pieces = topic.slides.into_iter().map(|piece| {
            let id = piece.id;
            let is_live = move || cards.held(id, |_, slide| shown_now(cards.ctx, slide));
            let what = format!("Slajd {}: {}", piece.number, piece.name);
            view! {
                <button
                    type="button"
                    class:is-own=piece.is_own
                    class:is-live=move || is_live().unwrap_or(false)
                    data-role="topic-slide"
                    aria-label=what.clone()
                    title=what
                    on:click=move |_| find_slide(id)
                ></button>
            }
        });
        let pieces = pieces.collect_view();
        view! {
            <div class="map-part" style=width data-role="topic">
                <div>{pieces}</div>
                <small>{name}</small>
            </div>
        }
    };
    view! {
        <nav
            class="map"
            data-role="topic-map"
            aria-label="Mapa prezentácie"
            hidden=move || map.with(Vec::is_empty)
        >
            {move || map.get().into_iter().map(topic).collect_view()}
        </nav>
    }
}

fn find_slide(id: BibleSlideId) {
    let slides = crate::utils::window::document()
        .query_selector("[data-role=\"slides-column\"] [data-role=\"slides\"]")
        .ok()
        .flatten()
        .and_then(|slides| slides.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(slides) = slides {
        keep_in_sight(slides, format!("[data-slide-id=\"{id}\"]"));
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
        <p class="sermon-of" data-role="sermon-bar">
            <span data-role="sermon-badge">{badge}</span>
            <a data-role="sermon-edit-link" href=link>
                "Celá kázeň ako text"
            </a>
        </p>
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
                ctx.show_toast(&err.user_text("Uloženie slajdu"), "error");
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
    let number = Memo::new(move |_| cards.held(id, |at, _| at + 1).unwrap_or_default());
    let label = Memo::new(move |_| {
        let label = cards.held(id, |_, slide| slide_verse_label(slide));
        label.unwrap_or_default()
    });
    let is_empty = Memo::new(move |_| cards.held(id, |_, slide| slide.is_empty()).unwrap_or(false));
    let is_own = Memo::new(move |_| label.with(String::is_empty));
    let editing = Memo::new(move |_| ctx.mode.with(|mode| mode == "edit"));
    let writing = Writing::new(cards, id, stored);
    let on_wall = writing.fields.on_wall(ctx);
    let sending = RwSignal::new(false);

    let on_show = move |ev: web_sys::MouseEvent| {
        let open = cards.bs.active_presentation_id.get_untracked();
        let (Some(presentation), false) = (open, editing.get_untracked()) else {
            return;
        };
        if is_on_control(&ev) || sending.get_untracked() {
            return;
        }
        sending.set(true);
        leptos::task::spawn_local(async move {
            let answer = call(ShowPreparedSlide, (presentation, id), TapAsk::default()).await;
            let _ = sending.try_set(false);
            match answer {
                Ok(_) => ctx.show_toast("Zobrazené na stene", "success"),
                Err(err) => ctx.show_toast(&format!("Zobrazenie zlyhalo: {err}"), "error"),
            }
        });
    };

    let over = RwSignal::new(false);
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

    let on_blur = Callback::new(move |()| writing.store());
    let body = move || match (is_empty.get(), editing.get()) {
        (true, false) => {
            view! { <span class="slide-gap" data-role="empty-slide">"Prázdny slajd"</span> }
                .into_any()
        }
        (true, true) => writing.fields.written(true, on_blur).into_any(),
        (false, true) => writing.fields.written(sermon.get(), on_blur).into_any(),
        (false, false) => writing.fields.shown().into_any(),
    };
    let name = move || {
        if editing.get() && !sermon.get() && !is_empty.get() {
            return writing.fields.written_reference(on_blur).into_any();
        }
        let name = move || {
            let own = if is_empty.get() { "" } else { "Vlastný text" };
            label.with(|label| if label.is_empty() { own } else { label }.to_string())
        };
        view! { <span class="slide-part" data-role="slide-caption">{name}</span> }.into_any()
    };
    view! {
        <article
            class="slide verse"
            class:is-line=is_empty
            class:is-own=move || is_own.get() && !is_empty.get()
            class:is-active=on_wall
            class:is-loading=sending
            class:is-edited=editing
            class:is-over=over
            data-role="slide-card"
            data-slide-id=id.to_string()
            data-on-wall=move || bool_attr(on_wall.get())
            data-empty=move || is_empty.get().then_some("true")
            title=move || {
                (is_empty.get() && !editing.get()).then_some("Ťuknutím zhasneš verš na stene")
            }
            on:click=on_show
            on:dragover=on_dragover
            on:dragleave=move |_| over.set(false)
            on:drop=on_drop
        >
            {body}
            <footer class="slide-foot">
                <span class="slide-number" data-role="slide-number">{number}</span>
                {name}
                <Show when=move || !is_empty.get()>
                    {writing.fields.counts(cards.bs.character_limit)}
                </Show>
                {live_tag()}
                <Show when=move || editing.get()>
                    <CardKeys cards=cards id=id dragged=dragged />
                </Show>
            </footer>
        </article>
    }
}

/// Moving the slide, an empty one after it, and its end.
#[component]
fn CardKeys(
    cards: Cards,
    id: BibleSlideId,
    dragged: RwSignal<Option<BibleSlideId>>,
) -> impl IntoView {
    let on_dragstart = move |ev: web_sys::DragEvent| {
        dragged.set(Some(id));
        if let Some(data) = ev.data_transfer() {
            let _ = data.set_data("text/plain", &id.to_string());
            data.set_effect_allowed("move");
        }
    };
    view! {
        <span class="slide-keys">
            <button
                type="button"
                class="slide-handle"
                data-role="slide-drag-handle"
                draggable="true"
                title="Potiahnutím zmeníš poradie"
                aria-label="Presunúť slajd"
                on:dragstart=on_dragstart
                on:dragend=move |_| dragged.set(None)
            >
                {icon(HANDLE)}
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role="slide-add-empty"
                title="Pridať prázdny slajd za tento"
                aria-label="Pridať prázdny slajd za tento"
                on:click=move |_| cards.add_empty(Some(id))
            >
                {icon(PLUS)}
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-action="delete"
                data-role="slide-delete"
                title="Zmazať slajd"
                aria-label="Zmazať slajd"
                on:click=move |_| cards.delete(id)
            >
                {icon(BIN)}
            </button>
        </span>
    }
}
