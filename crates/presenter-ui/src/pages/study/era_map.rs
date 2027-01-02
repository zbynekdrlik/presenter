//! The place sheet's era map (#1089, mockup `docs/mockups/study-places-v2.html`):
//! MapLibre GL JS 5.24.1, served by the server from `/ui/study/map/` and loaded
//! only when a sheet first shows a map, so the wasm carries none of it. The
//! base is `era-style.json` (land, water, rivers and 3D terrain: no modern
//! name, road or border; a shaded relief, no 3D terrain: its depth read-backs
//! put "GPU stall due to ReadPixels" warnings in the console). Once the AI's scene of the chapter is stored, its
//! areas (translucent, a blurred edge: the borders are approximate), routes
//! (rows of arrows, numbered stops, the km of each leg) and points are drawn over it and
//! the map flies to them; the tapped place is a pulsing pin. Every text is a GeoJSON property
//! (data), never HTML.
//!
//! Under the scene is a satellite picture (#1129, owner: it opens first) or the
//! drawing; `MapLook` is kept per device. The drawing stays loaded beneath, so
//! a tile that fails leaves no hole. `data-look` says which one shows.
//!
//! The map opens from straight above, north up (#1217): at the 45° it once had,
//! a north-south way measured by the scale bar came out a third shorter.
//!
//! In full screen the scene is fitted again, so a phone has room for the km of
//! every leg; a map the reader has moved stays where it is.
//!
//! The container's `data-map-state` (`loading|ready|error|unsupported`) and
//! `data-scene-drawn` are the spec's settle markers.

use js_sys::{Function, Object, Promise, Reflect, Uint8Array, JSON};
use leptos::html::Div;
use leptos::prelude::*;
use presenter_core::bible::place_story::PlaceScene;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::state::session;
use crate::state::study_arrow;
use crate::state::study_place_story::{
    empty_scene_data, scene_bounds, scene_data, SceneData, Tapped, PLACE_TEXT, STOP_TEXT,
};
use crate::utils::window::window;

const MAPLIBRE_JS: &str = "/ui/study/map/maplibre-gl.js";
const MAPLIBRE_CSS: &str = "/ui/study/map/maplibre-gl.css";
/// The satellite's layers in the style: hidden for the drawing.
const SATELLITE: [&str; 2] = ["satellite", "satellite-hill"];
/// The picture the ways of the routes are made of.
const ARROW: &str = "era-arrow";
const KEY_LOOK: &str = "study.mapLook";
const STYLE: &str = "/ui/study/map/era-style.json";
/// The region the map opens on when the place has no location.
const REGION: ([f64; 2], f64) = ([35.45, 32.55], 6.6);
const SOURCES: [&str; 7] = [
    "areas", "labels", "routes", "legs", "stops", "points", "place",
];
/// The ways of the routes, for each part of the zoom a source and a layer of
/// this name: the zoom of its tiles, and the zoom from which it is seen.
/// MapLibre lays the arrows out anew on each tile, so a tile has to be much
/// larger than the screen; and it rounds them to an 8192th of it, so not too
/// large. One of zoom 2 holds all lands of the Bible, from Rome to Persia.
const WAYS: [(&str, u32, u32); 3] = [
    ("era-route", 2, 0),
    ("era-route-near", 6, 7),
    ("era-route-close", 10, 11),
];
/// Nearer there is nothing to see: a point of the satellite's picture is 10 m.
const NEAREST: u32 = 15;

