use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::components::catalog_resizer::{CatalogResizer, LibraryResizer};
use crate::components::header::Header;
use crate::components::library_list::LibraryList;
use crate::components::library_modal::LibraryModals;
use crate::components::more_sheet::{close_more_sheet, MoreSheet};
use crate::components::nameplates::operator_view::OperatorNameplates;
use crate::components::phone_column;
use crate::components::phone_tab_bar::PhoneTabBar;
use crate::components::playlist_list::PlaylistList;
use crate::components::playlist_modal::PlaylistModals;
use crate::components::presentation_list::PresentationList;
use crate::components::presentation_modal::PresentationModals;
use crate::components::search::SearchResults;
use crate::components::slide_list::SlideList;
use crate::components::stage_follow::setup_follow_on_live;
use crate::components::stage_preview::{PreviewPlace, StagePreview};
use crate::components::timer_panel::TimerPanel;
use crate::components::toast::Toast;
use crate::components::version_label::VersionLabel;
use crate::pages::ai::AiPage;
use crate::pages::bible::BiblePage;
use crate::pages::settings::SettingsPage;
use crate::state::arrow_step::arrow_target;
use crate::state::global_keys::{global_key, GlobalKey, KeyScope};
use crate::state::operator::OperatorState;
use crate::state::{song_load, AppContext};
use crate::ws;

/// True from the first time `view` is `name`, for the rest of the page's life.
fn opened_once(view: RwSignal<String>, name: &'static str) -> Memo<bool> {
    Memo::new(move |was: Option<&bool>| was.copied().unwrap_or(false) || view.get() == name)
}

