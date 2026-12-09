//! The place sheet's map (#1048): Leaflet 1.9.4, served by the server from
//! `/ui/study/map/` and loaded only when a place sheet first opens, so the
//! wasm carries none of it. Tiles: Esri World_Topo_Map (#1056, owner
//! 09.12.2026: the bare relief showed no sea to orient by): seas, coasts,
//! rivers and modern names in Latin script, max zoom 13, credited in
//! Leaflet's attribution line with the service's own sources. The view opens
//! at zoom 7 (a wide region 6), so the Mediterranean, the Sea of Galilee and
//! the Dead Sea are in sight around the place.
//!
//! The container's `data-map-state` (`loading|ready|error`) is the spec's
//! settle marker.

use js_sys::{Array, Object, Promise, Reflect};
use leptos::html::Div;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::utils::window::window;

const LEAFLET_JS: &str = "/ui/study/map/leaflet.js";
const LEAFLET_CSS: &str = "/ui/study/map/leaflet.css";
const TILES: &str =
    "https://server.arcgisonline.com/ArcGIS/rest/services/World_Topo_Map/MapServer/tile/{z}/{y}/{x}";
/// The service's `copyrightText` (`World_Topo_Map/MapServer?f=json`).
const ATTRIBUTION: &str =
    "Powered by Esri · Mapa &copy; Esri — Esri, HERE, Garmin, Intermap, increment P Corp., \
GEBCO, USGS, FAO, NPS, NRCAN, GeoBase, IGN, Kadaster NL, Ordnance Survey, Esri Japan, METI, \
Esri China (Hong Kong), &copy; OpenStreetMap contributors, GIS User Community";
const MAX_ZOOM: f64 = 13.0;
/// Jerusalem, for orientation on every other place's map.
const JERUSALEM: (f64, f64) = (31.7767, 35.2342);
/// An uncertain place's ring when the data gives no radius.
const UNSURE_RADIUS_M: f64 = 6000.0;

#[wasm_bindgen]
extern "C" {
    /// A Leaflet map.
    type LeafletMap;
    /// A Leaflet layer (tiles, a marker, a circle).
    type LeafletLayer;

    #[wasm_bindgen(catch, js_namespace = L, js_name = map)]
    fn leaflet_map(element: &web_sys::HtmlElement, options: &Object)
        -> Result<LeafletMap, JsValue>;
    #[wasm_bindgen(method, js_name = setView)]
    fn set_view(this: &LeafletMap, center: &Array, zoom: f64) -> LeafletMap;
    #[wasm_bindgen(method)]
    fn remove(this: &LeafletMap);

    #[wasm_bindgen(js_namespace = L, js_name = tileLayer)]
    fn tile_layer(url: &str, options: &Object) -> LeafletLayer;
    #[wasm_bindgen(js_namespace = L, js_name = circleMarker)]
    fn circle_marker(center: &Array, options: &Object) -> LeafletLayer;
    #[wasm_bindgen(js_namespace = L, js_name = circle)]
    fn circle(center: &Array, options: &Object) -> LeafletLayer;
    #[wasm_bindgen(method, js_name = addTo)]
    fn add_to(this: &LeafletLayer, map: &LeafletMap) -> LeafletLayer;
    #[wasm_bindgen(method, js_name = bindTooltip)]
    fn bind_tooltip(this: &LeafletLayer, content: &JsValue, options: &Object) -> LeafletLayer;
}

/// What the map shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct MapPlace {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub sure: bool,
    pub radius: Option<u32>,
}

fn options(pairs: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (key, value) in pairs {
        // Setting a property on a fresh plain object cannot fail.
        let _ = Reflect::set(&object, &JsValue::from_str(key), value);
    }
    object
}

fn lat_lon(lat: f64, lon: f64) -> Array {
    Array::of2(&JsValue::from_f64(lat), &JsValue::from_f64(lon))
}

/// A tooltip's content as a text node: Leaflet writes a string as HTML.
fn text_node(text: &str) -> JsValue {
    window()
        .document()
        .map(|document| JsValue::from(document.create_text_node(text)))
        .unwrap_or_else(|| JsValue::from_str(""))
}

fn leaflet_loaded() -> bool {
    Reflect::get(&window(), &JsValue::from_str("L"))
        .map(|value| !value.is_undefined())
        .unwrap_or(false)
}