#[wasm_bindgen]
extern "C" {
    type MlMap;
    type MlSource;
    type MlControl;
    type MlMarker;

    #[wasm_bindgen(catch, constructor, js_namespace = maplibregl, js_class = "Map")]
    fn new_map(options: &JsValue) -> Result<MlMap, JsValue>;
    #[wasm_bindgen(method)]
    fn on(this: &MlMap, event: &str, listener: &Function);
    #[wasm_bindgen(method, js_name = addControl)]
    fn add_control(this: &MlMap, control: &MlControl, position: &str);
    #[wasm_bindgen(catch, method, js_name = addSource)]
    fn add_source(this: &MlMap, id: &str, source: &JsValue) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, method, js_name = addLayer)]
    fn add_layer(this: &MlMap, layer: &JsValue) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, method, js_name = addImage)]
    fn add_image(this: &MlMap, id: &str, image: &JsValue, options: &JsValue)
        -> Result<(), JsValue>;
    #[wasm_bindgen(method, js_name = getSource)]
    fn get_source(this: &MlMap, id: &str) -> Option<MlSource>;
    #[wasm_bindgen(method, js_name = setData)]
    fn set_data(this: &MlSource, data: &JsValue);
    #[wasm_bindgen(method, catch, js_name = setPaintProperty)]
    fn set_paint(
        this: &MlMap,
        layer: &str,
        name: &str,
        value: &JsValue,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch, js_name = setLayoutProperty)]
    fn set_layout(
        this: &MlMap,
        layer: &str,
        name: &str,
        value: &JsValue,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, js_name = fitBounds)]
    fn fit_bounds(this: &MlMap, bounds: &JsValue, options: &JsValue);
    #[wasm_bindgen(method)]
    fn resize(this: &MlMap);
    #[wasm_bindgen(method)]
    fn remove(this: &MlMap);

    #[wasm_bindgen(constructor, js_namespace = maplibregl, js_class = "NavigationControl")]
    fn new_navigation(options: &JsValue) -> MlControl;
    #[wasm_bindgen(constructor, js_namespace = maplibregl, js_class = "AttributionControl")]
    fn new_attribution(options: &JsValue) -> MlControl;
    #[wasm_bindgen(constructor, js_namespace = maplibregl, js_class = "ScaleControl")]
    fn new_scale(options: &JsValue) -> MlControl;
    #[wasm_bindgen(constructor, js_namespace = maplibregl, js_class = "Marker")]
    fn new_marker(options: &JsValue) -> MlMarker;
    #[wasm_bindgen(method, js_name = setLngLat)]
    fn set_lng_lat(this: &MlMarker, lnglat: &JsValue) -> MlMarker;
    #[wasm_bindgen(method, js_name = addTo)]
    fn add_to(this: &MlMarker, map: &MlMap) -> MlMarker;
}

/// A serde value as a JS value (plain data only).
fn js(value: &Value) -> JsValue {
    JSON::parse(&value.to_string()).unwrap_or(JsValue::NULL)
}

fn maplibre_loaded() -> bool {
    Reflect::get(&window(), &JsValue::from_str("maplibregl"))
        .map(|value| !value.is_undefined())
        .unwrap_or(false)
}

/// The map needs WebGL2 (every current phone has it). Probed once per page:
/// each probe holds a WebGL context, and Chrome warns after ~16.
fn webgl2() -> bool {
    static PROBED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PROBED.get_or_init(probe_webgl2)
}

