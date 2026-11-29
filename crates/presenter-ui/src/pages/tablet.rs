use leptos::prelude::*;
use presenter_core::{LiveEvent, TimerState, TimersOverview};
use wasm_bindgen::JsCast;

use crate::api::bible::{self, BibleSlideDto, BibleSlideMetaBible};
use crate::api::sermons;
use crate::components::info_popover::InfoPopover;
use crate::components::version_label::VersionLabel;
use crate::state::tablet::TabletContext;
use crate::state::wall_tap::TapAction;
use crate::ws;

mod sermon_select;
mod slide_list;
mod wall_sender;
use slide_list::SlideList;
use wall_sender::WallSender;

/// The time limit of every read that can repeat (#1009), so none stays
/// open on a stalled connection. Shorter than the 10 s poll.
const READ_LIMIT_MS: u32 = 8_000;

/// Tablet page — touch-optimized Bible viewer with slide triggering.
#[component]
pub fn TabletPage() -> impl IntoView {
    let ctx = TabletContext::new();
    provide_context(ctx.clone());
    let wall = WallSender::new();
    provide_context(wall);

    // Set body class for tablet CSS
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "tablet");
    }

    // Apply initial scale to CSS custom property
    apply_scale(ctx.text_scale.get_untracked());

    // Inject PWA meta tags dynamically
    inject_pwa_meta_tags();

    // Register service worker
    register_service_worker();

    // #850 B1d: every live event applied in arrival order (the old
    // latest-value signal could lose one), a silence watchdog, and a resync
    // of the active passage + presentations after every reconnect.
    let bible_events = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let handler: ws::passive::LiveEventHandler = {
        let ctx = ctx.clone();
        let bible_events = bible_events.clone();
        std::rc::Rc::new(move |event: LiveEvent| match event {
            LiveEvent::Bible { broadcast } => {
                bible_events.set(bible_events.get().wrapping_add(1));
                ctx.active_broadcast.set(Some(broadcast));
            }
            LiveEvent::BibleCleared => {
                bible_events.set(bible_events.get().wrapping_add(1));
                ctx.active_broadcast.set(None);
                ctx.active_slide_id.set(None);
            }
            LiveEvent::BibleWall { wall: changed } => wall.wall_changed(&ctx, &changed),
            LiveEvent::BibleSlidesChanged { presentation_id } => {
                ctx.slides_cache.update(|cache| {
                    cache.remove(&presentation_id);
                });
                if ctx.current_presentation_id.get_untracked().as_deref() == Some(&presentation_id)
                {
                    let ctx = ctx.clone();
                    leptos::task::spawn_local(async move {
                        sermon_select::reload_open_slides(&ctx, &presentation_id).await;
                    });
                }
            }
            LiveEvent::Timers { overview } => {
                ctx.timers.set(Some(overview));
            }
            _ => {}
        })
    };
    let live = ws::passive::use_passive_websocket("tablet", handler);
    {
        let ws_connected = ctx.ws_connected;
        Effect::new(move |_| {
            ws_connected.set(live.state.get() == ws::passive::PassiveWsState::Connected);
        });
    }
    {
        let ctx = ctx.clone();
        Effect::new(move |_| {
            if live.connects.get() > 1 {
                let ctx = ctx.clone();
                let bible_events = bible_events.clone();
                leptos::task::spawn_local(async move {
                    resync_tablet(&ctx, wall, &bible_events).await;
                });
            }
        });
    }

    // Initial data loading
    {
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move { wall.read_wall(&ctx).await });
    }
    {
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            // Fetch active broadcast
            if let Ok(broadcast) = bible::get_broadcast().await {
                ctx.active_broadcast.set(broadcast);
            }

            // Fetch presentations
            if let Ok(presentations) = bible::list_presentations().await {
                // The list comes first: a hung sermon read must not hide it.
                ctx.presentations.set(presentations.clone());
                // A failed read only loses the preselection.
                let today: Vec<String> = sermons::todays_sermons()
                    .await
                    .map(|details| details.into_iter().map(|sermon| sermon.id).collect())
                    .unwrap_or_default();
                let first = sermon_select::initial_presentation(&presentations, &today).cloned();

                // Auto-select today's sermon, else the first presentation,
                // unless a tap chose while the read was on its way.
                let untouched = ctx.current_presentation_id.get_untracked().is_none();
                if let Some(pres) = first.filter(|_| untouched) {
                    ctx.current_presentation_id.set(Some(pres.id.clone()));
                    ctx.current_presentation_name.set(pres.name.clone());
                    load_presentation_slides(&ctx, &pres.id).await;
                }
            }
        });
    }

    // 10s polling for presentation list refresh
    {
        let ctx = ctx.clone();
        let _interval = gloo_timers::callback::Interval::new(10_000, move || {
            let ctx = ctx.clone();
            leptos::task::spawn_local(async move {
                refresh_presentations(&ctx).await;
            });
        });
        _interval.forget();
    }

    // Also refresh on visibility change
    {
        let ctx = ctx.clone();
        let closure = wasm_bindgen::closure::Closure::wrap(Box::new(move || {
            let document = crate::utils::window::document();
            if !document.hidden() {
                // #1009: a tap whose deadline passed while the page was
                // hidden ends now, before anything else of it is sent.
                wall.check(&ctx);
                let ctx = ctx.clone();
                leptos::task::spawn_local(async move {
                    refresh_presentations(&ctx).await;
                });
            }
        }) as Box<dyn Fn()>);
        let document = crate::utils::window::document();
        let _ = document
            .add_event_listener_with_callback("visibilitychange", closure.as_ref().unchecked_ref());
        closure.forget();
    }

    // Expose test helpers
    expose_tablet_test_state(&ctx);

    view! {
        <TabletTimerBar />
        <TabletHeader />
        <main class="tablet-layout">
            <TabletSidebar />
            <TabletMain />
        </main>
        <TabletToast />
        <span class="tablet__version-badge">
            <VersionLabel />
        </span>
    }
}