#[component]
pub fn OperatorPage(#[prop(default = String::new())] initial_view: String) -> impl IntoView {
    let ctx = AppContext::new();
    let op = OperatorState::new();

    // Override view from URL path if provided (e.g., /ui/operator/bible → "bible")
    if !initial_view.is_empty() {
        ctx.view.set(initial_view);
    }

    // Provide context for all child components
    provide_context(ctx);
    provide_context(op);

    // Set body attributes
    setup_body_attributes(ctx);
    // #850 §6.1: phone or desktop shell (`body[data-shell]`).
    crate::state::phone_shell::install_phone_shell(ctx.phone_shell);
    crate::state::keyboard_inset::install_keyboard_inset();

    // Reactive body attribute sync
    {
        let view = ctx.view;
        let mode = ctx.mode;
        let line_limit = op.line_limit;
        let slide_columns = op.slide_columns;
        Effect::new(move || {
            if let Some(body) = crate::utils::window::document_body() {
                let _ = body.set_attribute("data-view", &view.get());
                let _ = body.set_attribute("data-mode", &mode.get());

                // Sync bible view class (used by bible.css for layout)
                if view.get() == "bible" {
                    let _ = body.class_list().add_1("operator--bible");
                } else {
                    let _ = body.class_list().remove_1("operator--bible");
                }

                // Sync line-limit CSS custom property
                let ll = line_limit.get();
                let _ = body
                    .style()
                    .set_property("--operator-line-limit-ch", &ll.to_string());

                // #832: this browser's slides-per-row choice for every grid.
                crate::components::slide_columns::apply_slide_columns(&body, slide_columns.get());
            }
        });
    }

    // #850 B1d: every live event applied in arrival order, a silence watchdog,
    // and a resync after every reconnect (`operator_live.rs`).
    let gens = super::operator_live::SyncGenerations::default();
    let live_sink: super::operator_live::LiveSink = StoredValue::new_local(None);
    let live = ws::passive::use_passive_websocket(
        "operator",
        super::operator_live::live_event_handler(ctx, &gens, live_sink),
    );
    super::operator_live::setup_live_sync(ctx, live, &gens);
    setup_follow_on_live(ctx);

    load_initial_data(ctx);
    song_load::restore(ctx, op);

    // Stage monitor polling
    setup_stage_monitor(ctx);

    // Keyboard shortcuts
    setup_keyboard_shortcuts(ctx, op);

    // Popstate listener for browser back/forward (GAP 7)
    setup_popstate_listener(ctx, op);

    // Expose test helpers
    crate::utils::test_helpers::expose_globals(&ctx, &op);

    let phone = ctx.phone_shell;
    Effect::new(move |_| phone_column::keep_slides_in_place(phone));

    // The left column's sizes on a desktop (#944): each list is capped on its
    // own, so it takes only the rows it has up to its size (operator_frame.css).
    let catalog_top_style = move || {
        let libraries = op.catalog_libraries_height.get();
        let playlists = op.catalog_playlists_height.get();
        format!("--catalog-libraries-max: {libraries}px; --catalog-playlists-max: {playlists}px")
    };

    // #850 S8: Settings and AI mount the first time their view opens and then
    // stay mounted (the Menovky latch, #871). Settings' cards are a third of the
    // requests a cold load fires, and on LAN http (HTTP/1.1, six connections per
    // host) the Bible console's book list waits behind them.
    let settings_opened = opened_once(ctx.view, "settings");
    let ai_opened = opened_once(ctx.view, "ai");

    view! {
        <Header />
        <SearchResults />
        <main class="operator__main">
            <section
                class="operator__worship"
                data-view-panel="worship"
                on:scroll=move |_| phone_column::column_scrolled(phone)
            >
                <section class="operator__catalog" data-role="catalog">
                    <div
                        class="operator__catalog-top"
                        data-role="catalog-top"
                        style=catalog_top_style
                    >
                        <LibraryList />
                        <Show when=move || !ctx.phone_shell.get()>
                            <LibraryResizer />
                        </Show>
                        <PlaylistList />
                    </div>
                    <Show when=move || !ctx.phone_shell.get()>
                        <CatalogResizer />
                    </Show>
                    <PresentationList />
                    // #875 H2: the live stage mirror at the bottom of the
                    // lists, the column's full width (desktop; a phone keeps
                    // its controls in the header). Mounted only while Piesne
                    // is shown: one copy, one mirror socket at a time.
                    <Show when=move || !ctx.phone_shell.get() && ctx.view.get() == "worship">
                        <StagePreview place=PreviewPlace::Worship />
                    </Show>
                </section>
                <SlideList />
            </section>
            <section class="operator__panel operator__panel--bible" data-view-panel="bible">
                <BiblePage />
            </section>
            <section class="operator__panel operator__panel--timers" data-view-panel="timers">
                <TimerPanel />
            </section>
            <section class="operator__panel operator__panel--ai" data-view-panel="ai">
                <Show when=move || ai_opened.get()>
                    <AiPage />
                </Show>
            </section>
            // #871: the `stream` plates in Stream Deck grid order.
            <section class="operator__panel operator__panel--menovky" data-view-panel="menovky">
                <OperatorNameplates live_sink=live_sink connects=live.connects />
            </section>
            <section class="operator__panel operator__panel--settings" data-view-panel="settings">
                <Show when=move || settings_opened.get()>
                    <SettingsPage embedded=true />
                </Show>
            </section>
        </main>
        <PhoneTabBar />
        <MoreSheet />
        <Toast />
        <LibraryModals />
        <PlaylistModals />
        <PresentationModals />
        <footer class="operator__version">
            <VersionLabel />
        </footer>
    }
}

fn setup_body_attributes(ctx: AppContext) {
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "operator");
        let _ = body.set_attribute("data-view", &ctx.view.get_untracked());
        let _ = body.set_attribute("data-mode", &ctx.mode.get_untracked());
    }
}

