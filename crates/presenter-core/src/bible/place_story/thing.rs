//! The article of a thing (#1129): cedar, bronze, a lion. The same article as a
//! place's, without news and with the photos the model asks Wikimedia Commons
//! for. Its words, kind and verses come from our own table.

use serde::Deserialize;

use super::{json_body, parse_article, tidy, ArticleDraft, StoryParseError};
use crate::bible::things::ThingKind;

/// At most this many searches for photos are kept.
const MAX_SEARCHES: usize = 5;
/// A longer search finds nothing: Commons wants every word of it.
const MAX_SEARCH_WORDS: usize = 5;

/// A checked answer before the media are gathered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThingDraft {
    pub article: ArticleDraft,
    /// What to look for on Wikimedia Commons, the thing itself first.
    pub photo_searches: Vec<String>,
}

/// The answer's schema (strict).
#[must_use]
pub fn thing_schema() -> serde_json::Value {
    let strings = serde_json::json!({ "type": "array", "items": { "type": "string" } });
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "bible_thing_article",
            "strict": true,
            "schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["sections", "videoUrls", "photoSearches"],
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
                    "videoUrls": strings.clone(),
                    "photoSearches": strings
                }
            }
        }
    })
}

pub const THING_SYSTEM_PROMPT: &str = "You write a short article about a thing the Bible names (a \
plant, a metal, a precious stone, a fabric, a scent, an animal) for a Slovak reader of the Bible on a \
phone. Use web search and your own knowledge. Plain Slovak with diacritics, short paragraphs separated \
by an empty line, concrete facts (sizes, temperatures, places, years) rather than praise. `sections`: \
the ones you are given, with these headings and in this order; leave one out when there is nothing true \
to say. In \"V Biblii\" say what the thing is used for and stands for there, with references like \"Mt 4:13\", \"1Kr 7:2\", \"Pies 5:15\" (the abbreviations of Slovak Bibles, never English ones), numbered as in the King James Version, and never quote Bible text. Say plainly where it is \
uncertain which species, stone or material the Hebrew or Greek word means. `videoUrls` = at most four \
YouTube videos found by the search that SHOW the thing itself, how it is made or worked, or how it was \
used in antiquity. `photoSearches` = four or five searches for photos on Wikimedia Commons, each two to \
four plain English words that a photo's own title or description would contain (\"Cedrus libani\", \
\"bronze casting mould\"): first the thing itself, then ancient objects or buildings made of it or \
pictures of it from antiquity, then how it is made, worked or used. Never add a fact you cannot support.";

/// The headings asked for.
fn sections(kind: ThingKind) -> &'static str {
    match kind {
        ThingKind::Plant => {
            "\"Čo je to za rastlinu\" (how it looks, how big and old it grows, where it grew and \
             grows now), \"V Biblii\", \"Na čo sa používala\" (wood, buildings, ships, food, medicine: \
             what was made of it, with known examples), \"Dnes\""
        }
        ThingKind::Metal => {
            "\"Čo je to za kov\" (what it consists of, its properties), \"Ako sa vyrábal vtedy\" (ore, \
             furnace, temperature, casting, where), \"Ako sa vyrába dnes\", \"Na čo sa používal a \
             používa\", \"V Biblii\""
        }
        ThingKind::Gem | ThingKind::Material => {
            "\"Čo to je\" (what it consists of, colour, hardness, how it forms), \"Odkiaľ sa dovážal a \
             ako sa spracúval\", \"V Biblii\", \"Dnes\""
        }
        ThingKind::Fabric => {
            "\"Čo to je\", \"Ako sa vyrábala vtedy\" (raw material, spinning, weaving, dyeing, price), \
             \"Kto ju nosil a na čo slúžila\", \"V Biblii\", \"Dnes\""
        }
        ThingKind::Scent => {
            "\"Čo to je\" (the plant or source, how it smells), \"Odkiaľ sa dovážala a ako sa \
             získavala\", \"Na čo slúžila\", \"V Biblii\", \"Dnes\""
        }
        ThingKind::Animal => {
            "\"Čo je to za zviera\" (looks, size, how it lives), \"V krajine Biblie\" (where it lived \
             then, whether it still does), \"Ako s ním ľudia žili\", \"V Biblii\""
        }
    }
}