// ---------------------------------------------------------------------------
// Sub-components
// ---------------------------------------------------------------------------

fn current_hhmm() -> String {
    let d = js_sys::Date::new_0();
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}

fn format_mmss(seconds: i64) -> String {
    let abs = seconds.unsigned_abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    let s = abs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn compute_zone(overview: &TimersOverview) -> &'static str {
    let preach = &overview.preach_timer;
    if preach.state != TimerState::Running {
        return "neutral";
    }
    let Some(limit) = preach.limit_seconds else {
        return "neutral";
    };
    if limit == 0 {
        return "red";
    }
    let ratio = preach.seconds_elapsed.max(0) as f64 / limit as f64;
    if ratio >= 1.0 {
        "red"
    } else if ratio >= 0.9 {
        "orange"
    } else {
        "green"
    }
}

#[component]
fn TabletTimerBar() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let clock = RwSignal::new(current_hhmm());

    // Update wall clock every second
    let interval = gloo_timers::callback::Interval::new(1_000, move || {
        clock.set(current_hhmm());
    });
    interval.forget();

    let elapsed_text = move || {
        let timers = ctx.timers.get();
        match timers {
            Some(ref t) if t.preach_timer.state != TimerState::Idle => {
                format_mmss(t.preach_timer.seconds_elapsed)
            }
            _ => "\u{2014}".to_string(), // em-dash
        }
    };

    let state_label = move || {
        let timers = ctx.timers.get();
        match timers {
            Some(ref t) => match t.preach_timer.state {
                TimerState::Idle => "IDLE",
                TimerState::Running => "RUNNING",
                TimerState::Paused => "PAUSED",
                TimerState::Completed => "DONE",
            },
            None => "IDLE",
        }
    };

    let zone = move || ctx.timers.get().as_ref().map_or("neutral", compute_zone);

    let (network_mode, set_network_mode) = leptos::prelude::signal(String::new());
    leptos::task::spawn_local(async move {
        if let Ok(mode) = crate::api::network::fetch_network_mode().await {
            let _ = set_network_mode.try_set(mode);
        }
    });

    view! {
        <div class="tablet-timer-bar" data-zone=zone data-role="timer-bar">
            <span class="tablet-timer-bar__clock" data-role="timer-clock">{move || clock.get()}</span>
            <span class="tablet-timer-bar__elapsed" data-role="timer-elapsed">{elapsed_text}</span>
            <Show when=move || !network_mode.get().is_empty() fallback=|| ()>
                {move || {
                    let mode = network_mode.get();
                    let (class, label) = if mode == "local" {
                        ("network-indicator network-indicator--local", "LAN")
                    } else {
                        ("network-indicator network-indicator--remote", "WAN")
                    };
                    view! {
                        <span class=class data-role="network-indicator">{label}</span>
                    }
                }}
            </Show>
            <span class="tablet-timer-bar__state" data-role="timer-state">{state_label}</span>
            <InfoPopover network_mode=network_mode />
        </div>
    }
}

