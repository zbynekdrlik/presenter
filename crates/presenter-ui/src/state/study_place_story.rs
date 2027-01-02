//! The place sheet's stories (#1089), the pure half: the era scene as the
//! map's GeoJSON, the km of its routes (#1217), the view the map opens on, the
//! area palette, the stored line and the poll pace. Host-tested with
//! `cargo test --lib`.

use super::study_ways::{ways, Beside};
use presenter_core::bible::place_story::{AreaColour, PlaceScene, SceneRoute};
use serde_json::{json, Value};

/// The hex of an area's palette name (mockup `study-places-v2.html`).
pub fn area_colour(colour: AreaColour) -> &'static str {
    match colour {
        AreaColour::Rust => "#c2410c",
        AreaColour::Violet => "#7c3aed",
        AreaColour::Teal => "#0f766e",
        AreaColour::Crimson => "#b91c1c",
        AreaColour::Slate => "#475569",
        AreaColour::Olive => "#4d7c0f",
        AreaColour::Ochre => "#b45309",
        AreaColour::Indigo => "#3730a3",
    }
}

/// The same name on the satellite picture (#1129), where the dark ones of the
/// drawing are lost.
pub fn area_colour_light(colour: AreaColour) -> &'static str {
    match colour {
        AreaColour::Rust => "#ffa26b",
        AreaColour::Violet => "#c4a1ff",
        AreaColour::Teal => "#5eead4",
        AreaColour::Crimson => "#ff8a8a",
        AreaColour::Slate => "#d5deea",
        AreaColour::Olive => "#c3e05a",
        AreaColour::Ochre => "#f9c04d",
        AreaColour::Indigo => "#a5b4ff",
    }
}

/// The tints of the ways, on the drawing and on the satellite's picture (owner,
/// 2.1.2027): a way and the next one never have the same.
const WAY_TINTS: [(&str, &str); 4] = [
    ("#7c2d12", "#ffd27f"),
    ("#1e4f8a", "#a9dcff"),
    ("#86285f", "#ffb3c7"),
    ("#2f6b2f", "#b8f0c0"),
];

/// The scene's GeoJSON sources, one per layer group.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneData {
    pub areas: Value,
    pub labels: Value,
    /// One line for each way between two stops, from where to where (#1221).
    pub routes: Value,
    /// The km of the ways, a point in the middle of its line, and the sides of
    /// it where they may stand.
    pub legs: Value,
    pub stops: Value,
    pub points: Value,
    /// The numbers of the tapped place on the routes; empty when no route goes there.
    pub pin: String,
}

fn collection(features: Vec<Value>) -> Value {
    json!({ "type": "FeatureCollection", "features": features })
}

fn point(lonlat: [f64; 2], properties: Value) -> Value {
    json!({ "type": "Feature", "properties": properties, "geometry": { "type": "Point", "coordinates": lonlat } })
}

/// The empty sources (before a scene is stored).
pub fn empty_scene_data() -> SceneData {
    SceneData {
        areas: collection(Vec::new()),
        labels: collection(Vec::new()),
        routes: collection(Vec::new()),
        legs: collection(Vec::new()),
        stops: collection(Vec::new()),
        points: collection(Vec::new()),
        pin: String::new(),
    }
}

/// Kilometres between two `[lon, lat]` as the crow flies.
fn km_between(from: [f64; 2], to: [f64; 2]) -> f64 {
    const EARTH_KM: f64 = 6371.0;
    let [lon_a, lat_a] = from.map(f64::to_radians);
    let [lon_b, lat_b] = to.map(f64::to_radians);
    let half = ((lat_b - lat_a) / 2.0).sin().powi(2)
        + lat_a.cos() * lat_b.cos() * ((lon_b - lon_a) / 2.0).sin().powi(2);
    2.0 * EARTH_KM * half.sqrt().asin()
}

/// The way between two stops in tenths of a km, rounded as it is said: a short
/// one to a tenth, from 10 km on to a whole one. The map, the list and the
/// legend all take it from here, and a total is the sum of what is said: nobody
/// adds up 38 + 38 = 75.
fn tenths_between(from: [f64; 2], to: [f64; 2]) -> u32 {
    let km = km_between(from, to);
    let tenths = (km * 10.0).round() as u32;
    if tenths < 100 {
        tenths
    } else {
        km.round() as u32 * 10
    }
}

fn leg_tenths(route: &SceneRoute) -> Vec<u32> {
    let legs = route.stops.windows(2);
    legs.map(|leg| tenths_between(leg[0].lonlat, leg[1].lonlat))
        .collect()
}