/// `also` = other Slovak words for it, `references` = where it is named.
#[must_use]
pub fn thing_messages(
    (name, english): (&str, &str),
    kind: ThingKind,
    also: &[String],
    references: &[String],
) -> Vec<serde_json::Value> {
    let also = if also.is_empty() {
        String::new()
    } else {
        format!(", also: {}", also.join(", "))
    };
    vec![
        serde_json::json!({ "role": "system", "content": THING_SYSTEM_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!(
                "Thing: {english} (Slovak Bibles: {name}{also})\nSections: {}\nNamed in: {}",
                sections(kind),
                references.join(", ")
            ),
        }),
    ]
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSearches {
    #[serde(default)]
    photo_searches: Vec<String>,
}

/// # Errors
/// The answer is not the expected JSON or tells nothing.
pub fn parse_thing(text: &str) -> Result<ThingDraft, StoryParseError> {
    let article = parse_article(text, &[])?;
    let raw: RawSearches = serde_json::from_str(json_body(text))
        .map_err(|err| StoryParseError::NotJson(err.to_string()))?;
    let mut photo_searches: Vec<String> = Vec::new();
    for search in raw.photo_searches {
        // Words only: `:` and quotes are Commons' own search syntax.
        let plain = search.replace(|c: char| !c.is_alphanumeric() && c != '-', " ");
        let words = tidy(&plain);
        let fits = (1..=MAX_SEARCH_WORDS).contains(&words.split(' ').count()) && !words.is_empty();
        if fits && !photo_searches.contains(&words) && photo_searches.len() < MAX_SEARCHES {
            photo_searches.push(words);
        }
    }
    Ok(ThingDraft {
        article,
        photo_searches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bible::place_story::StoryKey;

    #[test]
    fn a_things_key_round_trips() {
        let key = StoryKey::Thing {
            thing_id: "date-palm".to_string(),
        };
        assert_eq!(key.as_text(), "thing:date-palm");
        assert_eq!(
            (StoryKey::parse("thing:date-palm"), key.kind()),
            (Some(key.clone()), "thing")
        );
        assert_eq!(StoryKey::parse("thing:"), None);
        assert_eq!(StoryKey::parse("thing:a/b"), None);
    }

    #[test]
    fn a_metal_is_asked_how_it_was_made_then_and_now() {
        let also = ["meď".to_string()];
        let at = ["1 Kings 7:14".to_string()];
        let messages = thing_messages(("Bronz", "bronze"), ThingKind::Metal, &also, &at);
        let asked = messages[1]["content"].as_str().expect("text");
        for part in [
            "bronze (Slovak Bibles: Bronz, also: meď)",
            "Ako sa vyrábal vtedy",
            "1 Kings 7:14",
        ] {
            assert!(asked.contains(part), "{part}: {asked}");
        }
        assert!(!asked.contains("Čo je to za zviera"));
    }

    #[test]
    fn the_answer_is_checked() {
        let answer = r#"{"sections":[{"heading":"Čo to je","text":"Strom."}],
            "videoUrls":["https://youtu.be/abcdefghijk"],
            "photoSearches":["Cedrus libani","incategory:\"Cedar\" wood","Cedrus libani","",
                             "a b c d e f"]}"#;
        let draft = parse_thing(answer).expect("an article");
        assert_eq!(draft.article.sections.len(), 1);
        assert!(draft.article.news.is_empty());
        assert_eq!(
            draft.photo_searches,
            ["Cedrus libani", "incategory Cedar wood"]
        );
        assert_eq!(parse_thing("{}"), Err(StoryParseError::NoSection));
    }
}
