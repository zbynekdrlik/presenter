use crate::api::call::call;
use crate::components::catalog_open::{open_library, open_library_of_song};
use crate::components::presentation_list_drag::drag_song;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::{song_load, view_nav};
use crate::utils::dom_attr::bool_attr;
use leptos::prelude::*;
use presenter_api::library::libraries::{Search, SearchAsk};
use presenter_core::{SearchResult, SearchResultKind};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

/// Search results dropdown with debounced API queries.
#[component]
pub fn SearchResults() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    // Debounced library / song search (Biblia has no header search, #850 B2c).
    let timeout_handle: Rc<RefCell<Option<gloo_timers::callback::Timeout>>> =
        Rc::new(RefCell::new(None));

    Effect::new({
        let timeout_handle = Rc::clone(&timeout_handle);
        move || {
            let query = op.search_query.get();
            let trimmed = query.trim().to_string();

            // Cancel existing timer
            timeout_handle.borrow_mut().take();

            if trimmed.is_empty() {
                ctx.search_results.set(Vec::new());
                ctx.search_loading.set(false);
                return;
            }

            ctx.search_loading.set(true);

            let timer = gloo_timers::callback::Timeout::new(200, move || {
                leptos::task::spawn_local(async move {
                    let ask = SearchAsk {
                        query: trimmed.clone(),
                        limit: Some(30),
                    };
                    let results = call(Search, (), ask).await.unwrap_or_default();
                    // The answer to a text the field no longer holds.
                    let asked = op.search_query.with_untracked(|now| now.trim() == trimmed);
                    if asked {
                        ctx.search_results.set(results);
                        ctx.search_loading.set(false);
                    }
                });
            });
            *timeout_handle.borrow_mut() = Some(timer);
        }
    });

    // Outside-click handler to close search results
    {
        let search_results_close = ctx.search_results;
        let handler = wasm_bindgen::closure::Closure::<dyn Fn(web_sys::MouseEvent)>::new(
            move |ev: web_sys::MouseEvent| {
                if !op.search_open.get_untracked() {
                    return;
                }
                let target = ev
                    .target()
                    .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
                if let Some(el) = target {
                    let doc = crate::utils::window::document();
                    // Check if click is inside the search form or results
                    let in_search = doc
                        .query_selector("[data-role='global-search-form']")
                        .ok()
                        .flatten()
                        .map(|form| form.contains(Some(&el)))
                        .unwrap_or(false);
                    let in_results = doc
                        .query_selector("[data-role='global-search-results']")
                        .ok()
                        .flatten()
                        .map(|res| res.contains(Some(&el)))
                        .unwrap_or(false);
                    if !in_search && !in_results {
                        op.search_open.set(false);
                        op.search_query.set(String::new());
                        search_results_close.set(Vec::new());
                    }
                }
            },
        );
        let window = crate::utils::window::window();
        let _ =
            window.add_event_listener_with_callback("mousedown", handler.as_ref().unchecked_ref());
        handler.forget();
    }

    let pick = move |found: &SearchResult| {
        op.search_open.set(false);
        op.search_query.set(String::new());
        ctx.search_results.set(Vec::new());
        // A song picked from the header search on another section (desktop
        // Biblia, mockup v3) is shown on Piesne.
        view_nav::set_view(ctx.view, "worship");

        match found.presentation_id {
            Some(song) => {
                open_library_of_song(ctx, found.library_id);
                song_load::open(ctx, op, song, None);
            }
            None => open_library(ctx, found.library_id),
        }
    };

    // Right under the bar, wherever that is (a new version pushes it down).
    view! {
        <div class="found-anchor">
            <div
                class="found"
                data-role="global-search-results"
                data-visible=move || {
                    let asked = op.search_open.get() && !op.search_query.with(String::is_empty);
                    let has_field = !ctx.phone_shell.get() || ctx.view.with(|view| view == "worship");
                    bool_attr(asked && has_field)
                }
            >
                {move || {
                    let results = ctx.search_results.get();
                    if results.is_empty() {
                        let words = if ctx.search_loading.get() { "Hľadám\u{2026}" } else { "Nič sa nenašlo" };
                        return view! { <p class="found-none">{words}</p> }.into_any();
                    }
                    let (libraries, songs): (Vec<_>, Vec<_>) = results
                        .into_iter()
                        .partition(|found| matches!(found.kind, SearchResultKind::Library));
                    let group = |kind: &'static str, title: &'static str, found: Vec<SearchResult>| {
                        (!found.is_empty()).then(|| view! {
                            <section data-kind=kind>
                                <h3>{title}</h3>
                                {found.into_iter().map(|found| result(op, found, pick)).collect_view()}
                            </section>
                        })
                    };
                    view! {
                        {group("library", "Knižnice", libraries)}
                        {group("presentation", "Piesne", songs)}
                    }
                    .into_any()
                }}
            </div>
        </div>
    }
}

/// One thing that was found. A song can also be dragged into a playlist.
fn result(
    op: OperatorState,
    found: SearchResult,
    pick: impl Fn(&SearchResult) + 'static,
) -> impl IntoView {
    let song = found.presentation_id;
    let (title, library) = match song {
        Some(_) => (
            found.presentation_name.clone(),
            Some(found.library_name.clone()),
        ),
        None => (Some(found.library_name.clone()), None),
    };
    let line = found.snippet.clone();
    view! {
        <div
            class="found-row"
            data-role="search-result-item"
            data-kind=format!("{:?}", found.kind).to_lowercase()
            data-presentation-id=song.map(|id| id.to_string()).unwrap_or_default()
            draggable=song.is_some().to_string()
            on:click=move |_| pick(&found)
            on:dragstart=move |ev: web_sys::DragEvent| {
                if let Some(song) = song {
                    drag_song(&ev, song, "copy");
                    op.dragging_from_search.set(true);
                }
            }
            on:dragend=move |_| op.dragging_from_search.set(false)
        >
            <b data-role="search-result-title">{title}</b>
            <i data-role="search-result-library">{library}</i>
            <span data-role="search-result-line">{line}</span>
        </div>
    }
}
