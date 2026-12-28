use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::catalog::songs_in;
use crate::state::operator::OperatorState;
use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_api::library::slides::{OrderSlides, SlideOrder};
use presenter_core::{SlideId, StageClientStatus};
use wasm_bindgen::closure::WasmClosure;
use wasm_bindgen::prelude::*;

pub fn expose_globals(ctx: &AppContext, op: &OperatorState) {
    let window = web_sys::window().expect("no global window");

    // __presenterLiveConnected
    let connected = ctx.ws_connected;
    let getter =
        Closure::wrap(
            Box::new(move || -> JsValue { JsValue::from_bool(connected.get_untracked()) })
                as Box<dyn Fn() -> JsValue>,
        );
    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterLiveConnected"),
        getter.as_ref(),
    );
    getter.forget();

    // __presenterTimers
    let timers_sig = ctx.on_now.timers;
    let timers_getter = Closure::wrap(Box::new(move || -> JsValue {
        match timers_sig.get_untracked() {
            Some(told) => serde_wasm_bindgen::to_value(&told.overview).unwrap_or(JsValue::NULL),
            None => JsValue::NULL,
        }
    }) as Box<dyn Fn() -> JsValue>);
    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterTimers"),
        timers_getter.as_ref(),
    );
    timers_getter.forget();

    // __presenterStageLayout
    let layout_sig = ctx.on_now.layout;
    let layout_getter = Closure::wrap(Box::new(move || -> JsValue {
        JsValue::from_str(&layout_sig.get_untracked())
    }) as Box<dyn Fn() -> JsValue>);
    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterStageLayout"),
        layout_getter.as_ref(),
    );
    layout_getter.forget();

    // __presenterOperatorState
    let view_sig = ctx.view;
    let mode_sig = ctx.mode;
    let catalog = ctx.catalog;
    let pres_sig = ctx.selected_presentation_id;
    let search_sig = op.search_query;
    let dialog = op.dialog;
    let state_getter = Closure::wrap(Box::new(move || -> JsValue {
        let obj = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &obj,
            &"view".into(),
            &JsValue::from_str(&view_sig.get_untracked()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"mode".into(),
            &JsValue::from_str(&mode_sig.get_untracked()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"activeLibraryId".into(),
            &id_or_null(catalog.library_id()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"activePlaylistId".into(),
            &id_or_null(catalog.playlist_id()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"currentPresentationId".into(),
            &id_or_null(pres_sig.get_untracked()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"searchQuery".into(),
            &JsValue::from_str(&search_sig.get_untracked()),
        );
        let _ = js_sys::Reflect::set(
            &obj,
            &"modalOpen".into(),
            &JsValue::from_bool(dialog.get_untracked().is_some()),
        );
        obj.into()
    }) as Box<dyn Fn() -> JsValue>);
    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterOperatorState"),
        state_getter.as_ref(),
    );
    state_getter.forget();

    // __presenterOperatorTestHelpers
    create_test_helpers(ctx, op);
}

fn id_or_null(id: Option<impl std::fmt::Display>) -> JsValue {
    id.map_or(JsValue::NULL, |id| JsValue::from_str(&id.to_string()))
}

fn create_test_helpers(ctx: &AppContext, op: &OperatorState) {
    let window = web_sys::window().expect("no global window");
    let helpers = js_sys::Object::new();
    playlist_helpers(&helpers, ctx);
    slide_helpers(&helpers, ctx);
    stage_monitor_helpers(&helpers, ctx);
    search_helpers(&helpers, ctx, op);
    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterOperatorTestHelpers"),
        &helpers,
    );
}

/// Hands a function to the page's helpers for as long as the page lives.
fn expose<F: WasmClosure + ?Sized>(helpers: &js_sys::Object, name: &str, func: Closure<F>) {
    let _ = js_sys::Reflect::set(helpers, &name.into(), func.as_ref());
    func.forget();
}

/// `addPresentationToPlaylist(playlistId, presentationId)`, `playlistPresentationCount(playlistId)`
fn playlist_helpers(helpers: &js_sys::Object, ctx: &AppContext) {
    let catalog = ctx.catalog;
    let add = move |playlist: String, song: String| -> js_sys::Promise {
        wasm_bindgen_futures::future_to_promise(async move {
            let (Ok(playlist), Ok(song)) = (playlist.parse(), song.parse()) else {
                return Ok(JsValue::FALSE);
            };
            let add = |entries: &mut Vec<Entry>| entries.push(Entry::song(song));
            let added = catalog.change_entries(playlist, add).await;
            Ok(JsValue::from_bool(added.is_ok()))
        })
    };
    let add: Box<dyn Fn(String, String) -> js_sys::Promise> = Box::new(add);
    expose(helpers, "addPresentationToPlaylist", Closure::wrap(add));

    let count = move |id: String| -> JsValue {
        let count = catalog.playlists.with_untracked(|playlists| {
            let playlist = playlists
                .iter()
                .find(|playlist| playlist.id.to_string() == id);
            playlist.map_or(0, songs_in)
        });
        JsValue::from_f64(count as f64)
    };
    let count: Box<dyn Fn(String) -> JsValue> = Box::new(count);
    expose(helpers, "playlistPresentationCount", Closure::wrap(count));
}

/// `reorderSlides(presentationId, slideIds)`, `slideOrder(presentationId)`
fn slide_helpers(helpers: &js_sys::Object, ctx: &AppContext) {
    let open = ctx.selected_presentation;
    let reorder = move |song: String, slide_ids: JsValue| -> js_sys::Promise {
        let slide_ids: Vec<SlideId> = serde_wasm_bindgen::from_value(slide_ids).unwrap_or_default();
        wasm_bindgen_futures::future_to_promise(async move {
            let Ok(song) = song.parse() else {
                return Ok(JsValue::FALSE);
            };
            let Ok(slides) = call(OrderSlides, song, SlideOrder { slide_ids }).await else {
                return Ok(JsValue::FALSE);
            };
            open.update(|open| {
                if let Some(open) = open.as_mut() {
                    open.slides = slides;
                }
            });
            Ok(JsValue::TRUE)
        })
    };
    let reorder: Box<dyn Fn(String, JsValue) -> js_sys::Promise> = Box::new(reorder);
    expose(helpers, "reorderSlides", Closure::wrap(reorder));

    let order = move |_song: String| -> JsValue {
        let ids: Vec<String> = open
            .get_untracked()
            .map(|open| open.slides.iter().map(|s| s.id.to_string()).collect())
            .unwrap_or_default();
        serde_wasm_bindgen::to_value(&ids).unwrap_or(JsValue::NULL)
    };
    let order: Box<dyn Fn(String) -> JsValue> = Box::new(order);
    expose(helpers, "slideOrder", Closure::wrap(order));
}

/// `stageMonitorCounts()`, `resetStageMonitorBaseline()`
fn stage_monitor_helpers(helpers: &js_sys::Object, ctx: &AppContext) {
    let connections = ctx.on_now.displays;
    let baseline = ctx.stage_monitor_baseline;
    let counted = move || {
        connections.with_untracked(|clients| {
            let connected = clients
                .iter()
                .filter(|client| client.status == StageClientStatus::Connected)
                .count();
            (connected, clients.len() - connected)
        })
    };

    let counts = move || -> JsValue {
        let (connected, issues) = counted();
        let (base_connected, base_issues) = baseline.get_untracked().unwrap_or((0, 0));
        let counts = js_sys::Object::new();
        for (name, count) in [
            ("connected", connected),
            ("issues", issues),
            ("baselineConnected", base_connected),
            ("baselineIssues", base_issues),
        ] {
            let _ = js_sys::Reflect::set(&counts, &name.into(), &JsValue::from_f64(count as f64));
        }
        counts.into()
    };
    let counts: Box<dyn Fn() -> JsValue> = Box::new(counts);
    expose(helpers, "stageMonitorCounts", Closure::wrap(counts));

    let reset = move || -> JsValue {
        let (connected, issues) = counted();
        baseline.set(Some((connected, issues)));
        crate::state::app_context::save_baseline_to_storage(connected, issues);
        JsValue::TRUE
    };
    let reset: Box<dyn Fn() -> JsValue> = Box::new(reset);
    expose(helpers, "resetStageMonitorBaseline", Closure::wrap(reset));
}

/// `clearSearch()`, `parseSongText(text)`
fn search_helpers(helpers: &js_sys::Object, ctx: &AppContext, op: &OperatorState) {
    let (query, open, results) = (op.search_query, op.search_open, ctx.search_results);
    let clear = move || -> JsValue {
        query.set(String::new());
        open.set(false);
        results.set(Vec::new());
        JsValue::TRUE
    };
    let clear: Box<dyn Fn() -> JsValue> = Box::new(clear);
    expose(helpers, "clearSearch", Closure::wrap(clear));

    let parse = |text: String| -> JsValue {
        let slides = super::song_parser::parse_song_text(&text);
        serde_wasm_bindgen::to_value(&slides).unwrap_or(JsValue::NULL)
    };
    let parse: Box<dyn Fn(String) -> JsValue> = Box::new(parse);
    expose(helpers, "parseSongText", Closure::wrap(parse));
}