fn km_label(tenths: u32) -> String {
    match tenths {
        // Two places our table has on one spot.
        0 => "do 1 km".to_string(),
        short if short < 100 && short % 10 != 0 => format!("{},{} km", short / 10, short % 10),
        long => format!("{} km", (long + 5) / 10),
    }
}

/// A dot of the map: a place with the numbers of its visits. Places our table
/// knows at the same spot have one, two dots there hide each other.
struct Spot {
    lonlat: [f64; 2],
    names: Vec<String>,
    visits: Vec<String>,
}

/// The dots of all routes. The stops are counted on from one route to the next,
/// so a number is on the map once.
fn spots(routes: &[SceneRoute]) -> Vec<Spot> {
    let mut spots: Vec<Spot> = Vec::new();
    let stops = routes.iter().flat_map(|route| &route.stops);
    for (at, stop) in stops.enumerate() {
        let known = spots.iter().position(|spot| spot.lonlat == stop.lonlat);
        let known = known.unwrap_or_else(|| {
            spots.push(Spot {
                lonlat: stop.lonlat,
                names: Vec::new(),
                visits: Vec::new(),
            });
            spots.len() - 1
        });
        let spot = &mut spots[known];
        spot.visits.push((at + 1).to_string());
        if !spot.names.contains(&stop.name) {
            spot.names.push(stop.name.clone());
        }
    }
    spots
}

/// The radius of a dot that its numbers fit in: a digit is some 6.3 px wide.
fn dot_radius(numbers: &str) -> f64 {
    let wide: f64 = numbers
        .chars()
        .map(|letter| if letter == '·' { 3.0 } else { 6.3 })
        .sum();
    (wide / 2.0 + 4.0).max(9.0)
}

/// MapLibre's names for the side a text stands on, from "right of it" on, each
/// an eighth of a turn further down.
const ANCHORS: [&str; 8] = [
    "left",
    "top-left",
    "top",
    "top-right",
    "right",
    "bottom-right",
    "bottom",
    "bottom-left",
];

/// The sides of a way as `text-variable-anchor-offset` takes them, one letter
/// from the way.
fn anchors(beside: &Beside) -> Value {
    let sides = beside.sides.iter().flat_map(|[right, down]| {
        let eighth = (down.atan2(*right) / std::f64::consts::FRAC_PI_4).round();
        let anchor = ANCHORS[eighth.rem_euclid(8.0) as usize % ANCHORS.len()];
        [json!(anchor), json!([right, down])]
    });
    Value::Array(sides.collect())
}

/// A stop as the list under the map names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedStop {
    pub number: usize,
    pub name: String,
    /// The way to the next stop; none after the last one.
    pub km: Option<String>,
}

/// A route as the list under the map says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedRoute {
    pub name: String,
    pub total: String,
    pub stops: Vec<ListedStop>,
}

/// The routes with the numbers of the map.
pub fn listed_routes(routes: &[SceneRoute]) -> Vec<ListedRoute> {
    let mut before = 0;
    let listed = routes.iter().map(|route| {
        let legs = leg_tenths(route);
        let first = before + 1;
        before += route.stops.len();
        let stops = route.stops.iter().enumerate().map(|(at, stop)| ListedStop {
            number: first + at,
            name: stop.name.clone(),
            km: legs.get(at).copied().map(km_label),
        });
        ListedRoute {
            name: route.name.clone(),
            total: km_label(legs.iter().sum()),
            stops: stops.collect(),
        }
    });
    listed.collect()
}

