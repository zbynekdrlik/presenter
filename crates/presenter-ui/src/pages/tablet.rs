use leptos::prelude::*;
use presenter_api::bible::prepared::{ListAsk, ListPrepared, ReadPrepared};
use presenter_api::bible::sermons::ReadTodaysSermons;
use presenter_core::{BiblePresentationId, BibleSlideId, LiveEvent};
use wasm_bindgen::JsCast;

use crate::api::call::{call, call_within};
use crate::components::talk::Shield;
use crate::live::{self, line::LineState};
use crate::state::tablet::{Reading, TabletContext, NOTHING_OPEN};
use crate::state::wall_tap::TapAction;
use crate::utils::dom_attr::bool_attr;
use crate::utils::window::window;

mod bar;
mod open_list;
mod sermon_select;
mod slide_list;
mod wall_sender;
use bar::TabletBar;
use open_list::OpenList;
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

    // The verse is not in the common store (`OnNow`): here a tap that the
    // server confirmed says what is on the wall as well, also when the line is
    // down (#1009).
    let line = {
        let ctx = ctx.clone();
        live::events("tablet", move |event| match event {
            LiveEvent::Bible { broadcast } => {
                wall.shown();
                ctx.active_broadcast.set(Some(broadcast));
            }
            LiveEvent::BibleCleared => {
                wall.shown();
                ctx.active_broadcast.set(None);
                // Said again to every new line. An empty slide is what "no verse"
                // looks like; if somebody else cleared, `BibleWall` tells.
                if !ctx
                    .own_slide
                    .get_untracked()
                    .is_some_and(|own| own.is_empty)
                {
                    ctx.own_slide.set(None);
                }
            }
            LiveEvent::BibleWall { wall: changed } => wall.wall_changed(&ctx, &changed),
            LiveEvent::BibleSlidesChanged { presentation_id } => {
                // The event also tells of songs; those are not in the cache.
                let Ok(id) = presentation_id.parse::<BiblePresentationId>() else {
                    return;
                };
                ctx.slides_cache.update(|cache| {
                    cache.remove(&id);
                });
                if ctx.current_presentation_id.get_untracked() == Some(id) {
                    let ctx = ctx.clone();
                    leptos::task::spawn_local(async move {
                        sermon_select::reload_open_slides(&ctx, id).await;
                    });
                }
            }
            LiveEvent::Timers { overview } => {
                ctx.timers.set(Some(overview));
            }
            _ => {}
        })
    };
    {
        let (is_cut_off, state) = (ctx.is_cut_off, line.state());
        Effect::new(move |_| is_cut_off.set(state.get() == LineState::Disconnected));
    }
    {
        let (ctx, connects) = (ctx.clone(), line.connects());
        Effect::new(move |_| {
            if connects.get() > 1 {
                let ctx = ctx.clone();
                leptos::task::spawn_local(async move { read_lists_again(&ctx).await });
            }
        });
    }

    {
        let (list, shield) = (ctx.sidebar_open, ctx.shield);
        Effect::new(move |before: Option<bool>| {
            let is_open = list.get();
            if before.is_some_and(|before| before != is_open) {
                shield.raise();
            }
            is_open
        });
    }

    // Initial data loading
    {
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            // Fetch presentations
            let answer = call(ListPrepared, (), ListAsk::default()).await;
            if answer.is_err() {
                ctx.list_read.set(Reading::Failed);
            }
            if let Ok(presentations) = answer {
                // The list comes first: a hung sermon read must not hide it.
                ctx.list_read.set(Reading::Done);
                ctx.presentations.set(presentations.clone());
                // A failed read only loses the preselection.
                let today: Vec<BiblePresentationId> = call(ReadTodaysSermons, (), ())
                    .await
                    .map(|sermons| sermons.iter().map(|sermon| sermon.id).collect())
                    .unwrap_or_default();
                let first = sermon_select::initial_presentation(&presentations, &today).cloned();

                // Auto-select today's sermon, else the first presentation,
                // unless a tap chose while the read was on its way.
                let untouched = ctx.current_presentation_id.get_untracked().is_none();
                if let Some(pres) = first.filter(|_| untouched) {
                    ctx.open(pres.id, pres.name);
                    load_presentation_slides(&ctx, pres.id).await;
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
        <TabletBar />
        <main class="tablet-layout">
            <OpenList />
            <section class="tablet-main" data-role="slides">
                <SlideList />
            </section>
        </main>
        <TabletToast />
        <Shield shield=ctx.shield />
    }
}

/// wstack's message with a time of ours: that a tap failed is said until the
/// next one (#1009).
#[component]
fn TabletToast() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let (message, variant) = (ctx.toast_message, ctx.toast_variant);
    let is_seen = move || message.with(Option::is_some);
    let is_bad = move || variant.with(|variant| variant == "error");
    // It stays until the next tap and says "ťukni znova", so somebody taps it.
    let put_away = move |_| {
        ctx.shield.raise();
        ctx.hide_toast();
    };
    view! {
        <div
            class="ws-message"
            class:ws-seen=is_seen
            class:ws-good=move || !is_bad()
            class:ws-bad=is_bad
            role="status"
            data-role="toast"
            data-visible=move || bool_attr(is_seen())
            data-variant=move || variant.get()
            on:click=put_away
        >
            {move || message.get().unwrap_or_default()}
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

async fn load_presentation_slides(ctx: &TabletContext, presentation_id: BiblePresentationId) {
    let mine = sermon_select::next_slide_read();
    // Check cache first
    let cached = ctx
        .slides_cache
        .get_untracked()
        .get(&presentation_id)
        .cloned();
    if let Some(slides) = cached {
        ctx.slides_read.set(Reading::Done);
        ctx.slides.set(slides);
        return;
    }

    // Clear stale slides so the UI shows the correct state while fetching. A
    // read that repeats a failed one says that it failed until it is through.
    if ctx.slides_read.get_untracked() != Reading::Failed {
        ctx.slides_read.set(Reading::Underway);
    }
    ctx.slides.set(Vec::new());

    let answer = call_within(ReadPrepared, presentation_id, (), READ_LIMIT_MS).await;
    if !sermon_select::is_newest_slide_read(mine) {
        return;
    }
    match answer {
        Ok(detail) => {
            ctx.slides_cache.update(|cache| {
                cache.insert(presentation_id, detail.slides.clone());
            });
            ctx.slides_read.set(Reading::Done);
            ctx.slides.set(detail.slides);
        }
        Err(e) => {
            ctx.slides_read.set(Reading::Failed);
            ctx.show_toast(&e.told("Načítanie prezentácie zlyhalo"), "error");
        }
    }
}

fn trigger_slide(ctx: &TabletContext, wall: WallSender, slide_id: BibleSlideId, is_empty: bool) {
    let Some(presentation_id) = ctx.current_presentation_id.get_untracked() else {
        ctx.show_toast("Nie je vybraná žiadna prezentácia", "error");
        return;
    };
    wall.tap(
        ctx,
        TapAction::Show {
            presentation_id,
            slide_id,
            is_empty,
        },
    );
}

/// Nobody told of a change of the slides while there was no line, so no slides
/// kept here are trusted.
async fn read_lists_again(ctx: &TabletContext) {
    ctx.slides_cache.update(std::collections::HashMap::clear);
    if let Some(id) = ctx.current_presentation_id.get_untracked() {
        sermon_select::reload_open_slides(ctx, id).await;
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
    let Ok(fresh) = call_within(ListPrepared, (), ListAsk::default(), READ_LIMIT_MS).await else {
        // A list that was read once stays as it is.
        if ctx.list_read.get_untracked() == Reading::Underway {
            ctx.list_read.set(Reading::Failed);
        }
        return;
    };
    ctx.list_read.set(Reading::Done);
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
    if let Some(cid) = current_id {
        if !fresh.iter().any(|p| p.id == cid) {
            ctx.current_presentation_id.set(None);
            ctx.current_presentation_name.set(NOTHING_OPEN.to_string());
            ctx.slides.set(Vec::new());
            return;
        }
    }

    // If current presentation slides were invalidated, reload
    if let Some(cid) = current_id {
        if !ctx.slides_cache.get_untracked().contains_key(&cid) {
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
            load_presentation_slides(&ctx, id).await;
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
            &[("name", "theme-color"), ("content", "#0e1726")],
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
                Some(id) => JsValue::from_str(&id.to_string()),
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
