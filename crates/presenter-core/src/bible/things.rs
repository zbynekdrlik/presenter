//! The things a reader can tap (#1129): plants, metals, precious stones,
//! fabrics, scents and animals. The generated table `data/things/things.json`
//! (`scripts/dev/gen_study_things.py`) holds whole words, so a word of the text
//! is one thing or none; a word that mostly means something else ("vlny" are
//! waves) is marked in the thing's own verses only.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::places::{parse_place_verse, words, PlaceLanguage, PlaceVerse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThingKind {
    Plant,
    Metal,
    Gem,
    Material,
    Fabric,
    Scent,
    Animal,
}

impl ThingKind {
    /// What the sheet calls it.
    #[must_use]
    pub fn slovak(self) -> &'static str {
        match self {
            Self::Plant => "rastlina",
            Self::Metal => "kov",
            Self::Gem => "drahý kameň",
            Self::Material => "vzácny materiál",
            Self::Fabric => "látka a farba",
            Self::Scent => "vôňa a živica",
            Self::Animal => "zviera",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThingRecord {
    pub id: String,
    pub name: String,
    pub english: String,
    pub kind: ThingKind,
    /// Other words of the Slovak Bibles for it (bronze: "meď").
    #[serde(default)]
    pub also: Vec<String>,
    #[serde(default)]
    sk: Vec<String>,
    #[serde(default)]
    en: Vec<String>,
    /// Marked in `verses` only.
    #[serde(default)]
    sk_only: Vec<String>,
    #[serde(default)]
    en_only: Vec<String>,
    /// `1KI.7.2`, KJV numbering.
    verses: Vec<String>,
}

impl ThingRecord {
    #[must_use]
    pub fn verses(&self) -> Vec<PlaceVerse> {
        let verses = self.verses.iter();
        verses.filter_map(|raw| parse_place_verse(raw)).collect()
    }
}

/// A thing named in a verse: the word as the text spells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThingMention {
    pub id: String,
    pub word: String,
}

#[derive(Debug, Deserialize)]
struct Table {
    things: Vec<ThingRecord>,
}

/// Where a word may be marked.
#[derive(Debug, Clone, Copy)]
struct Meaning {
    thing: usize,
    in_its_verses: bool,
}

#[derive(Debug, Default)]
pub struct ThingIndex {
    things: Vec<ThingRecord>,
    by_id: HashMap<String, usize>,
    slovak: HashMap<String, Meaning>,
    english: HashMap<String, Meaning>,
    /// The verses of the things with a word marked only there.
    verses: HashSet<(usize, String)>,
}

impl ThingIndex {
    /// # Errors
    /// The JSON is not the generated table.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let table: Table = serde_json::from_str(json)?;
        let mut index = Self::default();
        for (at, thing) in table.things.into_iter().enumerate() {
            for (held, anywhere, only) in [
                (&mut index.slovak, &thing.sk, &thing.sk_only),
                (&mut index.english, &thing.en, &thing.en_only),
            ] {
                let words = (anywhere.iter().map(|word| (word, false)))
                    .chain(only.iter().map(|word| (word, true)));
                held.extend(words.map(|(word, in_its_verses)| {
                    let meaning = Meaning {
                        thing: at,
                        in_its_verses,
                    };
                    (word.clone(), meaning)
                }));
            }
            if !(thing.sk_only.is_empty() && thing.en_only.is_empty()) {
                let verses = thing.verses.iter().map(|verse| (at, verse.clone()));
                index.verses.extend(verses);
            }
            index.by_id.insert(thing.id.clone(), at);
            index.things.push(thing);
        }
        Ok(index)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.things.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.things.is_empty()
    }

    #[must_use]
    pub fn thing(&self, id: &str) -> Option<&ThingRecord> {
        self.by_id.get(id).map(|&at| &self.things[at])
    }