fn probe_webgl2() -> bool {
    window()
        .document()
        .and_then(|document| document.create_element("canvas").ok())
        .and_then(|canvas| canvas.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .and_then(|canvas| canvas.get_context("webgl2").ok().flatten())
        .is_some()
}

/// The stylesheet and the script, each added to the page once.
async fn load_maplibre() -> Result<(), String> {
    if maplibre_loaded() {
        return Ok(());
    }
    let failed = || "Mapu sa nepodarilo načítať.".to_string();
    let document = window().document().ok_or_else(failed)?;
    let head = document.head().ok_or_else(failed)?;
    if document
        .query_selector("link[data-role=\"maplibre-css\"]")
        .ok()
        .flatten()
        .is_none()
    {
        let link = document.create_element("link").map_err(|_| failed())?;
        let _ = link.set_attribute("rel", "stylesheet");
        let _ = link.set_attribute("href", MAPLIBRE_CSS);
        let _ = link.set_attribute("data-role", "maplibre-css");
        head.append_child(&link).map_err(|_| failed())?;
    }
    let script = match document
        .query_selector("script[data-role=\"maplibre-js\"]")
        .ok()
        .flatten()
    {
        Some(script) => script,
        None => {
            let script = document.create_element("script").map_err(|_| failed())?;
            let _ = script.set_attribute("src", MAPLIBRE_JS);
            let _ = script.set_attribute("data-role", "maplibre-js");
            head.append_child(&script).map_err(|_| failed())?;
            script
        }
    };
    let loaded = Promise::new(&mut |resolve, reject| {
        let _ = script.add_event_listener_with_callback("load", &resolve);
        let _ = script.add_event_listener_with_callback("error", &reject);
    });
    // A script that finished between the check and the listener: no event.
    if !maplibre_loaded() && JsFuture::from(loaded).await.is_err() {
        // A failed script fires no event again: the next sheet adds a new one.
        script.remove();
        return Err(failed());
    }
    if maplibre_loaded() {
        Ok(())
    } else {
        Err(failed())
    }
}

/// The overlay's layers over the base style (mockup values), from the lowest. The
/// topmost takes its room first: the numbers, the names, then the arrows, and
/// only what is left is for the km and the names of the lands.
fn overlay_layers() -> Vec<Value> {
    let halo = "rgba(244,234,210,0.95)";
    let mut layers = vec![
        json!({ "id": "era-area-fill", "type": "fill", "source": "era-areas",
                "paint": { "fill-color": ["get", "colour"], "fill-opacity": 0.2 } }),
        json!({ "id": "era-area-glow", "type": "line", "source": "era-areas",
                "paint": { "line-color": ["get", "colour"], "line-width": 10, "line-blur": 9, "line-opacity": 0.55 } }),
        json!({ "id": "era-point-dot", "type": "circle", "source": "era-points",
                "paint": { "circle-radius": 4, "circle-color": "#3b2a14", "circle-stroke-color": "#f4ead2", "circle-stroke-width": 1.5 } }),
        json!({ "id": "era-area-name", "type": "symbol", "source": "era-labels",
                "layout": { "text-field": ["format", ["get", "name"], {}, "\n", {}, ["get", "sub"],
                                           { "font-scale": 0.8, "text-font": ["literal", ["Noto Sans Regular"]] }],
                            "text-font": ["Noto Sans Italic"], "text-size": 12.5, "text-letter-spacing": 0.12,
                            "text-max-width": 9, "text-line-height": 1.25 },
                "paint": { "text-color": ["get", "colour"], "text-halo-color": "rgba(240,230,205,0.9)", "text-halo-width": 1.6 } }),
        json!({ "id": "era-leg-km", "type": "symbol", "source": "era-legs",
                "layout": { "text-field": ["get", "km"], "text-font": ["Noto Sans Bold"], "text-size": 12.5, "text-padding": 1,
                            "text-variable-anchor-offset": ["get", "sides"], "text-justify": "auto" },
                "paint": { "text-color": ["get", "colour"], "text-halo-color": halo, "text-halo-width": 2 } }),
    ];
    layers.extend(WAYS.iter().enumerate().map(|(at, (id, _, from))| {
        // The ways of the routes: from where to where (#1221), quieter than the
        // places they join.
        let to = WAYS.get(at + 1).map_or(24, |(_, _, next)| *next);
        json!({ "id": id, "type": "symbol", "source": id, "minzoom": from, "maxzoom": to,
                "layout": { "symbol-placement": "line", "symbol-spacing": 11, "icon-image": ARROW, "icon-size": 0.9,
                            "icon-padding": 0, "icon-allow-overlap": true },
                "paint": { "icon-color": ["get", "colour"], "icon-opacity": 0.7, "icon-halo-color": halo, "icon-halo-width": 0.8 } })
    }));
    layers.extend([
        json!({ "id": "era-point-name", "type": "symbol", "source": "era-points",
                "layout": { "text-field": ["get", "name"], "text-font": ["Noto Sans Italic"], "text-size": 12,
                            "text-offset": [0, 0.9], "text-anchor": "top" },
                "paint": { "text-color": "#2b1d0c", "text-halo-color": halo, "text-halo-width": 1.6 } }),
        json!({ "id": "era-stop-name", "type": "symbol", "source": "era-stops", "filter": ["!=", ["get", "name"], ""],
                "layout": { "text-field": ["get", "name"], "text-font": ["Noto Sans Regular"], "text-size": STOP_TEXT, "text-padding": 1,
                            "text-variable-anchor-offset": ["get", "sides"], "text-justify": "auto" },
                "paint": { "text-color": "#2b1d0c", "text-halo-color": halo, "text-halo-width": 1.6 } }),
        json!({ "id": "era-place-name", "type": "symbol", "source": "era-place",
                "layout": { "text-field": ["get", "name"], "text-font": ["Noto Sans Bold"], "text-size": PLACE_TEXT,
                            "text-variable-anchor-offset": ["get", "sides"], "text-justify": "auto" },
                "paint": { "text-color": "#7c2d12", "text-halo-color": "rgba(255,247,237,0.95)", "text-halo-width": 2 } }),
        json!({ "id": "era-stop-dot", "type": "circle", "source": "era-stops", "filter": ["!", ["get", "pinned"]],
                "paint": { "circle-radius": ["get", "radius"], "circle-color": "#7c2d12", "circle-stroke-color": "#fff7ed", "circle-stroke-width": 2 } }),
        json!({ "id": "era-stop-n", "type": "symbol", "source": "era-stops",
                "layout": { "text-field": ["get", "n"], "text-font": ["Noto Sans Bold"], "text-size": 11, "text-allow-overlap": true,
                            "text-padding": 4 },
                "paint": { "text-color": "#fff7ed" } }),
    ]);
    layers
}

/// What lies under the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapLook {
    Satellite,
    Drawing,
}

