//! #1089: the instructions, messages and answer schemas of the place-story
//! calls. No Bible verse text is ever part of a message.

use super::ArticleSource;

/// The scene's answer schema (strict: every field present, an empty string
/// or `0` when it does not apply).
pub fn scene_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "bible_era_scene",
            "strict": true,
            "schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["era", "areas", "routes", "points", "focus"],
                "properties": {
                    "era": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["title", "years", "summary"],
                        "properties": {
                            "title": { "type": "string" },
                            "years": { "type": "string" },
                            "summary": { "type": "string" }
                        }
                    },
                    "areas": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["name", "kind", "ruler", "colour", "ring"],
                            "properties": {
                                "name": { "type": "string" },
                                "kind": { "type": "string", "enum": ["kingdom", "empire", "province", "people", "region", "tribe"] },
                                "ruler": { "type": "string" },
                                "colour": { "type": "string", "enum": ["rust", "violet", "teal", "crimson", "slate", "olive", "ochre", "indigo"] },
                                "ring": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } }
                            }
                        }
                    },
                    "routes": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["name", "who", "stops"],
                            "properties": {
                                "name": { "type": "string" },
                                "who": { "type": "string" },
                                "stops": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "additionalProperties": false,
                                        "required": ["placeId", "name", "lon", "lat"],
                                        "properties": {
                                            "placeId": { "type": "string" },
                                            "name": { "type": "string" },
                                            "lon": { "type": "number" },
                                            "lat": { "type": "number" }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    "points": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["name", "lon", "lat", "note"],
                            "properties": {
                                "name": { "type": "string" },
                                "lon": { "type": "number" },
                                "lat": { "type": "number" },
                                "note": { "type": "string" }
                            }
                        }
                    },
                    "focus": { "type": "array", "items": { "type": "number" } }
                }
            }
        }
    })
}

/// The scene's instruction.
pub const SCENE_SYSTEM_PROMPT: &str = "You draw the historical map a printed study Bible would print \
next to a chapter, for a Slovak reader on a phone. You get the book and chapter (a reference only), \
the places of that chapter and of its neighbours with their ids and coordinates, and the place the \
reader tapped. Answer in Slovak (with diacritics) except ids. \
`era`: `title` = the period in a few words (\"Ježišova služba v Galilei\"), `years` = when, as a Slovak \
phrase (\"okolo 28 po Kr.\", \"okolo 1000 pred Kr.\"), `summary` = one or two sentences of what this \
map shows for this chapter. \
`areas`: the kingdoms, empires, Roman provinces, peoples or tribal territories that matter for this \
chapter at that time, each a simple polygon `ring` of [longitude, latitude] pairs (8–40 points, \
not self-crossing, following coasts and rivers where the border did), `ruler` = who ruled it then \
(\"\" if unknown), a distinct `colour` per political unit (one ruler's two territories may share). \
Borders were approximate: draw the generally accepted extent, never invent precision. \
`routes`: a journey that belongs to THIS chapter (a march, a flight, a missionary journey), its \
`stops` in order — use `placeId` from the given places whenever the stop is one of them (then \
`name` \"\" and lon/lat 0); otherwise `placeId` \"\" with `name`, `lon`, `lat`. No route if the \
chapter has none. `points`: a few other places that orient the reader at that time (a capital, a \
sea, a mountain), Slovak names as Slovak Bibles write them. `focus` = [west, south, east, north] \
framing what matters. Never quote Bible text.";

/// The scene's messages. `places` = (id, Slovak name, [lon, lat]).
pub fn scene_messages(
    book_name: &str,
    book: &str,
    chapter: u16,
    places: &[(String, String, [f64; 2])],
    tapped: &str,
) -> Vec<serde_json::Value> {
    let listed: Vec<String> = places
        .iter()
        .map(|(id, name, [lon, lat])| format!("{id} | {name} | {lon:.4}, {lat:.4}"))
        .collect();
    vec![
        serde_json::json!({ "role": "system", "content": SCENE_SYSTEM_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!(
                "Chapter: {book_name} {chapter} ({book}.{chapter}, KJV numbering)\n\
                 Tapped place: {tapped}\n\
                 Places (id | Slovak name | lon, lat):\n{}",
                listed.join("\n")
            ),
        }),
    ]
}

/// The article's answer schema (strict).
pub fn article_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "bible_place_article",
            "strict": true,
            "schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["sections", "news", "videoUrls"],
                "properties": {
                    "sections": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["heading", "text"],
                            "properties": {
                                "heading": { "type": "string" },
                                "text": { "type": "string" }
                            }
                        }
                    },
                    "news": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["date", "text", "source"],
                            "properties": {
                                "date": { "type": "string" },
                                "text": { "type": "string" },
                                "source": { "type": "integer" }
                            }
                        }
                    },
                    "videoUrls": { "type": "array", "items": { "type": "string" } }
                }
            }
        }
    })
}

/// The search step's instruction: gather, with the web, what a Bible reader
/// wants to know about the place.
pub const ARTICLE_SEARCH_PROMPT: &str =
    "You research a Bible place for a Slovak reader of the Bible \
on a phone. Use web search. Gather: what the place is and where; what happens there in the Bible \
(with references, never quoting Bible text); its history and archaeology (excavations, notable \
finds, identification debates); what is there today (a site, a town, visiting); recent news about \
it (archaeology, research, discoveries — each with its date); and YouTube videos that SHOW this \
place (a tour, a drone flight, an excavation), with their URLs. Write your findings in English, \
precise and sourced; say when something is uncertain.";

/// The structure step's instruction: turn the findings into the Slovak
/// article schema.
pub const ARTICLE_STRUCTURE_PROMPT: &str = "You write the article of a Bible place for a Slovak \
reader on a phone, from the research notes given (numbered sources [n]). Plain Slovak with \
diacritics, short paragraphs. `sections`, in this order where there is something to say: \
\"O mieste\" (what and where), \"V Biblii\" (what happens there, with references like \"Mt 4:13\", \
never quoting Bible text), \"Dejiny a archeológia\", \"Dnes\". `news` = dated recent news from the \
notes, newest first, `date` as written in the source (\"2025\", \"marec 2026\"), `source` = the \
note's source number (0 if none). `videoUrls` = the YouTube URLs from the notes that show this \
place. Never add a fact the notes do not support.";

/// The search step's messages. `references` = where the place is mentioned
/// (\"Mt 4:13\").
pub fn article_search_messages(
    name: &str,
    english: &str,
    today: Option<&str>,
    references: &[String],
) -> Vec<serde_json::Value> {
    let today = today
        .map(|t| format!("\nIdentified today with: {t}"))
        .unwrap_or_default();
    vec![
        serde_json::json!({ "role": "system", "content": ARTICLE_SEARCH_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!(
                "Place: {english} (Slovak Bibles: {name}){today}\nMentioned in: {}",
                references.join(", ")
            ),
        }),
    ]
}

/// The structure step's messages: the place and the research notes, the
/// sources numbered as the article will cite them.
pub fn article_structure_messages(
    name: &str,
    found: &str,
    sources: &[ArticleSource],
) -> Vec<serde_json::Value> {
    let listed: Vec<String> = sources
        .iter()
        .enumerate()
        .map(|(at, source)| format!("[{}] {} — {}", at + 1, source.title, source.url))
        .collect();
    vec![
        serde_json::json!({ "role": "system", "content": ARTICLE_STRUCTURE_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!(
                "Place: {name}\n\nResearch notes:\n{found}\n\nSources:\n{}",
                listed.join("\n")
            ),
        }),
    ]
}