    /// The things `text` names, each word once. `(book, chapter, verse)` in
    /// KJV numbering.
    #[must_use]
    pub fn mentions(
        &self,
        language: PlaceLanguage,
        (book, chapter, verse): (&str, u16, u16),
        text: &str,
    ) -> Vec<ThingMention> {
        let known = match language {
            PlaceLanguage::Slovak => &self.slovak,
            PlaceLanguage::English => &self.english,
        };
        let here = format!("{book}.{chapter}.{verse}");
        let mut found: Vec<ThingMention> = Vec::new();
        for word in words(text) {
            let Some(meaning) = known.get(&word.to_lowercase()) else {
                continue;
            };
            if meaning.in_its_verses && !self.verses.contains(&(meaning.thing, here.clone())) {
                continue;
            }
            if !found.iter().any(|held| held.word == word) && !is_name(text, word) {
                found.push(ThingMention {
                    id: self.things[meaning.thing].id.clone(),
                    word: word.to_string(),
                });
            }
        }
        found
    }
}

/// A capital inside a sentence: a name (the island Cyprus).
/// `word` is a slice of `text`.
fn is_name(text: &str, word: &str) -> bool {
    let start = word.as_ptr() as usize - text.as_ptr() as usize;
    let before = text[..start].trim_end().chars().next_back();
    word.starts_with(char::is_uppercase)
        && before.is_some_and(|c| c.is_alphanumeric() || matches!(c, ',' | '-' | '(' | ';'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> ThingIndex {
        let json = include_str!("../../../../data/things/things.json");
        ThingIndex::parse(json).expect("data/things/things.json parses")
    }

    fn found(at: (&str, u16, u16), text: &str) -> Vec<(String, String)> {
        let mentions = index().mentions(PlaceLanguage::Slovak, at, text);
        mentions.into_iter().map(|m| (m.id, m.word)).collect()
    }

    fn pair(id: &str, word: &str) -> (String, String) {
        (id.to_string(), word.to_string())
    }

    /// The owner's chapter (25.12.2026).
    #[test]
    fn the_cedar_and_the_bronze_of_solomons_house_are_found() {
        assert_eq!(
            found(("1KI", 7, 2), "na cédrových stĺpoch a cédrové trámy"),
            [pair("cedar", "cédrových"), pair("cedar", "cédrové")]
        );
        assert_eq!(
            found(("1KI", 7, 14), "pracoval s bronzom, z medi"),
            [pair("bronze", "bronzom"), pair("bronze", "medi")]
        );
        assert_eq!(
            found(("1KI", 7, 29), "levy, býky; Cherubi"),
            [pair("lion", "levy"), pair("cattle", "býky")]
        );
        let kjv = index().mentions(
            PlaceLanguage::English,
            ("1KI", 7, 14),
            "cunning to work all works in brass",
        );
        assert_eq!(kjv[0].id, "bronze");
    }

    #[test]
    fn a_word_with_another_meaning_is_marked_in_the_things_verses_only() {
        assert_eq!(
            found(("ISA", 1, 18), "budú ako vlna"),
            [pair("wool", "vlna")]
        );
        assert!(found(("JON", 2, 4), "vlna za vlnou").is_empty());
        let hand = index().mentions(PlaceLanguage::English, ("JHN", 18, 22), "with the palm");
        assert!(hand.is_empty());
        let jesus = index().mentions(PlaceLanguage::English, ("JHN", 12, 13), "Took palm");
        assert_eq!(jesus.len(), 1);
    }

    #[test]
    fn a_name_is_no_thing_but_the_first_word_of_a_sentence_is() {
        assert!(found(("ACT", 13, 4), "odplavili sa na Cyprus").is_empty());
        assert_eq!(
            found(("PSA", 92, 13), "Hľa! Cédre rastú"),
            [pair("cedar", "Cédre")]
        );
        assert!(found(("ISA", 1, 18), "myslenie, z medzi zlatník").is_empty());
    }

    #[test]
    fn a_thing_has_its_verses() {
        let index = index();
        let cedar = index.thing("cedar").expect("cedar");
        assert_eq!((cedar.name.as_str(), cedar.verses().len()), ("Céder", 70));
        assert_eq!(index.thing("bronze").expect("bronze").also, ["meď"]);
        assert!(index.thing("wine").is_none());
        assert!(ThingIndex::parse("{").is_err());
    }
}