/// The scene around the tapped `place`. Every text goes in as a GeoJSON property
/// (data, never HTML).
pub fn scene_data(scene: &PlaceScene, place: Option<[f64; 2]>) -> SceneData {
    let mut areas = Vec::new();
    let mut labels = Vec::new();
    for area in &scene.areas {
        let colour = area_colour(area.colour);
        let light = area_colour_light(area.colour);
        let mut ring: Vec<[f64; 2]> = area.ring.clone();
        if let Some(first) = ring.first().copied() {
            ring.push(first);
        }
        areas.push(json!({
            "type": "Feature",
            "properties": { "colour": colour, "light": light },
            "geometry": { "type": "Polygon", "coordinates": [ring] }
        }));
        labels.push(point(
            area.label,
            json!({
                "name": area.name.to_uppercase(),
                "sub": area.ruler.clone().unwrap_or_default(),
                "colour": colour,
                "light": light
            }),
        ));
    }
    let mut routes = Vec::new();
    let mut legs = Vec::new();
    let stops_of_routes: Vec<Vec<[f64; 2]>> = scene
        .routes
        .iter()
        .map(|route| route.stops.iter().map(|stop| stop.lonlat).collect())
        .collect();
    let tints = WAY_TINTS.iter().cycle();
    for (way, (colour, light)) in ways(&stops_of_routes).into_iter().zip(tints) {
        routes.push(json!({
            "type": "Feature",
            "properties": { "colour": colour, "light": light },
            "geometry": { "type": "LineString", "coordinates": way.line }
        }));
        // Two places a few steps apart have no way to write on.
        let tenths = tenths_between(way.ends[0], way.ends[1]);
        if let Some(beside) = way.km.filter(|_| tenths > 0) {
            legs.push(point(
                beside.at,
                json!({
                    "km": km_label(tenths),
                    "sides": anchors(&beside),
                    "colour": colour,
                    "light": light
                }),
            ));
        }
    }
    let dots = spots(&scene.routes);
    let mut pin = String::new();
    let mut stops = Vec::new();
    for dot in &dots {
        let numbers = dot.visits.join("·");
        // The pin of the tapped place is its dot, and its name is there already.
        let pinned = place == Some(dot.lonlat);
        if pinned {
            pin.clone_from(&numbers);
        }
        stops.push(point(
            dot.lonlat,
            json!({ "n": numbers, "name": dot.names.join(", "), "radius": dot_radius(&numbers), "pinned": pinned }),
        ));
    }
    // The AI often gives a stop, or the place itself, as a point too.
    let named_already = |name: &str, lonlat: [f64; 2]| {
        place.is_some_and(|place| km_between(place, lonlat) < 1.0)
            || dots.iter().any(|dot| {
                km_between(dot.lonlat, lonlat) < 1.0 || dot.names.iter().any(|known| known == name)
            })
    };
    let points = scene
        .points
        .iter()
        .filter(|p| !named_already(&p.name, p.lonlat))
        .map(|p| point(p.lonlat, json!({ "name": p.name })))
        .collect();
    SceneData {
        areas: collection(areas),
        labels: collection(labels),
        routes: collection(routes),
        legs: collection(legs),
        stops: collection(stops),
        points: collection(points),
        pin,
    }
}

/// `[[west, south], [east, north]]` the map fits: the scene's focus with the
/// place in it, else everything the scene draws with the place; `None` =
/// nothing to fit (the map stays on the place or the region).
pub fn scene_bounds(scene: Option<&PlaceScene>, place: Option<[f64; 2]>) -> Option<[[f64; 2]; 2]> {
    let mut points: Vec<[f64; 2]> = place.into_iter().collect();
    match scene.and_then(|scene| scene.focus) {
        Some([west, south, east, north]) => {
            points.push([west, south]);
            points.push([east, north]);
        }
        None => {
            for scene in scene.into_iter() {
                points.extend(scene.areas.iter().flat_map(|a| a.ring.iter().copied()));
                points.extend(
                    scene
                        .routes
                        .iter()
                        .flat_map(|r| r.stops.iter().map(|s| s.lonlat)),
                );
                points.extend(scene.points.iter().map(|p| p.lonlat));
            }
        }
    }
    if points.len() < 2 {
        return None;
    }
    let fold = |pick: fn(&[f64; 2]) -> f64, better: fn(f64, f64) -> f64| {
        points.iter().map(pick).fold(f64::NAN, better)
    };
    let west = fold(|p| p[0], f64::min);
    let east = fold(|p| p[0], f64::max);
    let south = fold(|p| p[1], f64::min);
    let north = fold(|p| p[1], f64::max);
    (west < east || south < north).then_some([[west, south], [east, north]])
}

/// "Uložené 17. 12. 2026 · model google/gemini-3.8-flash" (the device's
/// local date).
pub fn stored_label(day: u32, month: u32, year: i32, model: Option<&str>) -> String {
    match model.filter(|m| !m.is_empty()) {
        Some(model) => format!("Uložené {day}. {month}. {year} · model {model}"),
        None => format!("Uložené {day}. {month}. {year}"),
    }
}

/// How long the sheet waits before it reads a running story again: quick at
/// first (an article takes ~30 s), then slower.
pub fn poll_delay_ms(attempt: u32) -> u32 {
    if attempt < 10 {
        1_500
    } else {
        3_000
    }
}

