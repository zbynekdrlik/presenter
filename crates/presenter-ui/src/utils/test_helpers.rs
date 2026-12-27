use crate::api::call::call;
use crate::state::catalog::songs_in;
use crate::state::operator::OperatorState;
use crate::state::AppContext;
use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_api::library::slides::{OrderSlides, SlideOrder};
use presenter_core::SlideId;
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
    let timers_sig = ctx.timers;
    let timers_getter = Closure::wrap(Box::new(move || -> JsValue {
        match timers_sig.get_untracked() {
            Some(t) => serde_wasm_bindgen::to_value(&t).unwrap_or(JsValue::NULL),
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
    let layout_sig = ctx.stage_layout_code;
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

    // addPresentationToPlaylist(playlistId, presentationId)
    {
        let catalog = ctx.catalog;
        let func = Closure::wrap(Box::new(
            move |playlist: String, song: String| -> js_sys::Promise {
                wasm_bindgen_futures::future_to_promise(async move {
                    let (Ok(playlist), Ok(song)) = (playlist.parse(), song.parse()) else {
                        return Ok(JsValue::FALSE);
                    };
                    let add = |entries: &mut Vec<Entry>| entries.push(Entry::song(song));
                    let added = catalog.change_entries(playlist, add).await;
                    Ok(JsValue::from_bool(added.is_ok()))
                })
            },
        ) as Box<dyn Fn(String, String) -> js_sys::Promise>);
        let _ = js_sys::Reflect::set(&helpers, &"addPresentationToPlaylist".into(), func.as_ref());
        func.forget();
    }

    // playlistPresentationCount(playlistId)
    {
        let playlists = ctx.catalog.playlists;
        let func = Closure::wrap(Box::new(move |id: String| -> JsValue {
            let count = playlists.with_untracked(|playlists| {
                let playlist = playlists
                    .iter()
                    .find(|playlist| playlist.id.to_string() == id);
                playlist.map_or(0, songs_in)
            });
            JsValue::from_f64(count as f64)
        }) as Box<dyn Fn(String) -> JsValue>);
        let _ = js_sys::Reflect::set(&helpers, &"playlistPresentationCount".into(), func.as_ref());
        func.forget();
    }

    // reorderSlides(presentationId, slideIds)
    {
        let presentation = ctx.selected_presentation;
        let func = Closure::wrap(Box::new(
            move |pres_id: String, slide_ids_js: JsValue| -> js_sys::Promise {
                let presentation = presentation;
                let slide_ids: Vec<SlideId> =
                    serde_wasm_bindgen::from_value(slide_ids_js).unwrap_or_default();
                wasm_bindgen_futures::future_to_promise(async move {
                    let Ok(song) = pres_id.parse() else {
                        return Ok(JsValue::FALSE);
                    };
                    match call(OrderSlides, song, SlideOrder { slide_ids }).await {
                        Ok(new_slides) => {
                            presentation.update(|p| {
                                if let Some(pres) = p.as_mut() {
                                    pres.slides = new_slides;
                                }
                            });
                            Ok(JsValue::TRUE)
                        }
                        Err(_) => Ok(JsValue::FALSE),
                    }
                })
            },
        ) as Box<dyn Fn(String, JsValue) -> js_sys::Promise>);
        let _ = js_sys::Reflect::set(&helpers, &"reorderSlides".into(), func.as_ref());
        func.forget();
    }

    // slideOrder(presentationId)
    {
        let presentation = ctx.selected_presentation;
        let func = Closure::wrap(Box::new(move |_pres_id: String| -> JsValue {
            let ids: Vec<String> = presentation
                .get_untracked()
                .map(|p| p.slides.iter().map(|s| s.id.to_string()).collect())
                .unwrap_or_default();
            serde_wasm_bindgen::to_value(&ids).unwrap_or(JsValue::NULL)
        }) as Box<dyn Fn(String) -> JsValue>);
        let _ = js_sys::Reflect::set(&helpers, &"slideOrder".into(), func.as_ref());
        func.forget();
    }

    // stageMonitorCounts()
    {
        let connections = ctx.stage_connections;
        let baseline = ctx.stage_monitor_baseline;
        let func = Closure::wrap(Box::new(move || -> JsValue {
            let conns = connections.get_untracked();
            let connected = conns
                .iter()
                .filter(|c| c.status == presenter_core::StageClientStatus::Connected)
                .count();
            let issues = conns
                .iter()
                .filter(|c| c.status != presenter_core::StageClientStatus::Connected)
                .count();
            let (base_connected, base_issues) = baseline.get_untracked().unwrap_or((0, 0));
            let obj = js_sys::Object::new();
            let _ = js_sys::Reflect::set(
                &obj,
                &"connected".into(),
                &JsValue::from_f64(connected as f64),
            );
            let _ = js_sys::Reflect::set(&obj, &"issues".into(), &JsValue::from_f64(issues as f64));
            let _ = js_sys::Reflect::set(
                &obj,
                &"baselineConnected".into(),
                &JsValue::from_f64(base_connected as f64),
            );
            let _ = js_sys::Reflect::set(
                &obj,
                &"baselineIssues".into(),
                &JsValue::from_f64(base_issues as f64),
            );
            obj.into()
        }) as Box<dyn Fn() -> JsValue>);
        let _ = js_sys::Reflect::set(&helpers, &"stageMonitorCounts".into(), func.as_ref());
        func.forget();
    }

    // resetStageMonitorBaseline()
    {
        let connections = ctx.stage_connections;
        let baseline = ctx.stage_monitor_baseline;
        let func = Closure::wrap(Box::new(move || -> JsValue {
            let conns = connections.get_untracked();
            let connected = conns
                .iter()
                .filter(|c| c.status == presenter_core::StageClientStatus::Connected)
                .count();
            let issues = conns
                .iter()
                .filter(|c| c.status != presenter_core::StageClientStatus::Connected)
                .count();
            baseline.set(Some((connected, issues)));
            // Persist to localStorage
            crate::state::save_baseline_to_storage(connected, issues);
            JsValue::TRUE
        }) as Box<dyn Fn() -> JsValue>);
        let _ = js_sys::Reflect::set(&helpers, &"resetStageMonitorBaseline".into(), func.as_ref());
        func.forget();
    }

    // clearSearch()
    {
        let search_query = op.search_query;
        let search_open = op.search_open;
        let search_results = ctx.search_results;
        let func = Closure::wrap(Box::new(move || -> JsValue {
            search_query.set(String::new());
            search_open.set(false);
            search_results.set(Vec::new());
            JsValue::TRUE
        }) as Box<dyn Fn() -> JsValue>);
        let _ = js_sys::Reflect::set(&helpers, &"clearSearch".into(), func.as_ref());
        func.forget();
    }

    // parseSongText(text)
    {
        let func = Closure::wrap(Box::new(move |text: String| -> JsValue {
            let slides = super::song_parser::parse_song_text(&text);
            serde_wasm_bindgen::to_value(&slides).unwrap_or(JsValue::NULL)
        }) as Box<dyn Fn(String) -> JsValue>);
        let _ = js_sys::Reflect::set(&helpers, &"parseSongText".into(), func.as_ref());
        func.forget();
    }

    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__presenterOperatorTestHelpers"),
        &helpers,
    );
}