#[component]
fn TabletHeader() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let wall = use_ctx!(WallSender);
    let text_scale = ctx.text_scale;

    let on_scale_input = {
        let ctx = ctx.clone();
        move |ev: web_sys::Event| {
            let target = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok());
            if let Some(el) = target {
                if let Ok(val) = el.value().parse::<u32>() {
                    text_scale.set(val);
                    apply_scale(val);
                    ctx.persist_scale();
                }
            }
        }
    };

    let on_clear = {
        let ctx = ctx.clone();
        move |_| wall.tap(&ctx, TapAction::Clear)
    };
    let (pending_tap, failed_tap) = (ctx.pending_tap, ctx.failed_tap);

    view! {
        <header class="tablet-header">
            <h1>"Bible Tablet"</h1>
            <div class="tablet-header__actions">
                <button type="button" class="tablet-clear-btn"
                    class:is-pending=move || pending_tap.get() == Some(TapAction::Clear)
                    class:is-failed=move || failed_tap.get() == Some(TapAction::Clear)
                    data-role="clear-bible"
                    on:click=on_clear
                >"Clear"</button>
                <div class="tablet-scale">
                    <label for="scale-slider">"Text size"</label>
                    <input type="range" id="scale-slider" data-role="scale-slider"
                        min="50" max="200" step="10"
                        prop:value=move || text_scale.get().to_string()
                        on:input=on_scale_input
                    />
                    <span data-role="scale-value">
                        {move || format!("{}%", text_scale.get())}
                    </span>
                </div>
            </div>
        </header>
    }
}

#[component]
fn TabletSidebar() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let sidebar_open = ctx.sidebar_open;

    let on_close = move |_| {
        sidebar_open.set(false);
    };

    view! {
        <aside
            class="tablet-sidebar"
            class:is-collapsed=move || !sidebar_open.get()
        >
            <button type="button" class="tablet-sidebar__close"
                data-role="sidebar-close"
                on:click=on_close
            >"×"</button>
            <section class="tablet-panel">
                <h2>"Presentations"</h2>
                <div class="tablet-list" data-role="presentation-list">
                    <PresentationList />
                </div>
            </section>
        </aside>
    }
}

#[component]
fn PresentationList() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);

    view! {
        {move || {
            let presentations = ctx.presentations.get();
            if presentations.is_empty() {
                view! {
                    <p class="tablet-slides__empty">"No Bible presentations available."</p>
                }.into_any()
            } else {
                presentations.into_iter().map(|pres| {
                    let pres_id = pres.id.clone();
                    let pres_name = pres.name.clone();
                    let slide_count = pres.slide_count;
                    let sermon_label = crate::pages::bible_prepared_sermon::sermon_badge(&pres);
                    let is_active = {
                        let pid = pres_id.clone();
                        move || ctx.current_presentation_id.get().as_deref() == Some(&pid)
                    };
                    let on_click = {
                        let pid = pres_id.clone();
                        let pname = pres_name.clone();
                        let ctx = ctx.clone();
                        move |_| {
                            let current = ctx.current_presentation_id.get_untracked();
                            if current.as_deref() == Some(&pid) {
                                // Clicking same presentation closes sidebar
                                ctx.sidebar_open.set(false);
                                return;
                            }
                            ctx.current_presentation_id.set(Some(pid.clone()));
                            ctx.current_presentation_name.set(pname.clone());
                            ctx.sidebar_open.set(false);

                            let ctx = ctx.clone();
                            let pid = pid.clone();
                            leptos::task::spawn_local(async move {
                                load_presentation_slides(&ctx, &pid).await;
                            });
                        }
                    };
                    view! {
                        <div class="tablet-list-item">
                            <button type="button" class="tablet-button"
                                data-role="presentation-button"
                                data-presentation-id=pres_id
                                data-active=move || if is_active() { "true" } else { "false" }
                                on:click=on_click
                            >
                                <span class="tablet-button__label">{pres_name}</span>
                                {sermon_label.map(|label| view! {
                                    <span class="tablet-button__sermon" data-role="presentation-sermon">
                                        {label}
                                    </span>
                                })}
                                <span class="tablet-button__meta">{slide_count}</span>
                            </button>
                        </div>
                    }
                }).collect_view().into_any()
            }
        }}
    }
}

