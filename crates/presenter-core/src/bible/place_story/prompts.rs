//! #1089: the instructions, messages and answer schemas of the place-story
//! calls. No Bible verse text is ever part of a message.

use crate::bible::chronology::{chapter_years, years_label};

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
phrase (\"okolo 28 po Kr.\", \"okolo 1000 pred Kr.\"; the given time of the chapter, when there is one: draw the borders of THAT time), `summary` = one or two sentences of what this \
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
    let when = chapter_years(book, chapter)
        .map(|years| format!("Time of this chapter: {}\n", years_label(years)))
        .unwrap_or_default();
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
                 {when}Tapped place: {tapped}\n\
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
                            "required": ["date", "text", "sourceUrl"],
                            "properties": {
                                "date": { "type": "string" },
                                "text": { "type": "string" },
                                "sourceUrl": { "type": "string" }
                            }
                        }
                    },
                    "videoUrls": { "type": "array", "items": { "type": "string" } }
                }
            }
        }
    })
}

/// The article's instruction: ONE call with web search and the schema
/// (#1089 finding: the site's model returns both together).
pub const ARTICLE_SYSTEM_PROMPT: &str = "You write the article of a Bible place for a Slovak reader of \
the Bible on a phone. Use web search: the model's own knowledge is welcome, and so are recent news \
(archaeology, research, discoveries). Plain Slovak with diacritics, short paragraphs. `sections`, in \
this order where there is something to say: \"O mieste\" (what and where), \"V Biblii\" (what \
happens there, with references like \"Mt 4:13\", \"1Kr 7:2\", \"Pies 5:15\" (the abbreviations of Slovak Bibles, never English ones), numbered as in the King James Version, never quoting Bible text), \"Dejiny a \
archeológia\" (excavations, finds, identification debates), \"Dnes\" (what is there now, \
visiting). `news` = dated recent news about the place found by the search, newest first: `date` = \
`YYYY-MM-DD` (`YYYY-MM` or `YYYY` when the page gives less), `sourceUrl` = the URL of the page \
that reports it. `videoUrls` = YouTube \
videos that SHOW this place (a tour, a drone flight, an excavation), at most four. Say when \
something is uncertain; never add a fact you cannot support.";

/// The article's messages. `references` = where the place is mentioned
/// (\"Mt 4:13\").
pub fn article_messages(
    name: &str,
    english: &str,
    today: Option<&str>,
    references: &[String],
) -> Vec<serde_json::Value> {
    let today = today
        .map(|t| format!("\nIdentified today with: {t}"))
        .unwrap_or_default();
    vec![
        serde_json::json!({ "role": "system", "content": ARTICLE_SYSTEM_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!(
                "Place: {english} (Slovak Bibles: {name}){today}\nMentioned in: {}",
                references.join(", ")
            ),
        }),
    ]
}
