//! What a person of the Bible is known for (#1102): one short AI text made at
//! the first opening of the person's sheet. The family tree, the years and the
//! verses come from our own table, never from the model.

use serde::{Deserialize, Serialize};

use super::{json_body, StoryParseError};

/// The stored text: one to three short paragraphs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonStory {
    pub text: String,
}

/// The answer's schema (strict).
pub fn person_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "bible_person",
            "strict": true,
            "schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["text"],
                "properties": { "text": { "type": "string" } }
            }
        }
    })
}

pub const PERSON_SYSTEM_PROMPT: &str = "You tell a Slovak reader of the Bible, on a phone, who a \
person of the Bible is. Plain Slovak with diacritics. `text` = one to three short paragraphs \
separated by an empty line, at most 90 words together: what the person did and is known for, the \
most important first. Somebody the Bible only lists in a genealogy gets one sentence. Several people \
share a name: the relatives and the references say which one is meant, write only about that one. \
The reader already sees the family tree, the years and the verses, so do not list relatives or \
years. Use the Slovak name you are given. No heading, no lists, no markup, no links. Write Bible \
references like \"Mt 4:13\", \"1Kr 7:2\", \"Pies 5:15\" (the abbreviations of Slovak Bibles, never English ones), numbered as in the King James Version, and never quote Bible text. Say \
plainly when something is uncertain; never add a fact the Bible or history does not support.";

/// Whom the text is about, from our table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonBrief {
    pub name: String,
    pub english: String,
    /// "father: Jesse", "child: Solomon", ….
    pub relatives: Vec<String>,
    /// "1 Samuel 16:13".
    pub references: Vec<String>,
}

pub fn person_messages(brief: &PersonBrief) -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({ "role": "system", "content": PERSON_SYSTEM_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!(
                "Person: {} (Slovak Bibles: {})\nRelatives: {}\nNamed in: {}",
                brief.english,
                brief.name,
                if brief.relatives.is_empty() { "unknown".to_string() } else { brief.relatives.join(", ") },
                brief.references.join(", ")
            ),
        }),
    ]
}

#[derive(Debug, Deserialize)]
struct RawPerson {
    #[serde(default)]
    text: String,
}

pub fn parse_person(text: &str) -> Result<PersonStory, StoryParseError> {
    let raw: RawPerson = serde_json::from_str(json_body(text))
        .map_err(|err| StoryParseError::NotJson(err.to_string()))?;
    let told = raw.text.trim();
    if told.is_empty() {
        return Err(StoryParseError::NoSection);
    }
    Ok(PersonStory {
        text: told.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bible::place_story::StoryKey;

    #[test]
    fn a_persons_key_round_trips() {
        let key = StoryKey::Person {
            person_id: "david-rut-4-17".to_string(),
        };
        assert_eq!(key.as_text(), "person:david-rut-4-17");
        assert_eq!(StoryKey::parse("person:david-rut-4-17"), Some(key));
        assert_eq!(StoryKey::parse("person:"), None);
        assert_eq!(StoryKey::parse("person:a/b"), None);
    }

    #[test]
    fn the_prompt_tells_namesakes_apart_by_relatives_and_references() {
        let messages = person_messages(&PersonBrief {
            name: "Jóaš".to_string(),
            english: "Joash".to_string(),
            relatives: vec!["father: Ahaziah".to_string()],
            references: vec!["2 Kings 11:2".to_string()],
        });
        let asked = messages[1]["content"].as_str().expect("text");
        assert!(asked.contains("father: Ahaziah") && asked.contains("2 Kings 11:2"));
    }

    #[test]
    fn an_empty_answer_is_no_story() {
        assert_eq!(
            parse_person("```json\n{\"text\":\" Pastier a kráľ. \"}\n```"),
            Ok(PersonStory {
                text: "Pastier a kráľ.".to_string()
            })
        );
        assert_eq!(parse_person("{}"), Err(StoryParseError::NoSection));
        assert!(matches!(
            parse_person("nic"),
            Err(StoryParseError::NotJson(_))
        ));
    }
}
