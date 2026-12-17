//! #1089: the checks a model's scene and article pass before they are stored.

use super::place_story::*;
use serde_json::json;

const NAZARET: [f64; 2] = [35.29769, 32.70214];
const KAFARNAUM: [f64; 2] = [35.575, 32.88111];

fn known(id: &str) -> Option<(String, [f64; 2])> {
    match id {
        "af5884f" => Some(("Nazaret".to_string(), NAZARET)),
        "af2161c" => Some(("Kafarnaum".to_string(), KAFARNAUM)),
        _ => None,
    }
}

fn era() -> serde_json::Value {
    json!({ "title": "Ježišova služba v Galilei", "years": "okolo 28 po Kr.", "summary": "Ježiš sa usádza v Kafarname." })
}

fn area(name: &str, ring: serde_json::Value) -> serde_json::Value {
    json!({ "name": name, "kind": "province", "ruler": "", "colour": "rust", "ring": ring })
}

fn galilee() -> serde_json::Value {
    json!([
        [35.08, 32.62],
        [35.45, 32.58],
        [35.65, 32.75],
        [35.6, 33.08],
        [35.2, 33.08],
        [35.08, 32.62]
    ])
}

fn stop_of(id: &str) -> serde_json::Value {
    json!({ "placeId": id, "name": "", "lon": 0, "lat": 0 })
}

fn parse(value: &serde_json::Value) -> Result<(PlaceScene, SceneDrops), StoryParseError> {
    parse_scene(&value.to_string(), &known)
}

#[test]
fn a_valid_scene_keeps_its_areas_routes_and_points() {
    let answer = json!({
        "era": era(),
        "areas": [
            area("GALILEA", galilee()),
            area("DEKAPOLIS", json!([[35.66, 32.72], [35.85, 32.15], [36.35, 32.55], [35.9, 32.85]]))
        ],
        "routes": [{ "name": "Z Nazareta do Kafarnaumu", "who": "Ježiš", "stops": [stop_of("af5884f"), stop_of("af2161c")] }],
        "points": [{ "name": "Galilejské more", "lon": 35.59, "lat": 32.8, "note": "" }],
        "focus": [34.8, 31.9, 36.2, 33.4]
    });

    let (scene, drops) = parse(&answer).expect("valid scene");

    assert_eq!(drops, SceneDrops::default());
    assert_eq!(scene.era.title, "Ježišova služba v Galilei");
    assert_eq!(scene.areas.len(), 2);
    let galilee = &scene.areas[0];
    assert_eq!(galilee.ring.len(), 5, "the closing vertex is not repeated");
    let (west, east) = (35.08, 35.65);
    let (south, north) = (32.58, 33.08);
    assert!(galilee.label[0] > west && galilee.label[0] < east);
    assert!(galilee.label[1] > south && galilee.label[1] < north);
    assert_eq!(galilee.colour, AreaColour::Rust);
    assert_eq!(galilee.kind, AreaKind::Province);
    assert_eq!(galilee.ruler, None);
    let route = &scene.routes[0];
    assert_eq!(
        route.stops[0].lonlat, NAZARET,
        "our coordinates, never the model's"
    );
    assert_eq!(route.stops[0].place_id.as_deref(), Some("af5884f"));
    assert_eq!(route.stops[1].name, "Kafarnaum");
    assert_eq!(route.who.as_deref(), Some("Ježiš"));
    assert_eq!(scene.points[0].name, "Galilejské more");
    assert_eq!(scene.points[0].note, None);
    assert_eq!(scene.focus, Some([34.8, 31.9, 36.2, 33.4]));
}