#[component]
fn TabletMain() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let sidebar_open = ctx.sidebar_open;

    let on_sidebar_toggle = move |_| {
        sidebar_open.set(true);
    };

    view! {
        <section class="tablet-main">
            <header class="tablet-main__header">
                <button type="button" class="tablet-back-button"
                    data-role="sidebar-toggle"
                    on:click=on_sidebar_toggle
                >"← Presentations"</button>
                <h2 data-role="context-title">
                    {move || ctx.current_presentation_name.get()}
                </h2>
            </header>
            <div class="tablet-slides" data-role="slides">
                <SlideList />
            </div>
        </section>
    }
}

#[component]
fn TabletToast() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);

    view! {
        <div class="tablet-toast" data-role="toast"
            data-visible=move || {
                if ctx.toast_message.get().is_some() { "true" } else { "false" }
            }
            data-variant=move || ctx.toast_variant.get()
        >
            {move || ctx.toast_message.get().unwrap_or_default()}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Helper functions
// ---------------------------------------------------------------------------

pub(super) fn html_escape_multiline(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
        .replace('\n', "<br />")
}

fn apply_scale(percent: u32) {
    if let Some(body) = crate::utils::window::document_body() {
        let scale = percent as f64 / 100.0;
        let _ = body
            .style()
            .set_property("--tablet-scale", &scale.to_string());
    }
}

pub(super) fn is_slide_active(
    slide: &BibleSlideDto,
    broadcast: &Option<presenter_core::BibleBroadcast>,
) -> bool {
    let Some(broadcast) = broadcast else {
        return false;
    };
    let Some(meta) = slide.metadata.as_ref().and_then(|m| m.bible.as_ref()) else {
        return false;
    };
    let ref_data = &broadcast.passage.reference;
    let trans = &broadcast.passage.translation;

    matches_bible_metadata(
        meta,
        trans.code.as_str(),
        &ref_data.book,
        ref_data.chapter,
        ref_data.verse_start,
        ref_data.verse_end,
    )
}

fn matches_bible_metadata(
    meta: &BibleSlideMetaBible,
    broadcast_translation: &str,
    broadcast_book: &str,
    broadcast_chapter: u16,
    broadcast_verse_start: u16,
    broadcast_verse_end: u16,
) -> bool {
    let translation_match = meta.translation_code.as_deref() == Some(broadcast_translation);
    let book_match = meta.book.as_deref() == Some(broadcast_book);
    let chapter_match = meta.chapter == Some(broadcast_chapter);
    // Use effective_verse_start/end which prefers `verses` array over flat fields
    let verse_start_match = meta.effective_verse_start() == Some(broadcast_verse_start);
    let verse_end_match = meta.effective_verse_end() == Some(broadcast_verse_end);

    translation_match && book_match && chapter_match && verse_start_match && verse_end_match
}

async fn load_presentation_slides(ctx: &TabletContext, presentation_id: &str) {
    let mine = sermon_select::next_slide_read();
    // Check cache first
    let cached = ctx
        .slides_cache
        .get_untracked()
        .get(presentation_id)
        .cloned();
    if let Some(slides) = cached {
        ctx.slides.set(slides);
        return;
    }

    // Clear stale slides so the UI shows the correct state while fetching
    ctx.slides.set(Vec::new());

    let answer = bible::get_presentation_within(presentation_id, READ_LIMIT_MS).await;
    if !sermon_select::is_newest_slide_read(mine) {
        return;
    }
    match answer {
        Ok(detail) => {
            ctx.slides_cache.update(|cache| {
                cache.insert(presentation_id.to_string(), detail.slides.clone());
            });
            ctx.slides.set(detail.slides);
        }
        Err(e) => {
            ctx.show_toast(&format!("Failed to load presentation: {e}"), "error");
        }
    }
}

fn trigger_slide(ctx: &TabletContext, wall: WallSender, slide_id: &str) {
    let Some(presentation_id) = ctx.current_presentation_id.get_untracked() else {
        ctx.show_toast("No presentation selected", "error");
        return;
    };
    let slide_id = slide_id.to_string();
    wall.tap(
        ctx,
        TapAction::Show {
            presentation_id,
            slide_id,
        },
    );
}

/// What a socket gap may have hidden (#850 B1d): the passage on the wall (a
/// live event during the read is newer, so the answer is dropped), a missed
/// clear's card mark, and any slide edit: no cached slides are trusted.
async fn resync_tablet(ctx: &TabletContext, wall: WallSender, bible_events: &std::cell::Cell<u32>) {
    // The revision first: what is read after it is at least that new.
    wall.read_wall(ctx).await;
    let events_at = bible_events.get();
    if let Ok(broadcast) = bible::get_broadcast_within(READ_LIMIT_MS).await {
        if bible_events.get() == events_at {
            if broadcast.is_none() {
                ctx.active_slide_id.set(None);
            }
            ctx.active_broadcast.set(broadcast);
        }
    }
    ctx.slides_cache.update(std::collections::HashMap::clear);
    if let Some(id) = ctx.current_presentation_id.get_untracked() {
        sermon_select::reload_open_slides(ctx, &id).await;
    }
    refresh_presentations(ctx).await;
}

/// One refresh at a time (#1009): on a stalled connection the poll and every
/// wake-up used to add one more hung request in front of the next tap.
async fn refresh_presentations(ctx: &TabletContext) {
    thread_local! {
        static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if !RUNNING.replace(true) {
        read_presentations(ctx).await;
        RUNNING.set(false);
    }
}

async fn read_presentations(ctx: &TabletContext) {
    let Ok(fresh) = bible::list_presentations_within(READ_LIMIT_MS).await else {
        return;
    };
    read_missing_slides(ctx);

    let old = ctx.presentations.get_untracked();
    sermon_select::refresh_open_sermon(ctx, &fresh).await;

    // Check if anything changed
    // A reorder in the Prepared tab (#874) keeps the set but changes the
    // sequence, so compare position by position.
    let changed = fresh.len() != old.len()
        || fresh
            .iter()
            .zip(old.iter())
            .any(|(f, o)| f.id != o.id || f.slide_count != o.slide_count);

    if !changed {
        return;
    }

    // Invalidate cache for changed presentations
    ctx.slides_cache.update(|cache| {
        for pres in &fresh {
            let old_match = old.iter().find(|o| o.id == pres.id);
            if old_match.is_none_or(|o| o.slide_count != pres.slide_count) {
                cache.remove(&pres.id);
            }
        }
    });

    ctx.presentations.set(fresh.clone());

    // If current presentation was removed, clear selection
    let current_id = ctx.current_presentation_id.get_untracked();
    if let Some(ref cid) = current_id {
        if !fresh.iter().any(|p| &p.id == cid) {
            ctx.current_presentation_id.set(None);
            ctx.current_presentation_name
                .set("Select a presentation".to_string());
            ctx.slides.set(Vec::new());
            return;
        }
    }

    // If current presentation slides were invalidated, reload
    if let Some(ref cid) = current_id {
        if !ctx.slides_cache.get_untracked().contains_key(cid) {
            load_presentation_slides(ctx, cid).await;
        }
    }
}

/// A read of the open presentation that timed out is repeated here: tapping
/// the open presentation again does not read it (#1009).
fn read_missing_slides(ctx: &TabletContext) {
    let Some(id) = ctx.current_presentation_id.get_untracked() else {
        return;
    };
    let missing = ctx.slides.with_untracked(Vec::is_empty)
        && ctx
            .slides_cache
            .with_untracked(|cache| !cache.contains_key(&id));
    if missing {
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            load_presentation_slides(&ctx, &id).await;
        });
    }
}

