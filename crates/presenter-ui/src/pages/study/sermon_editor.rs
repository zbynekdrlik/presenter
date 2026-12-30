//! One sermon's page (spec §7.6, #1150): it opens to read, "Upraviť" makes the
//! whole sermon one text. On a computer the text is written with the slides it
//! makes beside it, on a phone they are behind "Slajdy". The text and its
//! writes are `sermon_state.rs`'.

use leptos::html::{Main, Textarea};
use leptos::prelude::*;
use presenter_core::words::short_date;
use presenter_core::BiblePresentationId;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use super::scroll::ScrollPlan;
use super::sermon_add::AddVerse;
use super::sermon_live::listen_live;
use super::sermon_preview::SermonSlides;
use super::sermon_read::SermonReading;
use super::sermon_secondary::SecondaryChoice;
use super::sermon_state::{
    editor_for, open_editor, reload, save_now, settle_saves, Editor, Loaded, SAVE_FIRST,
};
use super::sermon_text::{SermonText, WritingBar};
use super::{ensure_structure, nav, Study};
use crate::components::icon::{self, icon};
use crate::state::sermon_edit::SaveState;
use crate::state::sermon_list::count_text;
use crate::state::study::{StudyRoute, StudySheet};

/// A place whose name stands this far under the top is the one being read: the
/// head and a line or two are above it.
const READING_LINE_PX: f64 = 160.0;

/// The place being read, and where its name stands under the scroller's top.
fn place_in_view(scroller: &HtmlElement) -> Option<(String, f64)> {
    let top = scroller.get_bounding_client_rect().top();
    let places = scroller.query_selector_all("[data-place]").ok()?;
    (0..places.length())
        .filter_map(|index| places.item(index)?.dyn_into::<Element>().ok())
        .map(|place| {
            let at = place.get_bounding_client_rect().top() - top;
            (place.get_attribute("data-place").unwrap_or_default(), at)
        })
        .take_while(|(_, at)| *at <= READING_LINE_PX)
        .last()
}

/// How much of the scroller's top the head lies over; it is higher while
/// somebody writes.
fn head_height(scroller: &HtmlElement) -> f64 {
    let head = scroller
        .query_selector(".sermon-editor__head")
        .ok()
        .flatten();
    head.map_or(0.0, |head| head.get_bounding_client_rect().height())
}

/// To write or to read, with the same place on screen: the rows of the two
/// have other heights. A name that was seen is not left under the head.
fn turn(e: Editor, scroller: NodeRef<Main>) {
    save_now(e);
    let held = scroller
        .get_untracked()
        .and_then(|main| Some((place_in_view(&main)?, head_height(&main))));
    e.editing.update(|on| *on = !*on);
    request_animation_frame(move || {
        // The sermon may be closed by now, and its scroller with it.
        let main = scroller.try_get_untracked().flatten();
        let (Some(main), Some(((place, at), head))) = (main, held) else {
            return;
        };
        let at = match at >= head {
            true => at.max(head_height(&main)),
            false => at,
        };
        let found = main.query_selector(&format!("[data-place=\"{place}\"]"));
        if let Ok(Some(place)) = found {
            let now =
                place.get_bounding_client_rect().top() - main.get_bounding_client_rect().top();
            main.set_scroll_top(main.scroll_top() + (now - at) as i32);
        }
    });
}

fn to_list(s: Study) {
    let translation = s.route.with_untracked(|route| route.translation.clone());
    nav::go(s, StudyRoute::sermons(translation), ScrollPlan::Top);
}

/// ✕: the text is stored, or this says that it is not and stays. Back to the
/// list, unless the preacher went elsewhere meanwhile.
fn finish(e: Editor) {
    leptos::task::spawn_local(async move {
        if !settle_saves(e).await {
            e.s.tell(SAVE_FIRST.to_string());
            return;
        }
        if open_editor(e.s).is_none_or(|open| open.id() != e.id()) {
            return;
        }
        e.editing.set(false);
        to_list(e.s);
        e.s.tell(
            "Kázeň je uložená · u operátora v „Pripravené kazateľom“ v deň bohoslužby a na tablete"
                .to_string(),
        );
    });
}