fn load_initial_data(ctx: AppContext) {
    let catalog = ctx.catalog;
    leptos::task::spawn_local(async move {
        let _ = catalog.read_libraries().await;
    });
    leptos::task::spawn_local(async move {
        let _ = catalog.read_favorites().await;
    });
    leptos::task::spawn_local(async move {
        let _ = catalog.read_playlists().await;
    });

    // Stage snapshot
    let stage_snapshot = ctx.stage_snapshot;
    leptos::task::spawn_local(async move {
        if let Ok(snap) = crate::api::stage::get_snapshot().await {
            stage_snapshot.set(Some(snap));
        }
    });
    crate::components::stage_follow::seed_follow_stage(ctx);

    // Timers
    let timers = ctx.timers;
    leptos::task::spawn_local(async move {
        if let Ok(t) = crate::api::timers::get_timers().await {
            timers.set(Some(t));
        }
    });

    // Stage layouts
    let layouts = ctx.stage_layouts;
    let layout_code = ctx.stage_layout_code;
    leptos::task::spawn_local(async move {
        if let Ok(ls) = crate::api::stage::get_layouts().await {
            layouts.set(ls);
        }
        if let Ok(resp) = crate::api::stage::get_layout().await {
            layout_code.set(resp.code);
        }
    });

    // #799: API layouts' text mode (original / translation / both)
    let text_mode = ctx.stage_text_mode;
    leptos::task::spawn_local(async move {
        if let Ok(resp) = crate::api::stage::get_text_mode().await {
            text_mode.set(resp.mode);
        }
    });

    // AbleSet status
    let ableset_status = ctx.ableset_status;
    leptos::task::spawn_local(async move {
        if let Ok(status) = crate::api::settings::get_ableset_status().await {
            ableset_status.set(Some(status));
        }
    });

    // Broadcast live
    let broadcast_live = ctx.broadcast_live;
    leptos::task::spawn_local(async move {
        if let Ok(resp) = crate::api::stage::get_broadcast_live().await {
            broadcast_live.set(resp.enabled);
        }
    });
}

fn setup_stage_monitor(ctx: AppContext) {
    let connections = ctx.stage_connections;

    // Initial fetch
    leptos::task::spawn_local(async move {
        if let Ok(conns) = crate::api::stage::get_connections().await {
            connections.set(conns);
        }
    });

    // Periodic refresh every 60s
    let connections = ctx.stage_connections;
    let interval = Closure::<dyn Fn()>::new(move || {
        let connections = connections;
        leptos::task::spawn_local(async move {
            if let Ok(conns) = crate::api::stage::get_connections().await {
                connections.set(conns);
            }
        });
    });

    let window = crate::utils::window::window();
    let _ = window.set_interval_with_callback_and_timeout_and_arguments_0(
        interval.as_ref().unchecked_ref(),
        60_000,
    );
    interval.forget();
}

fn setup_keyboard_shortcuts(ctx: AppContext, op: OperatorState) {
    let handler =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            let key = ev.key();

            // Escape: close the "Viac" sheet, then modals, then search
            if key == crate::utils::keyboard::KEY_ESCAPE {
                if op.more_sheet_open.get_untracked() {
                    close_more_sheet(&op);
                    ev.prevent_default();
                    return;
                }
                if op.dialog.get_untracked().is_some() {
                    op.dialog.set(None);
                    ev.prevent_default();
                    return;
                }
                if op.search_open.get_untracked() {
                    op.search_open.set(false);
                    op.search_query.set(String::new());
                    ctx.search_results.set(Vec::new());
                    ev.prevent_default();
                    return;
                }
            }

            // Don't process shortcuts when in input fields (except Escape above)
            if let Some(active) = crate::utils::window::document().active_element() {
                let tag = active.tag_name();
                if tag == "INPUT" || tag == "TEXTAREA" || tag == "SELECT" {
                    return;
                }
            }

            // #850 B2d: the key belongs to the shown section.
            let view = ctx.view.get_untracked();
            let scope = KeyScope {
                view: &view,
                live: ctx.mode.get_untracked() == "live",
                bible_live_tab: element("[data-bible-panel='live'][data-visible='true']").is_some(),
                focus: crate::utils::keyboard::focus_kind(),
                overlay_open: op.dialog.get_untracked().is_some()
                    || op.more_sheet_open.get_untracked()
                    || presentation_modal_open()
                    // #921: the open ▾ translation list takes the keys too.
                    || element(".console-translations__popover").is_some(),
            };
            run_global_key(ctx, &ev, global_key(scope, &key));
        });

    let window = crate::utils::window::window();
    let _ = window.add_event_listener_with_callback("keydown", handler.as_ref().unchecked_ref());
    handler.forget();
}