// ---------------------------------------------------------------------------
// PWA support
// ---------------------------------------------------------------------------

/// `(tag_name, text_content, &[(attr_name, attr_value)])`
type MetaTagSpec<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn inject_pwa_meta_tags() {
    let document = crate::utils::window::document();
    let head = match document.head() {
        Some(h) => h,
        None => return,
    };

    let tags: &[MetaTagSpec<'_>] = &[
        (
            "link",
            "",
            &[("rel", "manifest"), ("href", "/ui/tablet/manifest.json")],
        ),
        (
            "meta",
            "",
            &[("name", "apple-mobile-web-app-capable"), ("content", "yes")],
        ),
        (
            "meta",
            "",
            &[
                ("name", "apple-mobile-web-app-status-bar-style"),
                ("content", "black-translucent"),
            ],
        ),
        (
            "meta",
            "",
            &[
                ("name", "apple-mobile-web-app-title"),
                ("content", "Bible Tablet"),
            ],
        ),
        (
            "link",
            "",
            &[
                ("rel", "apple-touch-icon"),
                ("href", "/ui/tablet/apple-touch-icon.png"),
            ],
        ),
        (
            "meta",
            "",
            &[("name", "mobile-web-app-capable"), ("content", "yes")],
        ),
        (
            "meta",
            "",
            &[("name", "theme-color"), ("content", "#0f172a")],
        ),
    ];

    for (tag, _text, attrs) in tags {
        if let Ok(el) = document.create_element(tag) {
            for (key, val) in *attrs {
                let _ = el.set_attribute(key, val);
            }
            let _ = head.append_child(&el);
        }
    }

    // Update viewport meta to include PWA-specific settings
    if let Some(viewport) = document
        .query_selector("meta[name=\"viewport\"]")
        .ok()
        .flatten()
    {
        let _ = viewport.set_attribute(
            "content",
            "width=device-width, initial-scale=1.0, maximum-scale=1, user-scalable=no, viewport-fit=cover",
        );
    }
}