#[test]
fn garbage_geometry_is_dropped_not_fixed() {
    let many: Vec<[f64; 2]> = (0..61)
        .map(|i| {
            let angle = f64::from(i) / 61.0 * std::f64::consts::TAU;
            [35.0 + angle.cos(), 32.0 + angle.sin()]
        })
        .collect();
    let answer = json!({
        "era": era(),
        "areas": [
            area("MOTÝĽ", json!([[35.0, 32.0], [36.0, 33.0], [36.0, 32.0], [35.0, 33.0]])),
            area("ČIARA", json!([[35.0, 32.0], [36.0, 33.0]])),
            area("ATLANTIK", json!([[-10.0, 32.0], [36.0, 33.0], [36.0, 32.0]])),
            area("PRIVEĽA", json!(many)),
            area("GALILEA", galilee())
        ],
        "routes": [{ "name": "Cesta", "who": "", "stops": [stop_of("af5884f"), stop_of("zzz0000"), stop_of("af2161c")] }],
        "points": [
            { "name": "", "lon": 35.5, "lat": 32.5, "note": "" },
            { "name": "Hermon", "lon": 35.86, "lat": 33.42, "note": "vrch" }
        ],
        "focus": [36.0, 31.0, 35.0, 33.0]
    });

    let (scene, drops) = parse(&answer).expect("scene with what survived");

    assert_eq!(
        drops,
        SceneDrops {
            areas: 4,
            stops: 1,
            points: 1
        }
    );
    assert_eq!(scene.areas.len(), 1);
    assert_eq!(scene.areas[0].name, "GALILEA");
    assert_eq!(
        scene.routes[0].stops.len(),
        2,
        "the unknown stop is gone, the route stays"
    );
    assert_eq!(scene.points.len(), 1);
    assert_eq!(scene.points[0].note.as_deref(), Some("vrch"));
    assert_eq!(scene.focus, None, "west east of east");
}

#[test]
fn a_route_left_with_one_stop_is_not_drawn() {
    let answer = json!({
        "era": era(), "areas": [], "points": [], "focus": [],
        "routes": [{ "name": "Cesta", "who": "", "stops": [stop_of("af5884f"), stop_of("zzz0000")] }]
    });

    let (scene, drops) = parse(&answer).expect("scene");

    assert!(scene.routes.is_empty());
    assert_eq!(drops.stops, 1);
}

#[test]
fn a_stop_by_name_and_coordinates_is_kept_inside_the_region() {
    let answer = json!({
        "era": era(), "areas": [], "points": [], "focus": [],
        "routes": [{ "name": "Plavba", "who": "Pavol", "stops": [
            { "placeId": "", "name": "Malta", "lon": 14.4, "lat": 35.9 },
            { "placeId": "", "name": "Rím", "lon": 12.48, "lat": 41.89 },
            { "placeId": "", "name": "Lima", "lon": -77.0, "lat": -12.0 }
        ] }]
    });

    let (scene, drops) = parse(&answer).expect("scene");

    let names: Vec<&str> = scene.routes[0]
        .stops
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(names, ["Malta", "Rím"]);
    assert_eq!(scene.routes[0].stops[0].place_id, None);
    assert_eq!(drops.stops, 1);
}

#[test]
fn a_scene_with_only_its_era_is_valid() {
    let answer = json!({ "era": era(), "areas": [], "routes": [], "points": [], "focus": [] });

    let (scene, drops) = parse(&answer).expect("era only");

    assert!(scene.areas.is_empty() && scene.routes.is_empty() && scene.points.is_empty());
    assert_eq!(drops, SceneDrops::default());
}

#[test]
fn a_scene_without_an_era_is_refused() {
    let none = json!({ "areas": [], "routes": [], "points": [], "focus": [] });
    let blank = json!({ "era": { "title": "  ", "years": "", "summary": "" }, "areas": [] });

    assert_eq!(parse(&none), Err(StoryParseError::NoEra));
    assert_eq!(parse(&blank), Err(StoryParseError::NoEra));
}

#[test]
fn prose_around_the_json_is_tolerated() {
    let body = json!({ "era": era(), "areas": [], "routes": [], "points": [], "focus": [] });
    let text = format!("Here is the map:\n```json\n{body}\n```\n");

    let (scene, _) = parse_scene(&text, &known).expect("fenced JSON");

    assert_eq!(scene.era.years, "okolo 28 po Kr.");
    assert!(matches!(
        parse_scene("no json here", &known),
        Err(StoryParseError::NotJson(_))
    ));
}

#[test]
fn an_unknown_colour_takes_the_palette_in_turn() {
    let mut first = area("A", galilee());
    first["colour"] = json!("pink");
    let mut second = area("B", galilee());
    second["colour"] = json!("");
    let answer =
        json!({ "era": era(), "areas": [first, second], "routes": [], "points": [], "focus": [] });

    let (scene, _) = parse(&answer).expect("scene");

    assert_eq!(scene.areas[0].colour, AreaColour::ALL[0]);
    assert_eq!(scene.areas[1].colour, AreaColour::ALL[1]);
}

