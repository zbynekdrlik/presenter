//! The slides of the open prepared presentation, also of a sermon (#1150): a
//! tap shows a slide, in Úprava it is written, moved, deleted and gets an empty
//! slide after it. An empty slide is a line over the whole row, so the topics
//! are seen at a glance; shown, it takes the verse off the wall. Of a sermon's
//! slide only the main text is written; its whole text is behind the link.

use std::future::Future;

use leptos::prelude::*;
use presenter_api::bible::prepared::{
    AppendSlides, DeleteSlide, NewSlide, NewSlides, OrderSlides, Prepared, SlideOrder, SlideText,
};
use presenter_core::{BiblePresentationId, BibleSlideId};

use super::bible_card::{counts, face, is_live, live_tag, shown_now, CardFields};
use crate::api::call::call;
use crate::api::ApiError;
use crate::components::icon::{icon, BIN, HANDLE, PLUS};
use crate::components::save_note::save_note;
use crate::components::slide_columns::SlideColumnsControl;
use crate::components::slide_list_scroll::{center, find_slide, handle_wheel_event};
use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;
use crate::state::bible_deck::{topics, Topic};
use crate::state::bible_grid::slide_verse_label;
use crate::state::prepared_saves::{text_of, PreparedAt, PreparedSaves};
use crate::state::sermon_list::sermon_badge;
use crate::utils::dom_attr::bool_attr;
use crate::utils::tap::{is_on_control, is_repeated};

/// The open presentation's slides and every change of them but their texts.
#[derive(Clone, Copy)]
pub(super) struct Cards {
    bs: BibleState,
    ctx: AppContext,
    saves: PreparedSaves,
}

