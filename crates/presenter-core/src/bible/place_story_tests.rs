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

fn source(url: &str) -> ArticleSource {
    ArticleSource {
        title: "T".to_string(),
        url: url.to_string(),
        site: String::new(),
    }
}

#[test]
fn an_article_needs_a_section_and_cites_news_by_the_searched_urls() {
    let sources = [source("https://a.org/x"), source("https://b.org/y")];
    let answer = json!({
        "sections": [
            { "heading": "O mieste", "text": "Rybárske mestečko." },
            { "heading": "Prázdne", "text": "   " }
        ],
        "news": [
            { "date": "2025", "text": "Nový nález.", "sourceUrl": "https://b.org/y/" },
            { "date": "2024", "text": "Iný nález.", "sourceUrl": "https://never-cited.org/z" },
            { "date": "2023", "text": "Bez zdroja.", "sourceUrl": "" }
        ],
        "videoUrls": ["https://youtu.be/abcdefghijk", "https://youtu.be/abcdefghijk", " "]
    });

    let draft = parse_article(&answer.to_string(), &sources).expect("article");

    assert_eq!(draft.sections.len(), 1);
    assert_eq!(draft.sections[0].heading, "O mieste");
    let cited: Vec<Option<usize>> = draft.news.iter().map(|n| n.source).collect();
    assert_eq!(cited, [Some(2), None, None]);
    assert_eq!(draft.video_urls, ["https://youtu.be/abcdefghijk"]);
    let empty = json!({ "sections": [], "news": [], "videoUrls": [] });
    assert_eq!(
        parse_article(&empty.to_string(), &sources),
        Err(StoryParseError::NoSection)
    );
}

#[test]
fn a_news_date_is_stored_as_a_slovak_reader_reads_it() {
    // Live answer on SNV, 18.12.2026: two items, two ways of writing a date.
    let answer = json!({
        "sections": [{ "heading": "O mieste", "text": "Rybárske mestečko." }],
        "news": [
            { "date": "March 1, 2026", "text": "Prístav.", "sourceUrl": "" },
            { "date": "2025-10-29", "text": "Mólo.", "sourceUrl": "" }
        ],
        "videoUrls": []
    });

    let draft = parse_article(&answer.to_string(), &[]).expect("article");

    let dates: Vec<&str> = draft.news.iter().map(|n| n.date.as_str()).collect();
    assert_eq!(dates, ["1. 3. 2026", "29. 10. 2025"]);
}

#[test]
fn the_sources_are_the_cited_pages_once_without_youtube() {
    let cited = vec![
        source("https://www.cmc-terrasanta.org/news/1"),
        source("https://www.youtube.com/watch?v=qnBWjCej87o"),
        source("https://youtu.be/abc"),
        source("https://www.cmc-terrasanta.org/news/1"),
        source("ftp://x.org/a"),
        source("https://touchpointisrael.com/2025/11/04/x"),
    ];

    let sources = article_sources(cited);

    let urls: Vec<&str> = sources.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://www.cmc-terrasanta.org/news/1",
            "https://touchpointisrael.com/2025/11/04/x"
        ]
    );
    assert_eq!(sources[0].site, "cmc-terrasanta.org");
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
    let article = article_messages("Kafarnaum", "Capernaum", Some("Tell Hum"), &references);
    let article_text = article[1]["content"].as_str().expect("user content");
    assert!(article_text.contains("Mt 4:13, Mk 1:21"));
    assert!(article_text.contains("Tell Hum"));
    assert!(article_text.contains("Slovak Bibles: Kafarnaum"));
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

/// The model's real answer for Matthew 4 (google/gemini-3.8-flash, 17.12.2026).
#[test]
fn a_real_scene_answer_parses_whole() {
    let known = |id: &str| match id {
        "a15257a" => Some(("Jeruzalem".to_string(), [35.23417, 31.77667])),
        "af5884f" => Some(("Nazaret".to_string(), NAZARET)),
        "af2161c" => Some(("Kafarnaum".to_string(), KAFARNAUM)),
        _ => None,
    };

    let (scene, drops) =
        parse_scene(include_str!("place_story/fixtures/scene_mat4.json"), &known).expect("scene");

    assert_eq!(drops, SceneDrops::default());
    assert_eq!(scene.areas.len(), 4);
    assert_eq!(scene.routes[0].stops.len(), 3);
    assert_eq!(scene.routes[0].stops[2].lonlat, KAFARNAUM);
    assert!(scene.focus.is_some());
}

/// The model's real article for Capernaum, with the search's citations.
#[test]
fn a_real_article_answer_parses_and_cites_its_news() {
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("place_story/fixtures/article_capernaum.json"))
            .expect("fixture");
    let cited = raw["annotations"]
        .as_array()
        .expect("annotations")
        .iter()
        .map(|a| ArticleSource {
            title: a["title"].as_str().unwrap_or_default().to_string(),
            url: a["url"].as_str().unwrap_or_default().to_string(),
            site: String::new(),
        });
    let sources = article_sources(cited);
    let mut content = raw["content"].clone();
    // The live answer predates `sourceUrl`; cite the first source as the
    // model now would.
    content["news"][0]["sourceUrl"] = json!(sources[0].url);

    let draft = parse_article(&content.to_string(), &sources).expect("article");

    assert_eq!(draft.sections.len(), 4);
    assert_eq!(draft.news[0].source, Some(1));
    assert_eq!(draft.video_urls.len(), 3);
    assert!(sources.iter().all(|s| !s.url.contains("youtube.com")));
}
