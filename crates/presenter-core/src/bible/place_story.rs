//! #1089: what the study reader's place sheet tells about a place, made by
//! the AI at the first tap and stored: the era SCENE of a chapter (the
//! period, the kingdoms and peoples around as areas, the routes through our
//! places, extra points) and the ARTICLE of a place (sections, dated news,
//! sources, videos, photos).
//!
//! Everything here is pure: the prompts, the answer schemas and the checks a
//! model's answer passes before it is stored. A check DROPS what it cannot
//! trust (a self-crossing border, a vertex in the Atlantic, a route stop we do
//! not know) and counts it; it never "fixes" a shape. No Bible verse text is
//! ever part of a prompt: references and our own place table only.

use serde::{Deserialize, Serialize};

mod article;
mod caption;
mod caption_texts;
mod news_date;
mod person;
mod photo_choice;
mod prompts;
mod question;
mod thing;

pub use article::*;
pub use caption::{photo_caption, translatable};
pub use caption_texts::*;
pub use news_date::*;
pub use person::*;
pub use photo_choice::*;
pub use prompts::*;
pub use question::*;
pub use thing::*;

/// Bumped whenever a prompt or a schema changes; stored with each result.
pub const PROMPT_VERSION: u32 = 3;

/// The plausible region of a Bible map: longitude 5…65, latitude 15…50.
pub const LON_RANGE: (f64, f64) = (5.0, 65.0);
pub const LAT_RANGE: (f64, f64) = (15.0, 50.0);
/// A border ring has at most this many vertices.
pub const MAX_RING: usize = 60;

/// Where a stored story belongs: a place's article, or a chapter's scene
/// (KJV numbering, so every translation opens the same scene).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StoryKey {
    Article {
        place_id: String,
    },
    Scene {
        book: String,
        chapter: u16,
    },
    /// What a person of the Bible is known for (#1102).
    Person {
        person_id: String,
    },
    /// The article of a plant, a metal, an animal … (#1129).
    Thing {
        thing_id: String,
    },
}

/// An id of our people's and things' tables (`david-rut-4-17`, `date-palm`).
fn table_id(id: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (!id.is_empty() && id.chars().all(plain)).then(|| id.to_string())
}

impl StoryKey {
    /// `article:a0a52ec` / `scene:JOL.3` / `person:david-rut-4-17` (the
    /// stored key).
    pub fn as_text(&self) -> String {
        match self {
            Self::Article { place_id } => format!("article:{place_id}"),
            Self::Scene { book, chapter } => format!("scene:{book}.{chapter}"),
            Self::Person { person_id } => format!("person:{person_id}"),
            Self::Thing { thing_id } => format!("thing:{thing_id}"),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        if let Some(place_id) = text.strip_prefix("article:") {
            let ok = !place_id.is_empty() && place_id.chars().all(|c| c.is_ascii_alphanumeric());
            return ok.then(|| Self::Article {
                place_id: place_id.to_string(),
            });
        }
        if let Some(person_id) = text.strip_prefix("person:") {
            return table_id(person_id).map(|person_id| Self::Person { person_id });
        }
        if let Some(thing_id) = text.strip_prefix("thing:") {
            return table_id(thing_id).map(|thing_id| Self::Thing { thing_id });
        }
        let (book, chapter) = text.strip_prefix("scene:")?.split_once('.')?;
        let ok = !book.is_empty() && book.chars().all(|c| c.is_ascii_alphanumeric());
        let chapter = chapter.parse::<u16>().ok().filter(|n| *n > 0)?;
        ok.then(|| Self::Scene {
            book: book.to_string(),
            chapter,
        })
    }

    /// `article` / `scene` / `person` / `thing`, for logs.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Article { .. } => "article",
            Self::Scene { .. } => "scene",
            Self::Person { .. } => "person",
            Self::Thing { .. } => "thing",
        }
    }
}

/// The state of a story's LATEST attempt (a stored body may be older).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoryStatus {
    Running,
    Ready,
    Failed,
}

impl StoryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "running" => Some(Self::Running),
            "ready" => Some(Self::Ready),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Why a model's answer is not stored.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StoryParseError {
    #[error("the answer is not the expected JSON: {0}")]
    NotJson(String),
    #[error("the scene has no era")]
    NoEra,
    #[error("the article has no section")]
    NoSection,
}

// ---------------------------------------------------------------- scene ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceScene {
    pub era: SceneEra,
    pub areas: Vec<SceneArea>,
    pub routes: Vec<SceneRoute>,
    pub points: Vec<ScenePoint>,
    /// `[west, south, east, north]`.
    #[serde(default)]
    pub focus: Option<[f64; 4]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneEra {
    pub title: String,
    pub years: String,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AreaKind {
    Kingdom,
    Empire,
    Province,
    People,
    Region,
    Tribe,
}

/// The fixed palette an area is drawn in (the sheet owns the hexes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AreaColour {
    Rust,
    Violet,
    Teal,
    Crimson,
    Slate,
    Olive,
    Ochre,
    Indigo,
}