fn register_service_worker() {
    // Use inline JS to register service worker with update detection.
    // This avoids needing ServiceWorkerRegistration/ServiceWorker web-sys features.
    let _ = js_sys::eval(
        r#"
        if ('serviceWorker' in navigator) {
            navigator.serviceWorker.register('/ui/tablet/sw.js').then(function(reg) {
                reg.addEventListener('updatefound', function() {
                    var newWorker = reg.installing;
                    newWorker.addEventListener('statechange', function() {
                        if (newWorker.state === 'installed' && navigator.serviceWorker.controller) {
                            window.location.reload();
                        }
                    });
                });
            });
        }
        "#,
    );
}

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

fn expose_tablet_test_state(ctx: &TabletContext) {
    use wasm_bindgen::prelude::*;

    let window = crate::utils::window::window();

    // Expose __presenterTabletReady
    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterTabletReady"),
        &JsValue::TRUE,
    );

    // Expose __presenterTabletState as a getter function
    let current_id = ctx.current_presentation_id;
    let sidebar_open = ctx.sidebar_open;
    let text_scale = ctx.text_scale;

    let state_getter = wasm_bindgen::closure::Closure::wrap(Box::new(move || -> JsValue {
        let obj = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &obj,
            &"currentPresentationId".into(),
            &match current_id.get_untracked() {
                Some(id) => JsValue::from_str(&id),
                None => JsValue::NULL,
            },
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"sidebarOpen".into(),
            &JsValue::from_bool(sidebar_open.get_untracked()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"textScale".into(),
            &JsValue::from_f64(text_scale.get_untracked() as f64),
        );
        obj.into()
    }) as Box<dyn Fn() -> JsValue>);

    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterTabletState"),
        state_getter.as_ref(),
    );
    state_getter.forget();
}