impl Cards {
    pub(super) fn new(bs: BibleState, ctx: AppContext) -> Self {
        let saves = PreparedSaves { ctx, bs };
        Self { bs, ctx, saves }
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
        let number = self.saves.ask();
        leptos::task::spawn_local(async move {
            match change.await {
                Ok(answer) => {
                    self.saves.take(number, answer);
                    if let Some(told) = told {
                        self.ctx.talk.good(told);
                    }
                }
                Err(err) => {
                    self.ctx.talk.bad(err.user_text(what));
                    self.saves.read_again(id);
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
        if holds_text.unwrap_or(false) {
            let sure = move || self.delete_now(id, slide);
            self.ctx.talk.ask("Zmazať tento slajd?", "Zmazať", sure);
        } else {
            self.delete_now(id, slide);
        }
    }

    fn delete_now(self, id: BiblePresentationId, slide: BibleSlideId) {
        let delete = async move {
            let rest = call(DeleteSlide, (id, slide), ()).await?;
            self.saves.forget(PreparedAt {
                presentation: id,
                slide,
            });
            Ok(rest)
        };
        self.change("Zmazanie slajdu", Some("Slajd zmazaný"), delete);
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
    // Another one was opened, also while Pripravené was not shown.
    let come = move |id: Option<BiblePresentationId>| {
        if ctx.prepared_shown.get_untracked() != id {
            cards.saves.leave();
        }
    };
    come(open.get_untracked());
    // Or something was changed: here, on another device or in the sermon's own
    // editor.
    Effect::new(move |_| {
        bs.presentation_lists_read.track();
        let id = open.get();
        come(id);
        if let Some(id) = id {
            cards.saves.read_again(id);
        }
    });
    let sermon = open_sermon(bs);
    let is_sermon = Memo::new(move |_| open.get().is_some_and(|id| cards.saves.is_sermon(id)));
    let editing = Memo::new(move |_| ctx.mode.with(|mode| mode == "edit"));
    let dragged = RwSignal::new(None::<BibleSlideId>);
    let slides = bs.active_presentation_slides;
    let is_read = Memo::new(move |_| ctx.prepared_shown.get() == open.get());
    let nothing = move || {
        let Some(id) = open.get() else {
            return Some(none("Vyber prezentáciu vľavo.").into_any());
        };
        if is_read.get() {
            let is_empty = slides.with(Vec::is_empty);
            return is_empty.then(|| none("Zatiaľ bez slajdov.").into_any());
        }
        let Some(why) = bs.active_slides_failed.get() else {
            return Some(none("Načítavam…").into_any());
        };
        let again = view! {
            <p class="song-none">
                {format!("Slajdy sa nenačítali: {why}")}
                <button
                    type="button"
                    class="ws-button"
                    data-role="prepared-read-again"
                    on:click=move |_| cards.saves.read_again(id)
                >
                    "Skúsiť znova"
                </button>
            </p>
        };
        Some(again.into_any())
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
                children=move |slide| {
                    let presentation = open.get_untracked()?;
                    let at = PreparedAt { presentation, slide };
                    Some(view! {
                        <PreparedCard cards=cards at=at sermon=is_sermon dragged=dragged />
                    })
                }
            />
        </div>
    }
}

fn none(text: &'static str) -> impl IntoView {
    view! { <p class="song-none">{text}</p> }
}

const SLIDES: &str = "[data-role=\"slides-column\"] [data-role=\"slides\"]";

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
                    on:click=move |_| {
                        if let Some((grid, slide)) = find_slide(SLIDES, id) {
                            center(&grid, &slide);
                        }
                    }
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

/// The texts in the fields of a card follow those of the slide until something
/// is written here. One the server refused stays in them.
fn follow(cards: Cards, at: PreparedAt, fields: CardFields, stored: Memo<SlideText>) {
    let known = StoredValue::new(stored.get_untracked());
    Effect::new(move |_| {
        let stored = stored.get();
        let is_untouched = untrack(|| fields.text()) == known.get_value();
        if is_untouched && !cards.saves.has_failed(at.slide) {
            fields.set(stored.clone());
        }
        known.set_value(stored);
    });
}

#[component]
fn PreparedCard(
    cards: Cards,
    at: PreparedAt,
    sermon: Memo<bool>,
    dragged: RwSignal<Option<BibleSlideId>>,
) -> impl IntoView {
    let id = at.slide;
    let (ctx, saves) = (cards.ctx, cards.saves);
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
    let fields = CardFields::new(stored.get_untracked());
    follow(cards, at, fields, stored);
    let on_wall = is_live(ctx, stored);
    let counted = Memo::new(move |_| {
        if editing.get() {
            fields.text()
        } else {
            stored.get()
        }
    });

    // A double click must not send the slide twice: between the two another one
    // may have been shown.
    let on_show = move |ev: web_sys::MouseEvent| {
        if !editing.get_untracked() && !is_on_control(&ev) && !is_repeated(&ev) {
            saves.show(at);
        }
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

    let on_blur = Callback::new(move |()| saves.commit(at, untrack(|| fields.text())));
    let body = move || match (is_empty.get(), editing.get()) {
        (true, false) => {
            view! { <span class="slide-gap" data-role="empty-slide">"Prázdny slajd"</span> }
                .into_any()
        }
        (true, true) => fields.written(true, on_blur).into_any(),
        (false, true) => fields.written(sermon.get(), on_blur).into_any(),
        (false, false) => face(stored).into_any(),
    };
    let name = move || {
        if editing.get() && !sermon.get() && !is_empty.get() {
            return fields.written_reference(on_blur).into_any();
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
            class:is-loading=move || saves.is_on_its_way(at)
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
            on:input=move |_| saves.typed(at, untrack(|| fields.text()))
            on:dragover=on_dragover
            on:dragleave=move |_| over.set(false)
            on:drop=on_drop
        >
            {body}
            <footer class="slide-foot">
                <span class="slide-number" data-role="slide-number">{number}</span>
                {name}
                <Show when=move || !is_empty.get()>
                    {counts(counted, cards.bs.character_limit)}
                </Show>
                {live_tag()}
                {save_note(cards.bs.prepared_notes, id)}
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