impl MapLook {
    fn key(self) -> &'static str {
        match self {
            Self::Satellite => "satelit",
            Self::Drawing => "kresba",
        }
    }

    fn stored() -> Self {
        match session::get_persistent(KEY_LOOK).as_deref() {
            Some("kresba") => Self::Drawing,
            _ => Self::Satellite,
        }
    }
}

/// The paint a look changes over `overlay_layers`: (layer, property, value).
fn look_paint(look: MapLook) -> Vec<(&'static str, &'static str, Value)> {
    let satellite = look == MapLook::Satellite;
    let either = |on: Value, off: Value| if satellite { on } else { off };
    let dark = json!("rgba(8,12,20,0.85)");
    let mut paint = vec![
        (
            "era-area-fill",
            "fill-opacity",
            either(json!(0.1), json!(0.2)),
        ),
        ("era-area-glow", "line-width", either(json!(3), json!(10))),
        ("era-area-glow", "line-blur", either(json!(1), json!(9))),
        (
            "era-area-glow",
            "line-opacity",
            either(json!(0.85), json!(0.55)),
        ),
        (
            "era-area-name",
            "text-halo-color",
            either(dark.clone(), json!("rgba(240,230,205,0.9)")),
        ),
        (
            "era-leg-km",
            "text-halo-color",
            either(dark.clone(), json!("rgba(244,234,210,0.95)")),
        ),
    ];
    let own = either(json!(["get", "light"]), json!(["get", "colour"]));
    for (layer, name) in [
        ("era-area-fill", "fill-color"),
        ("era-area-glow", "line-color"),
        ("era-area-name", "text-color"),
        ("era-leg-km", "text-color"),
    ] {
        paint.push((layer, name, own.clone()));
    }
    for (layer, ..) in WAYS {
        let halo = either(dark.clone(), json!("rgba(244,234,210,0.95)"));
        paint.push((layer, "icon-color", own.clone()));
        paint.push((layer, "icon-halo-color", halo));
    }
    for (layer, ink, halo) in [
        ("era-point-name", "#2b1d0c", "rgba(244,234,210,0.95)"),
        ("era-stop-name", "#2b1d0c", "rgba(244,234,210,0.95)"),
        ("era-place-name", "#7c2d12", "rgba(255,247,237,0.95)"),
    ] {
        paint.push((layer, "text-color", either(json!("#ffffff"), json!(ink))));
        paint.push((layer, "text-halo-color", either(dark.clone(), json!(halo))));
    }
    paint
}

