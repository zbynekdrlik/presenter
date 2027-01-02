//! The place sheet's stories (#1089), the pure half: the era scene as the
//! map's GeoJSON, the km of its routes (#1217), the view the map opens on, the
//! area palette, the stored line and the poll pace. Host-tested with
//! `cargo test --lib`.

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

/// The scene's GeoJSON sources, one per layer group.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneData {
    pub areas: Value,
    pub labels: Value,
    /// One line for each way between two stops.
    pub routes: Value,
    /// The km of each way, a point in the middle of its line.
    pub legs: Value,
    pub stops: Value,
    pub points: Value,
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

/// Each leg of a route in tenths of a km, rounded as it is said: a short way
/// to a tenth, from 10 km on to a whole one. The map, the list and the legend
/// all take it from here, and a total is the sum of what is said: nobody adds
/// up 38 + 38 = 75.
fn leg_tenths(route: &SceneRoute) -> Vec<u32> {
    route
        .stops
        .windows(2)
        .map(|leg| {
            let km = km_between(leg[0].lonlat, leg[1].lonlat);
            let tenths = (km * 10.0).round() as u32;
            if tenths < 100 {
                tenths
            } else {
                km.round() as u32 * 10
            }
        })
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

/// A numbered dot of the map. A place the route returns to has one, and so have
/// places our table knows at the same spot: two dots there hide each other.
struct Spot {
    lonlat: [f64; 2],
    names: Vec<String>,
}

/// The dots of a route, and for each stop the number of its dot.
fn spots(route: &SceneRoute) -> (Vec<Spot>, Vec<usize>) {
    let mut spots: Vec<Spot> = Vec::new();
    let mut numbers = Vec::new();
    for stop in &route.stops {
        let at = spots
            .iter()
            .position(|spot| spot.lonlat == stop.lonlat)
            .unwrap_or(spots.len());
        if at == spots.len() {
            spots.push(Spot {
                lonlat: stop.lonlat,
                names: Vec::new(),
            });
        }
        if !spots[at].names.contains(&stop.name) {
            spots[at].names.push(stop.name.clone());
        }
        numbers.push(at + 1);
    }
    (spots, numbers)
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

pub fn listed_route(route: &SceneRoute) -> ListedRoute {
    let legs = leg_tenths(route);
    let (_, numbers) = spots(route);
    ListedRoute {
        name: route.name.clone(),
        total: km_label(legs.iter().sum()),
        stops: route
            .stops
            .iter()
            .zip(numbers)
            .enumerate()
            .map(|(at, (stop, number))| ListedStop {
                number,
                name: stop.name.clone(),
                km: legs.get(at).copied().map(km_label),
            })
            .collect(),
    }
}

/// A stop nearer to a line than this part of its length would stand on it, and
/// so would the line to that stop.
const CLEAR: f64 = 0.12;
/// How far the middle of an arc is from the straight line, as a part of it.
const BOW: f64 = 0.18;
const ARC_STEPS: usize = 24;

/// The line between two neighbouring stops. There, back and there again is one
/// way with one number (#1219).
struct Way {
    line: Vec<[f64; 2]>,
    middle: [f64; 2],
    tenths: u32,
}

fn ways(scene: &PlaceScene) -> Vec<Way> {
    let stops: Vec<[f64; 2]> = scene
        .routes
        .iter()
        .flat_map(|route| route.stops.iter().map(|stop| stop.lonlat))
        .collect();
    let mut taken: Vec<[[f64; 2]; 2]> = Vec::new();
    let mut ways = Vec::new();
    for route in &scene.routes {
        for (leg, tenths) in route.stops.windows(2).zip(leg_tenths(route)) {
            let (from, to) = (leg[0].lonlat, leg[1].lonlat);
            if from == to || taken.contains(&[from, to]) || taken.contains(&[to, from]) {
                continue;
            }
            taken.push([from, to]);
            ways.push(way(from, to, &stops, tenths));
        }
    }
    ways
}

/// A straight line, or an arc round the stops it would pass, on the side with
/// more room.
fn way(from: [f64; 2], to: [f64; 2], stops: &[[f64; 2]], tenths: u32) -> Way {
    // As the map lies on the screen: a straight line there is straight here.
    let (start, end) = (on_screen(from), on_screen(to));
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let square = dx * dx + dy * dy;
    let height = |along: f64, bow: f64| 4.0 * along * (1.0 - along) * bow;
    let passed: Vec<(f64, f64)> = stops
        .iter()
        .map(|stop| {
            let [x, y] = on_screen(*stop);
            let (x, y) = (x - start[0], y - start[1]);
            ((x * dx + y * dy) / square, (y * dx - x * dy) / square)
        })
        .filter(|(along, _)| (0.05..0.95).contains(along))
        .collect();
    let room = |bow: f64| {
        passed
            .iter()
            .map(|(along, side)| (side - height(*along, bow)).abs())
            .fold(f64::INFINITY, f64::min)
    };
    let bow = if room(0.0) >= CLEAR {
        0.0
    } else if room(BOW) >= room(-BOW) {
        BOW
    } else {
        -BOW
    };
    let at = |along: f64| {
        let off = height(along, bow);
        on_earth([
            start[0] + dx * along - dy * off,
            start[1] + dy * along + dx * off,
        ])
    };
    let line = if bow == 0.0 {
        vec![from, to]
    } else {
        let between = (1..ARC_STEPS).map(|step| at(step as f64 / ARC_STEPS as f64));
        std::iter::once(from).chain(between).chain([to]).collect()
    };
    Way {
        line,
        middle: at(0.5),
        tenths,
    }
}

/// `[lon, lat]` in the Mercator projection of the map, both in degrees.
fn on_screen([lon, lat]: [f64; 2]) -> [f64; 2] {
    let half = std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0;
    [lon, half.tan().ln().to_degrees()]
}

fn on_earth([x, y]: [f64; 2]) -> [f64; 2] {
    let half = y.to_radians().exp().atan();
    [x, (2.0 * half - std::f64::consts::FRAC_PI_2).to_degrees()]
}

/// Every text goes in as a GeoJSON property (data, never HTML).
pub fn scene_data(scene: &PlaceScene) -> SceneData {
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
    for way in ways(scene) {
        routes.push(json!({
            "type": "Feature",
            "properties": {},
            "geometry": { "type": "LineString", "coordinates": way.line }
        }));
        // Two places a few steps apart have no line to write on.
        if way.tenths > 0 {
            legs.push(point(way.middle, json!({ "km": km_label(way.tenths) })));
        }
    }
    let mut stops = Vec::new();
    for route in &scene.routes {
        let (dots, _) = spots(route);
        for (at, dot) in dots.iter().enumerate() {
            stops.push(point(
                dot.lonlat,
                json!({ "n": (at + 1).to_string(), "name": dot.names.join(", ") }),
            ));
        }
    }
    let points = scene
        .points
        .iter()
        .map(|p| point(p.lonlat, json!({ "name": p.name })))
        .collect();
    SceneData {
        areas: collection(areas),
        labels: collection(labels),
        routes: collection(routes),
        legs: collection(legs),
        stops: collection(stops),
        points: collection(points),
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
                points.extend(ways(scene).into_iter().flat_map(|way| way.line));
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
        let data = scene_data(&scene(None));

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
        let there_and_back = listed_route(&route(&[JERUSALEM, GATH, JERUSALEM, DAMASCUS]));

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
                (1, "Jeruzalem", Some("217 km")),
                (3, "Damask", None),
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

        let in_the_city = listed_route(&route(&[JERUSALEM, gihon, JERUSALEM, gihon, JERUSALEM]));
        let to_gibeon = listed_route(&route(&[JERUSALEM, gibeon, JERUSALEM]));

        assert_eq!(in_the_city.stops[0].km.as_deref(), Some("0,5 km"));
        assert_eq!(in_the_city.total, "2 km");
        assert_eq!(to_gibeon.stops[0].km.as_deref(), Some("9,2 km"));
        assert_eq!(to_gibeon.total, "18 km");
    }

    /// Our table has one spot for some places (Tabéra and Kibrót-Hattaava, Meteg-Amma and Gát).
    #[test]
    fn two_places_on_one_spot_are_both_named_on_the_map() {
        let meteg = ("Meteg-Amma", GATH.1);
        let mut scene = scene(None);
        scene.routes = vec![route(&[JERUSALEM, GATH, meteg, GATH, DAMASCUS])];

        let data = scene_data(&scene);
        let listed = listed_route(&scene.routes[0]);

        assert_eq!(of(&data.stops, "n"), ["1", "2", "3"]);
        assert_eq!(
            of(&data.stops, "name"),
            ["Jeruzalem", "Gát, Meteg-Amma", "Damask"]
        );
        assert_eq!(of(&data.legs, "km"), ["38 km", "243 km"]);
        let numbers: Vec<usize> = listed.stops.iter().map(|stop| stop.number).collect();
        assert_eq!(numbers, [1, 2, 2, 2, 3]);
        assert_eq!(listed.stops[1].km.as_deref(), Some("do 1 km"));
        assert_eq!(listed.total, "281 km");
    }

    #[test]
    fn the_map_has_the_km_in_the_middle_of_each_way_and_one_number_on_a_place() {
        let mut scene = scene(None);
        scene.routes = vec![route(&[JERUSALEM, GATH, JERUSALEM, DAMASCUS])];

        let data = scene_data(&scene);

        assert_eq!(
            of(&data.legs, "km"),
            ["38 km", "217 km"],
            "there and back is one way"
        );
        let middle = &data.legs["features"][0]["geometry"]["coordinates"];
        assert!((middle[0].as_f64().unwrap() - 35.04072).abs() < 1e-9);
        // The middle of the line as it is drawn: some metres from the mean latitude.
        assert!((middle[1].as_f64().unwrap() - 31.73821).abs() < 1e-4);
        assert_eq!(of(&data.stops, "n"), ["1", "2", "3"]);
        assert_eq!(of(&data.stops, "name"), ["Jeruzalem", "Gát", "Damask"]);
        let lines = lines(&data);
        assert_eq!(
            lines,
            [vec![JERUSALEM.1, GATH.1], vec![JERUSALEM.1, DAMASCUS.1]]
        );
    }

    /// 1 Kings 20 (#1219): Aphek lies on the line from Damascus to Samaria, so
    /// "172 km" stood between Damascus and Aphek.
    #[test]
    fn a_way_that_passes_another_stop_goes_round_it_with_its_km() {
        let samaria = ("Samária", [35.195, 32.27611]);
        let aphek = ("Afék", [35.63729, 32.78368]);
        let mut scene = scene(None);
        scene.routes = vec![route(&[DAMASCUS, samaria, DAMASCUS, aphek])];

        let data = scene_data(&scene);

        assert_eq!(of(&data.legs, "km"), ["172 km", "102 km"]);
        let lines = lines(&data);
        assert_eq!(lines[1], [DAMASCUS.1, aphek.1], "a free way is straight");
        let round = &lines[0];
        assert_eq!(round.first(), Some(&DAMASCUS.1));
        assert_eq!(round.last(), Some(&samaria.1));
        let number: [f64; 2] =
            serde_json::from_value(data.legs["features"][0]["geometry"]["coordinates"].clone())
                .unwrap();
        assert!(round.contains(&number), "the number stands on its own line");
        for stop in round {
            assert!(km_between(*stop, aphek.1) > 20.0, "{stop:?} is at Aphek");
        }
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
            let mut scene = scene(None);
            scene.routes = vec![route(&[north, south, ("Vedľa", [lon, 32.0])])];
            let number = &scene_data(&scene).legs["features"][0]["geometry"]["coordinates"];
            number[0].as_f64().unwrap() - 35.0
        };

        assert!(side(35.1) < -0.2, "the stop is in the east");
        assert!(side(34.9) > 0.2, "the stop is in the west");
        assert!(side(35.4).abs() < 1e-9, "the stop is far enough");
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
        let mut scene = scene(None);
        scene.routes = routes
            .iter()
            .map(|stops| {
                route(
                    &stops
                        .iter()
                        .map(|stop| ("Miesto", *stop))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        scene_data(&scene)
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
        let shared = drawn(&[&[JERUSALEM.1, GATH.1], &[GATH.1, JERUSALEM.1, DAMASCUS.1]]);

        assert_eq!(of(&again.legs, "km"), ["38 km"]);
        assert_eq!(lines(&again).len(), 1);
        assert_eq!(of(&shared.legs, "km"), ["38 km", "217 km"]);
        assert_eq!(lines(&shared).len(), 2);
    }

    #[test]
    fn a_short_hop_leaves_the_long_way_straight_and_a_few_steps_have_no_number() {
        let (gate, hill) = ([35.2349, 31.7767], [35.26, 31.83]);

        let steps = drawn(&[&[JERUSALEM.1, gate]]);
        let hop = drawn(&[&[JERUSALEM.1, hill, JERUSALEM.1, DAMASCUS.1]]);

        assert_eq!(lines(&steps), [vec![JERUSALEM.1, gate]]);
        assert_eq!(of(&steps.legs, "km"), [""; 0]);
        assert_eq!(lines(&hop)[1], [JERUSALEM.1, DAMASCUS.1]);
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
