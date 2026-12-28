use crate::api::call::call;
use crate::components::catalog_open::{open_library, open_library_of_song};
use crate::components::presentation_list_drag::drag_song;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::{song_load, view_nav};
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

    // The anchor is an in-flow row right under the header, so the panel follows
    // the header wherever it is (the new-version banner pushes it down).
    view! {
        <div class="operator__search-anchor">
        <div
            data-role="global-search-results"
            data-visible=move || {
                let open = op.search_open.get();
                let has_query = !op.search_query.get().is_empty();
                let shown_here = !ctx.phone_shell.get() || ctx.view.get() != "bible";
                if open && has_query && shown_here { "true" } else { "false" }
            }
            class="operator__search-results"
        >
            {move || {
                    // Render library/song search results
                    let results = ctx.search_results.get();
                    if results.is_empty() && ctx.search_loading.get() {
                        return view! { <div class="operator__search-loading">"Hľadám\u{2026}"</div> }.into_any();
                    }
                    if results.is_empty() {
                        return view! { <div class="operator__search-empty">"Nič sa nenašlo"</div> }.into_any();
                    }

                    let (libraries, presentations): (Vec<_>, Vec<_>) = results
                        .into_iter()
                        .partition(|found| matches!(found.kind, SearchResultKind::Library));

                    let render_result = |result: SearchResult| {
                        let kind = format!("{:?}", result.kind).to_lowercase();
                        let song = result.presentation_id;
                        let title = result.presentation_name.clone();
                        let library = result.library_name.clone();
                        let snippet = result.snippet.clone();

                        view! {
                            <div
                                data-role="search-result-item"
                                data-kind=kind
                                data-presentation-id=song.map(|id| id.to_string()).unwrap_or_default()
                                class="operator__search-result"
                                draggable=song.is_some().to_string()
                                on:click=move |_| pick(&result)
                                on:dragstart=move |ev: web_sys::DragEvent| {
                                    if let Some(song) = song {
                                        drag_song(&ev, song, "copy");
                                        op.dragging_from_search.set(true);
                                    }
                                }
                                on:dragend=move |_| op.dragging_from_search.set(false)
                            >
                                <span class="operator__search-result-title">{title}</span>
                                <span class="operator__search-result-meta">{library}</span>
                                <span class="operator__search-result-snippet">{snippet}</span>
                            </div>
                        }
                    };

                    view! {
                        <>
                            {(!libraries.is_empty()).then(|| view! {
                                <section class="operator__search-group" data-kind="library">
                                    <h3>"Knižnice"</h3>
                                    {libraries.into_iter().map(render_result).collect_view()}
                                </section>
                            })}
                            {(!presentations.is_empty()).then(|| view! {
                                <section class="operator__search-group" data-kind="presentation">
                                    <h3>"Piesne"</h3>
                                    {presentations.into_iter().map(render_result).collect_view()}
                                </section>
                            })}
                        </>
                    }.into_any()
            }}
        </div>
        </div>
    }
}