fn show_look(map: &MlMap, look: MapLook) -> Result<(), JsValue> {
    let shown = if look == MapLook::Satellite {
        "visible"
    } else {
        "none"
    };
    for layer in SATELLITE {
        map.set_layout(layer, "visibility", &JsValue::from_str(shown))?;
    }
    for (layer, name, value) in look_paint(look) {
        map.set_paint(layer, name, &js(&value))?;
    }
    Ok(())
}

fn data_of(data: &SceneData, name: &str) -> Value {
    match name {
        "areas" => data.areas.clone(),
        "labels" => data.labels.clone(),
        "routes" => data.routes.clone(),
        "legs" => data.legs.clone(),
        "stops" => data.stops.clone(),
        "place" => data.place.clone(),
        _ => data.points.clone(),
    }
}

/// The map's sources of one kind of data, each with the zoom of its tiles when
/// it is not MapLibre's own.
fn sources_of(name: &str) -> Vec<(String, Option<u32>)> {
    match name {
        "routes" => WAYS
            .iter()
            .map(|(id, tiles, _)| ((*id).to_string(), Some(*tiles)))
            .collect(),
        _ => vec![(format!("era-{name}"), None)],
    }
}

/// A JS object the map keeps until the sheet goes.
type Held<T> = StoredValue<Option<T>, LocalStorage>;

/// What the map shows of the tapped place.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EraPlace {
    pub name: String,
    pub lonlat: Option<[f64; 2]>,
}

impl EraPlace {
    fn tapped(&self) -> Option<Tapped<'_>> {
        self.lonlat.map(|lonlat| (self.name.as_str(), lonlat))
    }
}

/// The overlay on a loaded map: the sources, the layers, the pin.
fn add_overlay(map: &MlMap, place: &EraPlace) -> Result<(), JsValue> {
    let empty = empty_scene_data(place.tapped());
    for name in SOURCES {
        for (id, tiles) in sources_of(name) {
            let mut source = json!({ "type": "geojson", "data": data_of(&empty, name) });
            if let Some(tiles) = tiles {
                source["maxzoom"] = json!(tiles);
            }
            map.add_source(&id, &js(&source))?;
        }
    }
    add_arrow(map)?;
    for layer in overlay_layers() {
        map.add_layer(&js(&layer))?;
    }
    if let Some(lonlat) = place.lonlat {
        let document = window()
            .document()
            .ok_or_else(|| JsValue::from_str("no document"))?;
        let pin = document.create_element("div")?;
        pin.set_class_name("study-era-pin");
        let _ = pin.set_attribute("aria-hidden", "true");
        let options = Object::new();
        let _ = Reflect::set(&options, &JsValue::from_str("element"), &pin);
        MlMarker::new_marker(&options)
            .set_lng_lat(&js(&json!(lonlat)))
            .add_to(map);
    }
    Ok(())
}

/// The picture of `ARROW`, in the colours of its layer.
fn add_arrow(map: &MlMap) -> Result<(), JsValue> {
    let image = js(&json!({ "width": study_arrow::SIDE, "height": study_arrow::SIDE }));
    let data = Uint8Array::from(study_arrow::picture().as_slice());
    Reflect::set(&image, &JsValue::from_str("data"), &data)?;
    map.add_image(ARROW, &image, &js(&json!({ "pixelRatio": 2, "sdf": true })))
}

/// Draw `scene` (or none) and fly to it.
fn show_scene(
    map: &MlMap,
    element: &web_sys::HtmlElement,
    scene: Option<&PlaceScene>,
    place: &EraPlace,
) {
    let tapped = place.tapped();
    let data = scene.map_or_else(
        || empty_scene_data(tapped),
        |scene| scene_data(scene, tapped),
    );
    for name in SOURCES {
        for (id, _) in sources_of(name) {
            if let Some(source) = map.get_source(&id) {
                source.set_data(&js(&data_of(&data, name)));
            }
        }
    }
    if let Ok(Some(pin)) = element.query_selector(".study-era-pin") {
        pin.set_text_content(Some(&data.pin));
        let _ = pin
            .class_list()
            .toggle_with_force("study-era-pin--ring", data.ring);
    }
    let _ = element.set_attribute(
        "data-scene-drawn",
        if scene.is_some() { "true" } else { "false" },
    );
    fit(map, scene, place.lonlat, 1800);
}