/// The stylesheet and the script, each added to the page once.
async fn load_leaflet() -> Result<(), String> {
    if leaflet_loaded() {
        return Ok(());
    }
    let document = window().document().ok_or("no document")?;
    let head = document.head().ok_or("no head")?;
    if document
        .query_selector("link[data-role=\"leaflet-css\"]")
        .ok()
        .flatten()
        .is_none()
    {
        let link = document.create_element("link").map_err(|_| "link")?;
        let _ = link.set_attribute("rel", "stylesheet");
        let _ = link.set_attribute("href", LEAFLET_CSS);
        let _ = link.set_attribute("data-role", "leaflet-css");
        head.append_child(&link).map_err(|_| "link")?;
    }
    let script = match document
        .query_selector("script[data-role=\"leaflet-js\"]")
        .ok()
        .flatten()
    {
        Some(script) => script,
        None => {
            let script = document.create_element("script").map_err(|_| "script")?;
            let _ = script.set_attribute("src", LEAFLET_JS);
            let _ = script.set_attribute("data-role", "leaflet-js");
            head.append_child(&script).map_err(|_| "script")?;
            script
        }
    };
    let loaded = Promise::new(&mut |resolve, reject| {
        let _ = script.add_event_listener_with_callback("load", &resolve);
        let _ = script.add_event_listener_with_callback("error", &reject);
    });
    // A script that finished between the check and the listener: no event.
    if !leaflet_loaded() && JsFuture::from(loaded).await.is_err() {
        // A failed script fires no event again: the next sheet adds a new one.
        script.remove();
        return Err("Mapu sa nepodarilo načítať.".to_string());
    }
    if leaflet_loaded() {
        Ok(())
    } else {
        Err("Mapu sa nepodarilo načítať.".to_string())
    }
}

/// Zoom 7 shows ~4° of longitude on a 390 px phone: the place with the coast
/// and the lakes around it (#1056); a region wider than 60 km gets 6.
fn zoom_for(place: &MapPlace) -> f64 {
    match place.radius {
        Some(radius) if radius > 60_000 => 6.0,
        _ => 7.0,
    }
}

/// The smallest ring that reads around the 7 px marker.
const MIN_RING_PX: f64 = 16.0;

/// `Some(pixels)` when a ring of `radius_m` metres at `lat` and `zoom` would
/// be drawn under `MIN_RING_PX` (the Web Mercator scale: 156 543 m per pixel
/// at zoom 0 on the equator).
fn ring_pixels(radius_m: f64, lat: f64, zoom: f64) -> Option<f64> {
    let metres_per_pixel = 156_543.033_92 * lat.to_radians().cos() / 2f64.powf(zoom);
    (radius_m / metres_per_pixel < MIN_RING_PX).then_some(MIN_RING_PX)
}

/// Jerusalem as a small dot, for orientation, near a place but not at it.
fn orientation(map: &LeafletMap, place: &MapPlace) {
    let (lat, lon) = JERUSALEM;
    // At zoom 7 a quarter of a degree is ~20 px: nearer, the two labels
    // would sit on each other (Emmaus, Gibeah).
    let far = (place.lat - lat).abs() > 0.25 || (place.lon - lon).abs() > 0.25;
    let near = (place.lat - lat).abs() < 3.0 && (place.lon - lon).abs() < 3.0;
    if far && near {
        circle_marker(
            &lat_lon(lat, lon),
            &options(&[
                ("radius", JsValue::from_f64(4.0)),
                ("color", JsValue::from_str("#1e3a8a")),
                ("fillColor", JsValue::from_str("#93c5fd")),
                ("fillOpacity", JsValue::from_f64(1.0)),
                ("weight", JsValue::from_f64(1.0)),
            ]),
        )
        .add_to(map)
        .bind_tooltip(
            &text_node("Jeruzalem"),
            &options(&[
                ("permanent", JsValue::TRUE),
                ("direction", JsValue::from_str("right")),
            ]),
        );
    }
}