/// The page stops polling after this many reads (~5 min), as the read-aloud does.
pub const MAX_POLLS: u32 = 100;

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::bible::place_story::{
        AreaKind, RouteStop, SceneArea, SceneEra, ScenePoint, SceneRoute,
    };

    fn scene(focus: Option<[f64; 4]>) -> PlaceScene {
        PlaceScene {
            era: SceneEra {
                title: "Ježišova služba".into(),
                years: "okolo 28 po Kr.".into(),
                summary: String::new(),
            },
            areas: vec![SceneArea {
                name: "Galilea".into(),
                kind: AreaKind::Region,
                ruler: Some("Herodes Antipas".into()),
                ring: vec![[35.1, 32.6], [35.6, 32.6], [35.6, 33.1]],
                colour: AreaColour::Teal,
                label: [35.43, 32.77],
            }],
            routes: vec![SceneRoute {
                name: "Cesta".into(),
                who: None,
                stops: vec![
                    RouteStop {
                        place_id: Some("af5884f".into()),
                        name: "Nazaret".into(),
                        lonlat: [35.3, 32.7],
                    },
                    RouteStop {
                        place_id: Some("af2161c".into()),
                        name: "Kafarnaum".into(),
                        lonlat: [35.58, 32.88],
                    },
                ],
            }],
            points: vec![ScenePoint {
                name: "Hermon".into(),
                lonlat: [35.86, 33.42],
                note: None,
            }],
            focus,
        }
    }

    #[test]
    fn every_area_colour_has_its_hex() {
        for colour in AreaColour::ALL {
            let hex = area_colour(colour);
            assert!(hex.starts_with('#') && hex.len() == 7, "{colour:?}");
            let light = area_colour_light(colour);
            assert!(light.starts_with('#') && light.len() == 7, "{colour:?}");
            assert_ne!(light, hex, "{colour:?}");
        }
        assert_eq!(area_colour(AreaColour::Rust), "#c2410c");
    }

    #[test]
    fn the_scene_becomes_closed_polygons_numbered_stops_and_named_points() {
        let data = scene_data(&scene(None), None);

        let ring = &data.areas["features"][0]["geometry"]["coordinates"][0];
        assert_eq!(ring.as_array().map(Vec::len), Some(4), "the ring is closed");
        assert_eq!(ring[0], ring[3]);
        assert_eq!(data.areas["features"][0]["properties"]["colour"], "#0f766e");
        assert_eq!(data.labels["features"][0]["properties"]["name"], "GALILEA");
        assert_eq!(
            data.labels["features"][0]["properties"]["sub"],
            "Herodes Antipas"
        );
        assert_eq!(data.stops["features"][1]["properties"]["n"], "2");
        assert_eq!(data.stops["features"][1]["properties"]["name"], "Kafarnaum");
        assert_eq!(
            data.routes["features"][0]["geometry"]["coordinates"][0][0],
            35.3
        );
        assert_eq!(data.points["features"][0]["properties"]["name"], "Hermon");
        assert_eq!(
            empty_scene_data().areas["features"]
                .as_array()
                .map(Vec::len),
            Some(0)
        );
    }

    fn route(stops: &[(&str, [f64; 2])]) -> SceneRoute {
        SceneRoute {
            name: "Cesta".into(),
            who: None,
            stops: stops
                .iter()
                .map(|(name, lonlat)| RouteStop {
                    place_id: None,
                    name: (*name).into(),
                    lonlat: *lonlat,
                })
                .collect(),
        }
    }

    fn listed(stops: &[(&str, [f64; 2])]) -> ListedRoute {
        listed_routes(&[route(stops)]).remove(0)
    }

    /// A property of every feature of a source.
    fn of(source: &Value, name: &str) -> Vec<String> {
        source["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|feature| Some(feature["properties"][name].as_str()?.to_string()))
            .collect()
    }

    /// The lines of the map.
    fn lines(data: &SceneData) -> Vec<Vec<[f64; 2]>> {
        data.routes["features"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|way| serde_json::from_value(way["geometry"]["coordinates"].clone()).unwrap())
            .collect()
    }

    const JERUSALEM: (&str, [f64; 2]) = ("Jeruzalem", [35.2345, 31.7767]);
    const GATH: (&str, [f64; 2]) = ("Gát", [34.84694, 31.69972]);
    const DAMASCUS: (&str, [f64; 2]) = ("Damask", [36.30641, 33.51114]);

    #[test]
    fn a_degree_of_latitude_is_111_km_and_one_of_longitude_shrinks_to_the_north() {
        assert!((km_between([35.0, 31.0], [35.0, 32.0]) - 111.19).abs() < 0.01);
        assert!((km_between([35.0, 60.0], [36.0, 60.0]) - 55.6).abs() < 0.1);
        assert_eq!(km_between([35.0, 31.0], [35.0, 31.0]), 0.0);
    }

    #[test]
    fn a_route_is_listed_with_the_km_of_its_legs_and_their_sum() {
        let there_and_back = listed(&[JERUSALEM, GATH, JERUSALEM, DAMASCUS]);

        let said: Vec<(usize, &str, Option<&str>)> = there_and_back
            .stops
            .iter()
            .map(|stop| (stop.number, stop.name.as_str(), stop.km.as_deref()))
            .collect();
        assert_eq!(
            said,
            [
                (1, "Jeruzalem", Some("38 km")),
                (2, "Gát", Some("38 km")),
                (3, "Jeruzalem", Some("217 km")),
                (4, "Damask", None),
            ]
        );
        assert_eq!(there_and_back.total, "293 km");
        assert_eq!(there_and_back.name, "Cesta");
    }

    /// Short ways are told to a tenth, or four of them would add up to nothing.
    #[test]
    fn short_legs_add_up_to_what_they_say() {
        let gihon = ("Gichón", [35.2364, 31.7729]);
        let gibeon = ("Gibeón", [35.18335, 31.84745]);

        let in_the_city = listed(&[JERUSALEM, gihon, JERUSALEM, gihon, JERUSALEM]);
        let to_gibeon = listed(&[JERUSALEM, gibeon, JERUSALEM]);

        assert_eq!(in_the_city.stops[0].km.as_deref(), Some("0,5 km"));
        assert_eq!(in_the_city.total, "2 km");
        assert_eq!(to_gibeon.stops[0].km.as_deref(), Some("9,2 km"));
        assert_eq!(to_gibeon.total, "18 km");
    }

    /// Our table has one spot for some places (Tabéra and Kibrót-Hattaava, Meteg-Amma and Gát).
    #[test]
    fn two_places_on_one_spot_are_both_named_on_the_map() {
        let meteg = ("Meteg-Amma", GATH.1);
        let data = drawn_of(vec![route(&[JERUSALEM, GATH, meteg, GATH, DAMASCUS])], None);
        let listed = listed(&[JERUSALEM, GATH, meteg, GATH, DAMASCUS]);

        assert_eq!(of(&data.stops, "n"), ["1", "2·3·4", "5"]);
        assert_eq!(
            of(&data.stops, "name"),
            ["Jeruzalem", "Gát, Meteg-Amma", "Damask"]
        );
        assert_eq!(of(&data.legs, "km"), ["38 km", "243 km"]);
        let numbers: Vec<usize> = listed.stops.iter().map(|stop| stop.number).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5]);
        assert_eq!(listed.stops[1].km.as_deref(), Some("do 1 km"));
        assert_eq!(listed.total, "281 km");
    }

    fn drawn_of(routes: Vec<SceneRoute>, place: Option<[f64; 2]>) -> SceneData {
        let scene = PlaceScene {
            routes,
            ..scene(None)
        };
        scene_data(&scene, place)
    }

    /// There on one side, back on the other (#1221): as one line nobody saw that
    /// Shimei came back.
    #[test]
    fn there_and_back_are_two_ways_each_in_its_direction() {
        let data = drawn_of(vec![route(&[JERUSALEM, GATH, JERUSALEM, DAMASCUS])], None);

        let lines = lines(&data);
        let ends: Vec<_> = lines
            .iter()
            .map(|way| (way[0], way[way.len() - 1]))
            .collect();
        assert_eq!(
            ends,
            [
                (JERUSALEM.1, GATH.1),
                (GATH.1, JERUSALEM.1),
                (JERUSALEM.1, DAMASCUS.1)
            ]
        );
        // Each on the right of who goes: west to the north of it, east to the south.
        let middle = (JERUSALEM.1[1] + GATH.1[1]) / 2.0;
        assert!(lines[0][12][1] > middle + 0.03, "{:?}", lines[0][12]);
        assert!(lines[1][12][1] < middle - 0.03, "{:?}", lines[1][12]);
        assert_eq!(lines[2].len(), 2, "a way without one back is straight");
        assert_eq!(of(&data.legs, "km"), ["38 km", "38 km", "217 km"]);
        let sides = |at: usize| data.legs["features"][at]["properties"]["sides"].clone();
        assert_eq!(sides(0)[0], "bottom", "the km stand above the way there");
        assert_eq!(sides(1)[0], "top", "and below the way back");
        assert_eq!(sides(0).as_array().map(Vec::len), Some(2), "only outside");
    }

    /// The owner, 2.1.2027: with more ways on a map each has a tint of its own.
    #[test]
    fn each_way_has_its_tint_and_its_km_the_same_one() {
        let stops = [JERUSALEM, GATH, JERUSALEM, DAMASCUS, GATH, DAMASCUS];
        let data = drawn_of(vec![route(&stops)], None);

        for tint in ["colour", "light"] {
            let ways = of(&data.routes, tint);
            assert_eq!(ways.len(), 5);
            assert!(ways.windows(2).all(|next| next[0] != next[1]), "{ways:?}");
            let first: std::collections::BTreeSet<_> = ways[..4].iter().collect();
            assert_eq!(first.len(), 4, "{ways:?}");
        }
        let there_and_back = drawn_of(vec![route(&[JERUSALEM, GATH, JERUSALEM])], None);
        assert_eq!(
            of(&there_and_back.legs, "colour"),
            of(&there_and_back.routes, "colour")
        );
    }

    #[test]
    fn a_dot_has_the_number_of_every_visit() {
        let data = drawn_of(vec![route(&[JERUSALEM, GATH, JERUSALEM, DAMASCUS])], None);

        assert_eq!(of(&data.stops, "n"), ["1·3", "2", "4"]);
        assert_eq!(of(&data.stops, "name"), ["Jeruzalem", "Gát", "Damask"]);
        let radius = |at: usize| data.stops["features"][at]["properties"]["radius"].as_f64();
        assert!(radius(0) > radius(1), "two numbers need more room");
        assert_eq!(radius(1), Some(9.0));
        assert_eq!(data.pin, "");
    }

    /// 1 Kings 11: Hadad and Jeroboam both flee to Egypt. With a count of its own
    /// for each route the map had 1, 2 and 3 twice.
    #[test]
    fn a_second_route_is_counted_on_and_shares_the_dots() {
        let egypt = ("Egypt", [31.2, 30.0]);
        let routes = vec![route(&[DAMASCUS, GATH, egypt]), route(&[JERUSALEM, egypt])];

        let listed = listed_routes(&routes);
        let data = drawn_of(routes, None);

        assert_eq!(of(&data.stops, "n"), ["1", "2", "3·5", "4"]);
        let numbers: Vec<usize> = listed[1].stops.iter().map(|stop| stop.number).collect();
        assert_eq!(numbers, [4, 5]);
    }

    /// The pin lies over the dot of its place: it takes the number over.
    #[test]
    fn the_tapped_place_has_its_numbers_on_the_pin() {
        let to_gath = || vec![route(&[JERUSALEM, GATH, JERUSALEM])];

        let data = drawn_of(to_gath(), Some(JERUSALEM.1));
        let elsewhere = drawn_of(to_gath(), Some(DAMASCUS.1));

        assert_eq!(data.pin, "1·3");
        let pinned = |at: usize| data.stops["features"][at]["properties"]["pinned"].as_bool();
        assert_eq!([pinned(0), pinned(1)], [Some(true), Some(false)]);
        assert_eq!(elsewhere.pin, "");
    }

    /// The AI names Damascus as a stop and as a point, with a shorter coordinate.
    #[test]
    fn a_stop_and_the_tapped_place_are_not_named_again_as_points() {
        let named = |name: &str, lonlat: [f64; 2]| ScenePoint {
            name: name.into(),
            lonlat,
            note: None,
        };
        let mut scene = scene(None);
        scene.routes = vec![route(&[DAMASCUS, GATH])];
        scene.points = vec![
            named("Damask", [36.3064, 33.5111]),
            named("Gát", [34.9, 31.75]),
            named("Mesto Dávidovo", [35.2346, 31.777]),
            named("Jezreel", [35.328, 32.5579]),
        ];

        let points = scene_data(&scene, Some(JERUSALEM.1)).points;

        assert_eq!(of(&points, "name"), ["Jezreel"]);
    }

    #[test]
    fn the_km_stand_in_the_middle_of_a_way_on_its_freer_side() {
        let (north, south) = (("Sever", [35.0, 33.0]), ("Juh", [35.0, 31.0]));
        let first = |lon: f64| {
            let beside = route(&[("Vedľa", [lon, 32.0]), ("Ďalej", [lon, 32.3])]);
            drawn_of(vec![route(&[north, south]), beside], None).legs["features"][0].clone()
        };

        let east = first(36.0);
        assert!((east["geometry"]["coordinates"][0].as_f64().unwrap() - 35.0).abs() < 1e-9);
        // The middle of the line as it is drawn: some metres from the mean latitude.
        assert!((east["geometry"]["coordinates"][1].as_f64().unwrap() - 32.0).abs() < 0.01);
        let sides = &east["properties"]["sides"];
        assert_eq!(
            [&sides[0], &sides[2]],
            ["right", "left"],
            "the east is taken"
        );
        assert_eq!(sides[1][0], -1.0, "one letter to the left");
        assert_eq!(first(34.0)["properties"]["sides"][0], "left");
    }

    /// 1 Kings 20 (#1219): Aphek lies on the line from Damascus to Samaria, so
    /// "172 km" stood between Damascus and Aphek.
    #[test]
    fn a_way_that_passes_another_stop_goes_round_it_with_its_km() {
        let samaria = ("Samária", [35.195, 32.27611]);
        let aphek = ("Afék", [35.63729, 32.78368]);
        let data = drawn_of(vec![route(&[DAMASCUS, samaria, DAMASCUS, aphek])], None);

        assert_eq!(of(&data.legs, "km"), ["172 km", "172 km", "102 km"]);
        let lines = lines(&data);
        assert_eq!(lines[2], [DAMASCUS.1, aphek.1], "a free way is straight");
        for round in &lines[..2] {
            for stop in round {
                assert!(km_between(*stop, aphek.1) > 20.0, "{stop:?} is at Aphek");
            }
        }
        let number: [f64; 2] =
            serde_json::from_value(data.legs["features"][0]["geometry"]["coordinates"].clone())
                .unwrap();
        assert!(lines[0].contains(&number), "the number is at its own way");
        let straight = [
            (DAMASCUS.1[0] + aphek.1[0]) / 2.0,
            (DAMASCUS.1[1] + aphek.1[1]) / 2.0,
        ];
        assert!(
            km_between(number, straight) > 30.0,
            "the two numbers are apart"
        );
    }

    #[test]
    fn an_arc_takes_the_side_with_more_room() {
        let (north, south) = (("Sever", [35.0, 33.0]), ("Juh", [35.0, 31.0]));
        let side = |lon: f64| {
            let data = drawn_of(vec![route(&[north, south, ("Vedľa", [lon, 32.0])])], None);
            let number = &data.legs["features"][0]["geometry"]["coordinates"];
            number[0].as_f64().unwrap() - 35.0
        };

        assert!(side(35.1) < -0.2, "the stop is in the east");
        assert!(side(34.9) > 0.2, "the stop is in the west");
        assert!(
            side(35.7).abs() < 1e-9,
            "the stop and its number are far enough"
        );
    }

    /// The numbers of the map that stand on, or nearly on, the line of another way.
    fn on_another_line(data: &SceneData) -> Vec<String> {
        let apart = |[a, b]: [f64; 2], [c, d]: [f64; 2]| (a - c).hypot(b - d);
        let from_line = |point: [f64; 2], line: &[[f64; 2]]| {
            line.windows(2)
                .flat_map(|part| (0..=50).map(move |at| (part, f64::from(at) / 50.0)))
                .map(|(part, at)| {
                    let on = [0, 1].map(|i| part[0][i] + (part[1][i] - part[0][i]) * at);
                    apart(point, on)
                })
                .fold(f64::INFINITY, f64::min)
        };
        let lines = lines(data);
        data.legs["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|leg| {
                let number =
                    serde_json::from_value(leg["geometry"]["coordinates"].clone()).unwrap();
                let mut near: Vec<(f64, f64)> = lines
                    .iter()
                    .map(|line| {
                        (
                            from_line(number, line),
                            apart(line[0], line[line.len() - 1]),
                        )
                    })
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                near.len() > 1 && near[1].0 < near[0].1 * 0.05
            })
            .map(|leg| leg["properties"]["km"].as_str().unwrap().to_string())
            .collect()
    }

    fn drawn(routes: &[&[[f64; 2]]]) -> SceneData {
        let named = |stops: &&[[f64; 2]]| {
            let stops: Vec<_> = stops.iter().map(|stop| ("Miesto", *stop)).collect();
            route(&stops)
        };
        drawn_of(routes.iter().map(named).collect(), None)
    }

    /// Two long ways that end side by side run together all the way.
    #[test]
    fn ways_to_neighbouring_places_keep_their_numbers_apart() {
        let (babylon, bethlehem) = ([44.42, 32.54], [35.2, 31.705]);
        let (dan, gibeon) = ([35.652, 33.249], [35.183, 31.847]);

        let magi = drawn(&[&[babylon, JERUSALEM.1, bethlehem, babylon]]);
        let north = drawn(&[&[JERUSALEM.1, dan, gibeon]]);

        assert_eq!(of(&magi.legs, "km"), ["869 km", "8,6 km", "873 km"]);
        assert_eq!(on_another_line(&magi), [""; 0]);
        assert_eq!(of(&north.legs, "km"), ["168 km", "162 km"]);
        assert_eq!(on_another_line(&north), [""; 0]);
    }

    /// An arc is taken only where it is better than what it replaces.
    #[test]
    fn an_arc_never_lands_on_another_stop() {
        let data = drawn(&[&[
            [35.0, 33.0],
            [35.0, 31.0],
            [35.42, 32.01],
            [34.58, 32.01],
            [35.26, 32.01],
        ]]);

        assert_eq!(of(&data.legs, "km"), ["222 km", "119 km", "79 km", "64 km"]);
        assert_eq!(on_another_line(&data), [""; 0]);
    }

    /// A line through a stop of another way would look like two ways.
    #[test]
    fn a_line_never_runs_through_a_stop_of_another_way() {
        let stop = [35.0, 32.6];

        let data = drawn(&[&[[35.0, 33.0], [35.0, 31.0], [37.0, 31.0], stop]]);

        let round = &lines(&data)[0];
        assert!(round.len() > 2, "an arc");
        for on in round {
            assert!(km_between(*on, stop) > 10.0, "{on:?} is at the stop");
        }
        assert_eq!(of(&data.legs, "km").len(), 3);
    }

    /// No number is better than one on the line of another way; the list has it.
    #[test]
    fn a_number_without_a_free_place_is_left_to_the_list() {
        let crossing = [[35.0, 33.0], [35.0, 31.0], [34.0, 32.01], [36.0, 32.01]];

        let data = drawn(&[&crossing]);

        assert_eq!(of(&data.legs, "km"), ["147 km", "189 km"]);
        assert_eq!(on_another_line(&data), [""; 0]);
        assert_eq!(lines(&data).len(), 3, "the way itself is drawn");
    }

    #[test]
    fn a_way_taken_again_or_by_two_routes_is_drawn_once() {
        let again = drawn(&[&[JERUSALEM.1, GATH.1, JERUSALEM.1, GATH.1]]);
        let shared = drawn(&[&[JERUSALEM.1, GATH.1], &[JERUSALEM.1, GATH.1, DAMASCUS.1]]);

        assert_eq!(of(&again.legs, "km"), ["38 km", "38 km"]);
        assert_eq!(lines(&again).len(), 2, "there and back");
        assert_eq!(of(&shared.legs, "km"), ["38 km", "243 km"]);
        assert_eq!(lines(&shared).len(), 2);
    }

    #[test]
    fn a_short_hop_leaves_the_long_way_straight_and_a_few_steps_have_no_number() {
        let (gate, hill) = ([35.2349, 31.7767], [35.26, 31.83]);

        let steps = drawn(&[&[JERUSALEM.1, gate]]);
        let hop = drawn(&[&[JERUSALEM.1, hill, JERUSALEM.1, DAMASCUS.1]]);

        assert_eq!(lines(&steps), [vec![JERUSALEM.1, gate]]);
        assert_eq!(of(&steps.legs, "km"), [""; 0]);
        assert_eq!(lines(&hop)[2], [JERUSALEM.1, DAMASCUS.1]);
    }

    #[test]
    fn the_map_fits_the_focus_with_the_place_or_everything_drawn() {
        let place = Some([36.5, 31.0]);

        let focused = scene_bounds(Some(&scene(Some([35.0, 32.0, 36.0, 33.5]))), place);
        let drawn = scene_bounds(Some(&scene(None)), None);

        assert_eq!(
            focused,
            Some([[35.0, 31.0], [36.5, 33.5]]),
            "the place widens the focus"
        );
        assert_eq!(drawn, Some([[35.1, 32.6], [35.86, 33.42]]));
        assert_eq!(
            scene_bounds(None, place),
            None,
            "one point is nothing to fit"
        );
        assert_eq!(scene_bounds(None, None), None);
    }

    #[test]
    fn the_stored_line_names_the_day_and_the_model() {
        assert_eq!(
            stored_label(17, 12, 2026, Some("google/gemini-3.8-flash")),
            "Uložené 17. 12. 2026 · model google/gemini-3.8-flash"
        );
        assert_eq!(stored_label(1, 2, 2027, None), "Uložené 1. 2. 2027");
    }

    #[test]
    fn polls_slow_down_after_the_first_ones() {
        assert_eq!(poll_delay_ms(0), 1_500);
        assert_eq!(poll_delay_ms(9), 1_500);
        assert_eq!(poll_delay_ms(10), 3_000);
    }
}