/// Show the whole scene with the place, within `duration` ms.
fn fit(map: &MlMap, scene: Option<&PlaceScene>, place: Option<[f64; 2]>, duration: u32) {
    if let Some(bounds) = scene_bounds(scene, place) {
        // Room for what lies over the map: the title above, the keys below.
        let room = json!({ "top": 76, "right": 32, "bottom": 50, "left": 32 });
        map.fit_bounds(
            &js(&json!(bounds)),
            &js(&json!({ "padding": room, "pitch": 0, "bearing": 0, "maxZoom": 9, "duration": duration })),
        );
    }
}

/// The era map; removed with the sheet. `scene` = the stored scene (none
/// while it is made), `full` = the full-screen view (the map then resizes).
#[component]
pub(super) fn EraMap(
    place: EraPlace,
    #[prop(into)] scene: Signal<Option<PlaceScene>>,
    #[prop(into)] full: Signal<bool>,
) -> impl IntoView {
    let node = NodeRef::<Div>::new();
    let held: StoredValue<Option<MlMap>, LocalStorage> = StoredValue::new_local(None);
    let ready = RwSignal::new(false);
    let look = RwSignal::new(MapLook::stored());
    let message = RwSignal::new(None::<&'static str>);
    let listener: Held<Closure<dyn FnMut()>> = StoredValue::new_local(None);
    let errors: Held<Closure<dyn FnMut(JsValue)>> = StoredValue::new_local(None);
    let moves: Held<Closure<dyn FnMut(JsValue)>> = StoredValue::new_local(None);
    // By a finger, the wheel or the compass; not by a flight to the scene or a resize.
    let moved_by_reader = StoredValue::new(false);
    let lonlat = place.lonlat;
    let shown = place.clone();
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) {
            return true;
        }
        let Some(element) = node.get() else {
            return false;
        };
        let place = place.clone();
        leptos::task::spawn_local(async move {
            if !webgl2() {
                let _ = element.set_attribute("data-map-state", "unsupported");
                let _ = message.try_set(Some("Mapa potrebuje novší prehliadač"));
                return;
            }
            if let Err(err) = load_maplibre().await {
                leptos::logging::log!("study era map: {err:?}");
                let _ = element.set_attribute("data-map-state", "error");
                let _ = message.try_set(Some("Mapu sa nepodarilo načítať."));
                return;
            }
            if !element.is_connected() {
                return;
            }
            let (center, zoom) = place.lonlat.map_or(REGION, |lonlat| (lonlat, 8.0));
            let options = json!({
                "container": Value::Null, "style": STYLE, "center": center, "zoom": zoom,
                "attributionControl": false, "maxPitch": 70, "maxZoom": NEAREST
            });
            let options = js(&options);
            let _ = Reflect::set(&options, &JsValue::from_str("container"), &element);
            let map = match MlMap::new_map(&options) {
                Ok(map) => map,
                Err(err) => {
                    leptos::logging::log!("study era map: {err:?}");
                    let _ = element.set_attribute("data-map-state", "error");
                    let _ = message.try_set(Some("Mapu sa nepodarilo zobraziť."));
                    return;
                }
            };
            map.add_control(
                &MlControl::new_navigation(&js(
                    &json!({ "visualizePitch": true, "showZoom": false }),
                )),
                "bottom-right",
            );
            map.add_control(
                &MlControl::new_attribution(&js(&json!({ "compact": true }))),
                "bottom-left",
            );
            map.add_control(
                &MlControl::new_scale(&js(&json!({ "maxWidth": 110, "unit": "metric" }))),
                "bottom-left",
            );
            let on_load = {
                let element = element.clone();
                Closure::<dyn FnMut()>::new(move || {
                    let drawn = held.with_value(|map| {
                        map.as_ref().map(|map| {
                            add_overlay(map, &place)?;
                            show_look(map, look.get_untracked())
                        })
                    });
                    match drawn {
                        Some(Ok(())) => {
                            if let Ok(shown) =
                                element.query_selector_all(".maplibregl-compact-show")
                            {
                                for at in 0..shown.length() {
                                    if let Some(item) = shown
                                        .item(at)
                                        .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                                    {
                                        let _ =
                                            item.class_list().remove_1("maplibregl-compact-show");
                                    }
                                }
                            }
                            let _ = element.set_attribute("data-map-state", "ready");
                            let _ = ready.try_set(true);
                        }
                        Some(Err(err)) => {
                            leptos::logging::log!("study era map overlay: {err:?}");
                            let _ = element.set_attribute("data-map-state", "error");
                        }
                        None => {}
                    }
                })
            };
            map.on("load", on_load.as_ref().unchecked_ref());
            // Without a listener MapLibre writes every failed tile to the
            // console as an error; a missing tile is a gap, not a fault.
            let on_error = Closure::<dyn FnMut(JsValue)>::new(|event: JsValue| {
                let detail = Reflect::get(&event, &JsValue::from_str("error"))
                    .ok()
                    .and_then(|error| Reflect::get(&error, &JsValue::from_str("message")).ok())
                    .and_then(|message| message.as_string())
                    .unwrap_or_default();
                leptos::logging::log!("study era map: {detail}");
            });
            map.on("error", on_error.as_ref().unchecked_ref());
            // A drag of the compass says nothing of a pointer, so every turn counts.
            // `show_scene` also turns, and the mark is taken back right after it.
            let on_move = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let told = |key: &str| Reflect::get(&event, &JsValue::from_str(key)).ok();
                let is_turn = told("type").is_some_and(|kind| kind != "movestart");
                let by_pointer = told("originalEvent").is_some_and(|cause| !cause.is_undefined());
                if is_turn || by_pointer {
                    let _ = moved_by_reader.try_set_value(true);
                }
            });
            for event in ["movestart", "rotatestart", "pitchstart"] {
                map.on(event, on_move.as_ref().unchecked_ref());
            }
            let _ = moves.try_set_value(Some(on_move));
            let _ = errors.try_set_value(Some(on_error));
            let _ = listener.try_set_value(Some(on_load));
            let _ = held.try_set_value(Some(map));
        });
        true
    });
    // The scene lands (or changes after an update) once the map is ready.
    Effect::new(move |_| {
        let scene = scene.get();
        if !ready.get() {
            return;
        }
        let Some(element) = node.get_untracked() else {
            return;
        };
        held.with_value(|map| {
            if let Some(map) = map {
                show_scene(map, &element, scene.as_ref(), &shown);
                moved_by_reader.set_value(false);
            }
        });
    });
    let turn = move |to: MapLook| {
        session::set_persistent(KEY_LOOK, to.key());
        look.set(to);
        if !ready.get_untracked() {
            return; // The load shows it.
        }
        held.with_value(|map| {
            if let Some(Err(err)) = map.as_ref().map(|map| show_look(map, to)) {
                leptos::logging::log!("study era map look: {err:?}");
            }
        });
    };
    let look_button = move |to: MapLook, label: &'static str| {
        view! {
            <button
                type="button"
                data-role="place-map-look"
                data-look=to.key()
                aria-pressed=move || if look.get() == to { "true" } else { "false" }
                on:click=move |_| turn(to)
            >
                {label}
            </button>
        }
    };
    Effect::new(move |_| {
        full.track();
        if !ready.get_untracked() {
            return;
        }
        leptos::task::spawn_local(async move {
            // After the layout change of the full-screen class.
            gloo_timers::future::TimeoutFuture::new(60).await;
            let _ = held.try_with_value(|map| {
                if let Some(map) = map {
                    map.resize();
                    if !moved_by_reader.get_value() {
                        fit(map, scene.get_untracked().as_ref(), lonlat, 600);
                    }
                }
            });
        });
    });
    on_cleanup(move || {
        if let Some(Some(map)) = held.try_update_value(Option::take) {
            map.remove();
        }
        let _ = listener.try_update_value(Option::take);
        let _ = errors.try_update_value(Option::take);
        let _ = moves.try_update_value(Option::take);
    });
    view! {
        <div
            class="study-era-map__canvas"
            node_ref=node
            data-role="place-map-canvas"
            data-map-state="loading"
            data-look=move || look.get().key()
        ></div>
        <Show when=move || ready.get()>
            <div class="ws-modes study-era-map__look">
                {look_button(MapLook::Drawing, "Kresba")}
                {look_button(MapLook::Satellite, "Satelit")}
            </div>
        </Show>
        {move || message.get().map(|text| view! { <p class="study-era-map__note" data-role="place-map-note">{text}</p> })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A paint for a layer the overlay does not have throws in MapLibre, and
    /// each look must undo the other's.
    #[test]
    fn each_look_paints_the_same_layers_of_the_overlay() {
        let ids: Vec<String> = overlay_layers()
            .iter()
            .filter_map(|layer| Some(layer["id"].as_str()?.to_string()))
            .collect();
        let satellite = look_paint(MapLook::Satellite);
        let drawing = look_paint(MapLook::Drawing);
        assert_eq!(satellite.len(), drawing.len());
        for ((layer, name, on), (other, same, off)) in satellite.iter().zip(&drawing) {
            assert!(ids.iter().any(|id| id == layer), "{layer}");
            assert_eq!((layer, name), (other, same));
            assert_ne!(on, off, "{layer} {name}");
        }
    }

    /// The owner, 2.1.2027: the map has to say from where to where (#1221).
    #[test]
    fn a_way_is_a_row_of_quiet_arrows_that_push_no_name_away() {
        let layers = overlay_layers();
        let at = |id: &str| layers.iter().position(|layer| layer["id"] == id).unwrap();

        for (id, ..) in WAYS {
            let way = &layers[at(id)];
            assert_eq!(way["source"], id);
            assert_eq!(way["layout"]["symbol-placement"], "line");
            assert_eq!(way["layout"]["icon-image"], ARROW);
            assert_eq!(way["layout"]["icon-allow-overlap"], true);
            let opacity = way["paint"]["icon-opacity"].as_f64().unwrap();
            assert!(opacity < 0.8, "quieter than the places: {opacity}");
            // The topmost layer takes its room first.
            assert!(at("era-leg-km") < at(id), "no km on the arrows");
            for over in ["era-stop-name", "era-place-name", "era-stop-n"] {
                assert!(at(over) > at(id), "{over}");
            }
        }
    }

    /// From one source the arrows were torn apart near by, and the map stood
    /// still: a tile was up to 4096 times as wide as on its own zoom.
    #[test]
    fn at_each_zoom_one_layer_has_the_ways_on_a_tile_of_a_fitting_size() {
        let layers = overlay_layers();
        for zoom in 0..=NEAREST {
            let seen: Vec<&str> = WAYS
                .iter()
                .filter(|(id, ..)| {
                    let layer = layers.iter().find(|layer| layer["id"] == *id).unwrap();
                    let part = |name: &str| layer[name].as_u64().unwrap() as u32;
                    (part("minzoom")..part("maxzoom")).contains(&zoom)
                })
                .map(|(id, ..)| *id)
                .collect();
            assert_eq!(seen.len(), 1, "zoom {zoom}: {seen:?}");
            let (_, tiles, _) = WAYS.iter().find(|(id, ..)| *id == seen[0]).unwrap();
            assert!(zoom.saturating_sub(*tiles) <= 5, "zoom {zoom}: torn");
            assert!(
                zoom < 7 || zoom > *tiles,
                "zoom {zoom}: a seam on each screen"
            );
            let sources = sources_of("routes");
            assert!(sources.contains(&(seen[0].to_string(), Some(*tiles))));
        }
    }

    /// The drawing's values are the overlay's own.
    #[test]
    fn the_drawing_is_what_the_overlay_is_made_of() {
        let layers = overlay_layers();
        for (id, name, value) in look_paint(MapLook::Drawing) {
            let layer = layers.iter().find(|layer| layer["id"] == id);
            assert_eq!(
                layer.map(|layer| &layer["paint"][name]),
                Some(&value),
                "{id} {name}"
            );
        }
    }
}