/// The name, the state and the buttons; while it is written also how.
#[component]
fn Head(
    e: Editor,
    scroller: NodeRef<Main>,
    field: NodeRef<Textarea>,
    /// The slides stand beside the text.
    beside: Memo<bool>,
) -> impl IntoView {
    let s = e.s;
    let title = move || {
        e.detail
            .with(|detail| detail.as_ref().map(|held| held.title.clone()))
    };
    let date = move || {
        e.detail
            .with(|detail| detail.as_ref().map(|held| short_date(held.service_date)))
    };
    let here = Memo::new(move |_| e.detail.with(Option::is_some));
    let saved = move || match e.save.get() {
        SaveState::Saved => "Uložené",
        SaveState::Saving => "Ukladá sa…",
        SaveState::Error => "Neuložené",
    };
    let on_slides = move |_| {
        save_now(e);
        nav::open_sheet(s, nav::sheet_route(s, StudySheet::Preview));
    };
    view! {
        <div class="sermon-editor__head">
            <div class="sermon-editor__bar">
                <div class="sermon-editor__name">
                    <h2 class="sermon-editor__title" data-role="sermon-title">{title}</h2>
                    <p class="sermon-editor__state">
                        <span data-role="sermon-date">{date}</span>
                        " \u{b7} "
                        <span
                            class="sermon-save"
                            data-role="sermon-save"
                            data-save-state=move || e.save.get().key()
                        >
                            {saved}
                        </span>
                    </p>
                </div>
                <Show when=move || here.get()>
                    <button
                        type="button"
                        class="ws-button ws-quiet study-link study-writing"
                        data-role="sermon-edit"
                        aria-pressed=move || e.editing.get().to_string()
                        on:click=move |_| turn(e, scroller)
                    >
                        {move || if e.editing.get() { "Hotovo" } else { "Upraviť" }}
                    </button>
                    <button
                        type="button"
                        class="ws-button ws-quiet study-link"
                        data-role="sermon-preview-open"
                        hidden=move || beside.get()
                        on:click=on_slides
                    >
                        "Slajdy"
                    </button>
                    <button
                        type="button"
                        class="ws-button ws-icon"
                        data-role="sermon-done"
                        aria-label="Zavrieť kázeň"
                        on:click=move |_| finish(e)
                    >
                        {icon(icon::CROSS)}
                    </button>
                </Show>
            </div>
            <Show when=move || e.editing.get()>
                <WritingBar e=e field=field />
            </Show>
            {move || {
                e.problem
                    .get()
                    .map(|problem| {
                        view! {
                            <div class="sermon-problem" data-role="sermon-problem" role="alert">
                                <p>{problem}</p>
                                <button
                                    type="button"
                                    class="ws-button"
                                    data-role="sermon-save-retry"
                                    on:click=move |_| save_now(e)
                                >
                                    "Neuložené — skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
        </div>
    }
}

/// A sermon that is not here, and why.
fn not_here(e: Editor) -> impl IntoView {
    let s = e.s;
    move || match e.loaded.get() {
        Loaded::Missing => Some(
            view! {
                <div class="study-error" data-role="sermon-missing" role="alert">
                    <p>"Nenašlo sa"</p>
                    <button type="button" class="ws-button" on:click=move |_| to_list(s)>
                        "Späť na zoznam"
                    </button>
                </div>
            }
            .into_any(),
        ),
        Loaded::Failed(message) => Some(
            view! {
                <div class="study-error" data-role="sermon-error" role="alert">
                    <p>{message}</p>
                    <button
                        type="button"
                        class="ws-button"
                        data-role="study-retry"
                        on:click=move |_| reload(e)
                    >
                        "Skúsiť znova"
                    </button>
                </div>
            }
            .into_any(),
        ),
        Loaded::Waiting | Loaded::Ready => None,
    }
}

/// The sermon to read, and what is around it.
#[component]
fn Reading(e: Editor) -> impl IntoView {
    let s = e.s;
    let empty = Memo::new(move |_| e.text.with(|text| text.trim().is_empty()));
    let footer = move || {
        e.detail.with(|detail| {
            detail
                .as_ref()
                .map(|held| count_text(held.places.len(), held.slides.len()))
        })
    };
    let on_order = move |_| nav::open_sheet(s, nav::sheet_route(s, StudySheet::Reorder));
    view! {
        <SecondaryChoice e=e />
        <SermonReading e=e />
        {move || {
            empty
                .get()
                .then(|| {
                    view! {
                        <p class="study-empty" data-role="sermon-empty">
                            "Kázeň je zatiaľ prázdna. Verše pridáš v Biblii alebo sem dole, vlastný text cez „Upraviť“."
                        </p>
                    }
                })
        }}
        <AddVerse e=e />
        <p class="sermon-editor__footer" data-role="sermon-counts">{footer}</p>
        <div class="sermon-bar">
            <button
                type="button"
                class="ws-button"
                data-role="sermon-reorder-open"
                on:click=on_order
            >
                "Poradie"
            </button>
        </div>
    }
}

#[component]
pub(super) fn SermonEditor(s: Study, id: BiblePresentationId) -> impl IntoView {
    let e = editor_for(s, id);
    listen_live(s);
    if e.detail.with_untracked(Option::is_none) {
        e.loaded.set(Loaded::Waiting);
    }
    Effect::new(move |_| {
        s.retry.track();
        reload(e);
    });
    let default_translation = Memo::new(move |_| {
        e.detail
            .with(|detail| detail.as_ref().map(|held| held.default_translation.clone()))
    });
    Effect::new(move |_| {
        if let Some(code) = default_translation.get() {
            ensure_structure(s, code);
        }
    });
    let scroller = NodeRef::<Main>::new();
    let field = NodeRef::<Textarea>::new();
    let here = Memo::new(move |_| e.detail.with(Option::is_some));
    let beside = Memo::new(move |_| s.wide.get() && here.get() && e.editing.get());
    let state = move || {
        e.loaded.with(|loaded| match loaded {
            Loaded::Waiting => "loading",
            Loaded::Ready => "ready",
            Loaded::Missing => "missing",
            Loaded::Failed(_) => "error",
        })
    };
    let live = move || s.live.get().is_some_and(|connects| connects > 0);
    let body = move || {
        here.get().then(|| {
            if e.editing.get() {
                view! { <SermonText e=e field=field /> }.into_any()
            } else {
                view! { <Reading e=e /> }.into_any()
            }
        })
    };
    view! {
        <div class="sermon-view">
            <main class="study-scroll" node_ref=scroller>
                <section
                    class="sermon-editor"
                    data-role="sermon-editor"
                    data-state=state
                    data-live=move || live().then_some("true")
                >
                    <Head e=e scroller=scroller field=field beside=beside />
                    {not_here(e)}
                    {body}
                </section>
            </main>
            {move || {
                beside
                    .get()
                    .then(|| {
                        view! {
                            <aside
                                class="sermon-view__slides"
                                data-role="sermon-slides"
                                aria-label="Slajdy"
                            >
                                <SermonSlides e=e />
                            </aside>
                        }
                    })
            }}
        </div>
    }
}