impl AreaColour {
    pub const ALL: [Self; 8] = [
        Self::Rust,
        Self::Violet,
        Self::Teal,
        Self::Crimson,
        Self::Slate,
        Self::Olive,
        Self::Ochre,
        Self::Indigo,
    ];

    fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|colour| colour.name() == text.trim().to_ascii_lowercase())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Violet => "violet",
            Self::Teal => "teal",
            Self::Crimson => "crimson",
            Self::Slate => "slate",
            Self::Olive => "olive",
            Self::Ochre => "ochre",
            Self::Indigo => "indigo",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneArea {
    pub name: String,
    pub kind: AreaKind,
    #[serde(default)]
    pub ruler: Option<String>,
    /// `[lon, lat]` vertices, the ring NOT closed (the first is not repeated).
    pub ring: Vec<[f64; 2]>,
    pub colour: AreaColour,
    /// Where the name is written: the ring's centroid.
    pub label: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneRoute {
    pub name: String,
    #[serde(default)]
    pub who: Option<String>,
    pub stops: Vec<RouteStop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteStop {
    /// A place of our table (its coordinates are ours, not the model's).
    #[serde(default)]
    pub place_id: Option<String>,
    pub name: String,
    pub lonlat: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenePoint {
    pub name: String,
    pub lonlat: [f64; 2],
    #[serde(default)]
    pub note: Option<String>,
}

/// What a scene check dropped, for the log line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SceneDrops {
    pub areas: u32,
    pub stops: u32,
    pub points: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawScene {
    #[serde(default)]
    era: Option<RawEra>,
    #[serde(default)]
    areas: Vec<RawArea>,
    #[serde(default)]
    routes: Vec<RawRoute>,
    #[serde(default)]
    points: Vec<RawPoint>,
    #[serde(default)]
    focus: Vec<f64>,
}

#[derive(Debug, Deserialize)]
struct RawEra {
    #[serde(default)]
    title: String,
    #[serde(default)]
    years: String,
    #[serde(default)]
    summary: String,
}

#[derive(Debug, Deserialize)]
struct RawArea {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    ruler: String,
    #[serde(default)]
    colour: String,
    #[serde(default)]
    ring: Vec<Vec<f64>>,
}

#[derive(Debug, Deserialize)]
struct RawRoute {
    #[serde(default)]
    name: String,
    #[serde(default)]
    who: String,
    #[serde(default)]
    stops: Vec<RawStop>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStop {
    #[serde(default)]
    place_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    lon: Option<f64>,
    #[serde(default)]
    lat: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct RawPoint {
    #[serde(default)]
    name: String,
    #[serde(default)]
    lon: Option<f64>,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    note: String,
}

/// The JSON object inside a model's reply (fences and prose around it go).
pub(super) fn json_body(text: &str) -> &str {
    let text = text.trim();
    match (text.find('{'), text.rfind('}')) {
        (Some(start), Some(end)) if end > start => &text[start..=end],
        _ => text,
    }
}

pub(super) fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn optional(text: &str) -> Option<String> {
    Some(tidy(text)).filter(|text| !text.is_empty())
}

/// Inside the plausible region, finite.
pub fn in_region([lon, lat]: [f64; 2]) -> bool {
    lon.is_finite()
        && lat.is_finite()
        && (LON_RANGE.0..=LON_RANGE.1).contains(&lon)
        && (LAT_RANGE.0..=LAT_RANGE.1).contains(&lat)
}

/// `known(place_id)` = that place's Slovak name and coordinates in our table.
pub type KnownPlace<'a> = &'a dyn Fn(&str) -> Option<(String, [f64; 2])>;

/// Check a model's scene.
pub fn parse_scene(
    text: &str,
    known: KnownPlace<'_>,
) -> Result<(PlaceScene, SceneDrops), StoryParseError> {
    let raw: RawScene = serde_json::from_str(json_body(text))
        .map_err(|err| StoryParseError::NotJson(err.to_string()))?;
    let era = raw.era.ok_or(StoryParseError::NoEra)?;
    let era = SceneEra {
        title: tidy(&era.title),
        years: tidy(&era.years),
        summary: tidy(&era.summary),
    };
    if era.title.is_empty() {
        return Err(StoryParseError::NoEra);
    }
    let mut drops = SceneDrops::default();
    let mut areas = Vec::new();
    for (at, area) in raw.areas.into_iter().enumerate() {
        match check_area(area, at) {
            Some(area) => areas.push(area),
            None => drops.areas += 1,
        }
    }
    let mut routes = Vec::new();
    for route in raw.routes {
        let mut stops = Vec::new();
        for stop in route.stops {
            match check_stop(stop, known) {
                Some(stop) => stops.push(stop),
                None => drops.stops += 1,
            }
        }
        let name = tidy(&route.name);
        if stops.len() >= 2 && !name.is_empty() {
            routes.push(SceneRoute {
                name,
                who: optional(&route.who),
                stops,
            });
        }
    }
    let mut points = Vec::new();
    for point in raw.points {
        let name = tidy(&point.name);
        match (point.lon, point.lat) {
            (Some(lon), Some(lat)) if !name.is_empty() && in_region([lon, lat]) => {
                points.push(ScenePoint {
                    name,
                    lonlat: [lon, lat],
                    note: optional(&point.note),
                })
            }
            _ => drops.points += 1,
        }
    }
    let scene = PlaceScene {
        era,
        areas,
        routes,
        points,
        focus: check_focus(&raw.focus),
    };
    Ok((scene, drops))
}

fn check_area(area: RawArea, at: usize) -> Option<SceneArea> {
    let name = tidy(&area.name);
    if name.is_empty() {
        return None;
    }
    let mut ring: Vec<[f64; 2]> = area
        .ring
        .iter()
        .map(|vertex| match vertex.as_slice() {
            [lon, lat] => Some([*lon, *lat]),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    ring.dedup();
    if ring.len() < 3 || ring.len() > MAX_RING || !ring.iter().all(|v| in_region(*v)) {
        return None;
    }
    if !is_simple(&ring) {
        return None;
    }
    let kind = match area.kind.trim().to_ascii_lowercase().as_str() {
        "kingdom" => AreaKind::Kingdom,
        "empire" => AreaKind::Empire,
        "province" => AreaKind::Province,
        "people" => AreaKind::People,
        "tribe" => AreaKind::Tribe,
        _ => AreaKind::Region,
    };
    let colour =
        AreaColour::parse(&area.colour).unwrap_or(AreaColour::ALL[at % AreaColour::ALL.len()]);
    Some(SceneArea {
        label: centroid(&ring),
        name,
        kind,
        ruler: optional(&area.ruler),
        ring,
        colour,
    })
}

fn check_stop(stop: RawStop, known: KnownPlace<'_>) -> Option<RouteStop> {
    let id = stop.place_id.trim();
    if !id.is_empty() {
        let (name, lonlat) = known(id)?;
        return Some(RouteStop {
            place_id: Some(id.to_string()),
            name,
            lonlat,
        });
    }
    let name = tidy(&stop.name);
    let lonlat = [stop.lon?, stop.lat?];
    (!name.is_empty() && in_region(lonlat)).then_some(RouteStop {
        place_id: None,
        name,
        lonlat,
    })
}

fn check_focus(focus: &[f64]) -> Option<[f64; 4]> {
    match focus {
        [west, south, east, north]
            if in_region([*west, *south])
                && in_region([*east, *north])
                && west < east
                && south < north =>
        {
            Some([*west, *south, *east, *north])
        }
        _ => None,
    }
}

/// The ring's edges cross only where neighbours meet.
fn is_simple(ring: &[[f64; 2]]) -> bool {
    let n = ring.len();
    let edge = |i: usize| (ring[i], ring[(i + 1) % n]);
    for i in 0..n {
        for j in (i + 1)..n {
            let neighbours = j == i + 1 || (i == 0 && j == n - 1);
            if neighbours {
                continue;
            }
            let (a, b) = edge(i);
            let (c, d) = edge(j);
            if segments_touch(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    p[0] >= a[0].min(b[0])
        && p[0] <= a[0].max(b[0])
        && p[1] >= a[1].min(b[1])
        && p[1] <= a[1].max(b[1])
}

fn segments_touch(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if (o1 > 0.0) != (o2 > 0.0)
        && (o3 > 0.0) != (o4 > 0.0)
        && o1 != 0.0
        && o2 != 0.0
        && o3 != 0.0
        && o4 != 0.0
    {
        return true;
    }
    (o1 == 0.0 && on_segment(a, b, c))
        || (o2 == 0.0 && on_segment(a, b, d))
        || (o3 == 0.0 && on_segment(c, d, a))
        || (o4 == 0.0 && on_segment(c, d, b))
}

/// The area-weighted centroid; the vertices' mean for a degenerate ring.
pub fn centroid(ring: &[[f64; 2]]) -> [f64; 2] {
    let n = ring.len();
    let (mut area, mut x, mut y) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let [x0, y0] = ring[i];
        let [x1, y1] = ring[(i + 1) % n];
        let cross = x0 * y1 - x1 * y0;
        area += cross;
        x += (x0 + x1) * cross;
        y += (y0 + y1) * cross;
    }
    if area.abs() < 1e-12 {
        let count = n.max(1) as f64;
        return [
            ring.iter().map(|v| v[0]).sum::<f64>() / count,
            ring.iter().map(|v| v[1]).sum::<f64>() / count,
        ];
    }
    [x / (3.0 * area), y / (3.0 * area)]
}