#[test]
fn an_article_needs_a_section_and_clamps_news_sources() {
    let answer = json!({
        "sections": [
            { "heading": "O mieste", "text": "Rybárske mestečko." },
            { "heading": "Prázdne", "text": "   " }
        ],
        "news": [
            { "date": "2025", "text": "Nový nález.", "source": 2 },
            { "date": "2024", "text": "Iný nález.", "source": 7 },
            { "date": "2023", "text": "Bez zdroja.", "source": 0 }
        ],
        "videoUrls": ["https://youtu.be/abcdefghijk", "https://youtu.be/abcdefghijk", " "]
    });

    let draft = parse_article(&answer.to_string(), 3).expect("article");

    assert_eq!(draft.sections.len(), 1);
    assert_eq!(draft.sections[0].heading, "O mieste");
    let sources: Vec<Option<usize>> = draft.news.iter().map(|n| n.source).collect();
    assert_eq!(sources, [Some(2), None, None]);
    assert_eq!(draft.video_urls, ["https://youtu.be/abcdefghijk"]);
    let empty = json!({ "sections": [], "news": [], "videoUrls": [] });
    assert_eq!(
        parse_article(&empty.to_string(), 0),
        Err(StoryParseError::NoSection)
    );
}

#[test]
fn story_keys_round_trip() {
    let keys = [
        StoryKey::Article {
            place_id: "a0a52ec".to_string(),
        },
        StoryKey::Scene {
            book: "JOL".to_string(),
            chapter: 3,
        },
    ];
    for key in keys {
        assert_eq!(StoryKey::parse(&key.as_text()), Some(key.clone()));
    }
    assert_eq!(StoryKey::parse("scene:JOL.x"), None);
    assert_eq!(StoryKey::parse("scene:JOL.0"), None);
    assert_eq!(StoryKey::parse("article:../x"), None);
    assert_eq!(StoryKey::parse("other:1"), None);
    assert_eq!(StoryStatus::parse("ready"), Some(StoryStatus::Ready));
    assert_eq!(StoryStatus::Running.as_str(), "running");
}

#[test]
fn the_prompts_carry_references_and_our_places_only() {
    let places = vec![("af2161c".to_string(), "Kafarnaum".to_string(), KAFARNAUM)];
    let scene = scene_messages("Matúš", "MAT", 4, &places, "Kafarnaum");
    let scene_text = scene[1]["content"].as_str().expect("user content");
    assert!(scene_text.contains("MAT.4"));
    assert!(scene_text.contains("af2161c | Kafarnaum | 35.5750, 32.8811"));

    let references = vec!["Mt 4:13".to_string(), "Mk 1:21".to_string()];
    let search = article_search_messages("Kafarnaum", "Capernaum", Some("Tell Hum"), &references);
    let search_text = search[1]["content"].as_str().expect("user content");
    assert!(search_text.contains("Mt 4:13, Mk 1:21"));
    assert!(search_text.contains("Tell Hum"));

    let sources = vec![ArticleSource {
        title: "Capernaum".to_string(),
        url: "https://example.org/c".to_string(),
        site: "example.org".to_string(),
    }];
    let structure = article_structure_messages("Kafarnaum", "notes", &sources);
    let structure_text = structure[1]["content"].as_str().expect("user content");
    assert!(structure_text.contains("[1] Capernaum — https://example.org/c"));
}

#[test]
fn the_schemas_are_strict_json_schema_formats() {
    for schema in [scene_schema(), article_schema()] {
        assert_eq!(schema["type"], "json_schema");
        assert_eq!(schema["json_schema"]["strict"], true);
        assert_eq!(
            schema["json_schema"]["schema"]["additionalProperties"],
            false
        );
    }
}

#[test]
fn a_degenerate_ring_has_its_mean_as_centroid() {
    let flat = [[35.0, 32.0], [36.0, 32.0], [37.0, 32.0]];

    assert_eq!(centroid(&flat), [36.0, 32.0]);
}