fn draw(element: &web_sys::HtmlElement, place: &MapPlace) -> Result<LeafletMap, JsValue> {
    let map = leaflet_map(
        element,
        &options(&[
            ("scrollWheelZoom", JsValue::FALSE),
            ("attributionControl", JsValue::TRUE),
        ]),
    )?;
    map.set_view(&lat_lon(place.lat, place.lon), zoom_for(place));
    tile_layer(
        TILES,
        &options(&[
            ("maxZoom", JsValue::from_f64(MAX_ZOOM)),
            ("attribution", JsValue::from_str(ATTRIBUTION)),
        ]),
    )
    .add_to(&map);
    let center = lat_lon(place.lat, place.lon);
    let ring = place
        .radius
        .map(f64::from)
        .or((!place.sure).then_some(UNSURE_RADIUS_M));
    if let Some(radius) = ring {
        let pixels = ring_pixels(radius, place.lat, zoom_for(place));
        let mut style = vec![
            ("radius", JsValue::from_f64(pixels.unwrap_or(radius))),
            ("color", JsValue::from_str("#fb923c")),
            ("weight", JsValue::from_f64(1.5)),
            ("fillOpacity", JsValue::from_f64(0.15)),
        ];
        if !place.sure {
            style.push(("dashArray", JsValue::from_str("4 4")));
        }
        // A ring a few pixels wide would hide under the marker: then it is
        // drawn at its smallest readable size, in pixels.
        match pixels {
            Some(_) => circle_marker(&center, &options(&style)).add_to(&map),
            None => circle(&center, &options(&style)).add_to(&map),
        };
    }
    let label = if place.sure {
        place.name.clone()
    } else {
        format!("{}?", place.name)
    };
    circle_marker(
        &center,
        &options(&[
            ("radius", JsValue::from_f64(7.0)),
            ("color", JsValue::from_str("#111111")),
            ("fillColor", JsValue::from_str("#facc15")),
            ("fillOpacity", JsValue::from_f64(1.0)),
            ("weight", JsValue::from_f64(2.0)),
        ]),
    )
    .add_to(&map)
    .bind_tooltip(
        &text_node(&label),
        &options(&[
            ("permanent", JsValue::TRUE),
            ("direction", JsValue::from_str("top")),
        ]),
    );
    orientation(&map, place);
    Ok(map)
}

/// The map of one place; removed with the sheet.
#[component]
pub(super) fn PlaceMap(place: MapPlace) -> impl IntoView {
    let node = NodeRef::<Div>::new();
    let state = RwSignal::new("loading");
    let held: StoredValue<Option<LeafletMap>, LocalStorage> = StoredValue::new_local(None);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) {
            return true;
        }
        let Some(element) = node.get() else {
            return false;
        };
        let place = place.clone();
        leptos::task::spawn_local(async move {
            let drawn = match load_leaflet().await {
                Ok(()) if element.is_connected() => draw(&element, &place)
                    .map(Some)
                    .map_err(|err| format!("Mapu sa nepodarilo zobraziť: {err:?}")),
                Ok(()) => Ok(None),
                Err(message) => Err(message),
            };
            match drawn {
                Ok(Some(map)) => {
                    let _ = held.try_set_value(Some(map));
                    let _ = state.try_set("ready");
                }
                Ok(None) => {}
                Err(message) => {
                    leptos::logging::log!("study place map: {message}");
                    let _ = error.try_set(Some(message));
                    let _ = state.try_set("error");
                }
            }
        });
        true
    });
    on_cleanup(move || {
        if let Some(Some(map)) = held.try_update_value(Option::take) {
            map.remove();
        }
    });
    view! {
        <div class="study-place-map" data-role="place-map" data-map-state=move || state.get()>
            <div class="study-place-map__canvas" node_ref=node></div>
            {move || {
                error
                    .get()
                    .map(|message| view! { <p class="study-place-map__error">{message}</p> })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsure_ring_is_never_hidden_under_the_marker() {
        // 6 km at Jerusalem's latitude, zoom 7: ~5 px, drawn at 16 px.
        assert_eq!(ring_pixels(UNSURE_RADIUS_M, 31.78, 7.0), Some(MIN_RING_PX));
        // A 60 km region at zoom 6 is ~40 px: drawn in metres.
        assert_eq!(ring_pixels(60_000.0, 31.78, 6.0), None);
    }

    #[test]
    fn the_map_opens_wide_enough_to_show_the_sea() {
        let place = |radius| MapPlace {
            name: "Damask".into(),
            lat: 33.5,
            lon: 36.3,
            sure: true,
            radius,
        };
        assert_eq!(zoom_for(&place(None)), 7.0);
        assert_eq!(zoom_for(&place(Some(10_000))), 7.0);
        assert_eq!(zoom_for(&place(Some(80_000))), 6.0);
    }
}