/// Carry out a window key's action (#850 B2d, `state::global_keys`).
fn run_global_key(ctx: AppContext, ev: &web_sys::KeyboardEvent, action: GlobalKey) {
    match action {
        GlobalKey::SongSlide { forward } => {
            ev.prevent_default();
            navigate_slides(ctx, forward);
        }
        GlobalKey::FocusSearch => {
            ev.prevent_default();
            focus("[data-role='global-search-query']");
        }
        GlobalKey::ConsoleStep { forward } => {
            ev.prevent_default();
            let role = if forward {
                "console-next"
            } else {
                "console-prev"
            };
            // The button's own click: the same refusals (nothing
            // loaded, a show on its way, the end of the book).
            if let Some(button) =
                element(&format!("[data-bible-panel='live'] [data-role='{role}']"))
            {
                button.click();
            }
        }
        GlobalKey::FocusConsole => {
            ev.prevent_default();
            focus("[data-bible-panel='live'] [data-role='console-field']");
        }
        GlobalKey::Nothing => {}
    }
}

/// Biblia's "Upraviť prezentáciu" dialog is open (`bible_prepared.rs`).
fn presentation_modal_open() -> bool {
    element("[data-role='presentation-modal']")
        .and_then(|modal| modal.style().get_property_value("display").ok())
        .is_some_and(|display| display != "none")
}

/// The first element matching `selector`, as an `HtmlElement`.
fn element(selector: &str) -> Option<web_sys::HtmlElement> {
    crate::utils::window::document()
        .query_selector(selector)
        .ok()
        .flatten()
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
}

fn focus(selector: &str) {
    if let Some(el) = element(selector) {
        let _ = el.focus();
    }
}

fn setup_popstate_listener(ctx: AppContext, op: OperatorState) {
    let view = ctx.view;
    let more_sheet_open = op.more_sheet_open;
    let handler =
        Closure::<dyn Fn(web_sys::PopStateEvent)>::new(move |_ev: web_sys::PopStateEvent| {
            // Derive view from the current URL pathname
            let v =
                crate::state::view_nav::view_from_path(&crate::utils::window::current_pathname());
            view.set(v.clone());
            crate::state::session::set("view", &v);
            // Back closes the "Viac" sheet (#850 §6.3).
            more_sheet_open.set(false);
        });
    let window = crate::utils::window::window();
    let _ = window.add_event_listener_with_callback("popstate", handler.as_ref().unchecked_ref());
    handler.forget();
}

fn navigate_slides(ctx: AppContext, forward: bool) {
    let pres = ctx.selected_presentation.get_untracked();
    let playlist_id = ctx.catalog.playlist_id();
    // #496: keep targeting the same playlist occurrence as the operator
    // advances slides within the selected song (None outside a playlist).
    let entry_index = ctx.selected_entry_index.get_untracked();

    let Some(presentation) = pres else { return };
    let slides = &presentation.slides;
    let pres_id = presentation.id;
    let slide_ids: Vec<_> = slides.iter().map(|slide| slide.id).collect();
    let stage = crate::components::stage_follow::arrow_stage(ctx);
    let may_start = ctx
        .song_to_start
        .with_value(|to_start| to_start.may_start(pres_id));

    if let Some(idx) = arrow_target(forward, &slide_ids, stage, may_start) {
        let slide_id = slide_ids[idx];
        let next_slide_id = slide_ids.get(idx + 1).copied();

        leptos::task::spawn_local(async move {
            let _ = crate::api::stage::update_state(&crate::api::stage::StageStateRequest {
                presentation_id: pres_id,
                current_slide_id: slide_id,
                next_slide_id,
                playlist_id,
                entry_index,
            })
            .await;
        });
    }
}
