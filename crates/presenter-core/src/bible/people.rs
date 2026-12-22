//! The people of the Bible for the study reader (#1102): the generated table
//! `data/people/people.json` (STEPBible.org TIPNR, CC BY 4.0) and the rule that
//! finds a person's name in a verse.
//!
//! The dataset tells namesakes apart by verse, so a name is looked for among the
//! people of its chapter and the one named in that very verse wins. Two people
//! who fit equally well leave the word unmarked: never the wrong person.
//! A stem matches at the start of a word, the rest is one of the table's
//! `endings` or nothing (the generator's rule, `scripts/dev/gen_study_people.py`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::places::{parse_place_verse, words, PlaceLanguage, PlaceVerse};

mod years;
pub use years::{PersonYears, YearsKind};

mod family;
pub use family::{Family, PersonRef, Union};

/// Man or woman, for the Slovak words of a relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sex {
    #[serde(rename = "m")]
    Male,
    #[serde(rename = "f")]
    Female,
}

/// What the one the table gives as the father is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FatherIs {
    #[default]
    Father,
    /// The nearest known forefather: the Bible leaves out who stands between.
    Forefather,
    /// Joseph of Jesus (Matthew 1:18-25).
    Legal,
}

/// One name of a person (Peter; Simon; Cephas) and where the Bible uses it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PersonName {
    /// Slovak, when a Slovak translation writes it.
    #[serde(default)]
    pub sk: Option<String>,
    #[serde(default)]
    pub stems: Vec<String>,
    #[serde(default)]
    pub exact: Vec<String>,
    #[serde(default)]
    pub en: Vec<String>,
    /// `2SA.8.1`, the dataset's (English) numbering.
    pub refs: Vec<String>,
}

/// One person of the table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PersonRecord {
    /// The name and the first verse: `david-rut-4-17`.
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub english: String,
    pub sex: Sex,
    /// "kráľ", "prorok", ….
    #[serde(default)]
    pub role: Option<String>,
    /// "z kmeňa Júda".
    #[serde(default)]
    pub tribe: Option<String>,
    #[serde(default)]
    pub father: Option<String>,
    #[serde(default, rename = "fatherIs")]
    pub father_is: FatherIs,
    #[serde(default)]
    pub mother: Option<String>,
    #[serde(default)]
    pub partners: Vec<String>,
    #[serde(default)]
    pub siblings: Vec<String>,
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default)]
    pub lived: Option<(i32, i32)>,
    #[serde(default)]
    pub reigned: Option<(i32, i32)>,
    /// Known better than the chapters say (Isaiah).
    #[serde(default)]
    pub appears: Option<(i32, i32)>,
    /// Named only by later books (Job).
    #[serde(default)]
    pub undated: bool,
    pub names: Vec<PersonName>,
}

impl PersonRecord {
    /// The Slovak name, else the English one.
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.english)
    }

    /// Every verse naming the person once, in the Bible's order.
    pub fn verses(&self) -> Vec<PlaceVerse> {
        let mut seen = HashSet::new();
        let mut verses: Vec<PlaceVerse> = self
            .names
            .iter()
            .flat_map(|name| &name.refs)
            .filter(|raw| seen.insert(raw.as_str()))
            .filter_map(|raw| parse_place_verse(raw))
            .collect();
        verses.sort_by_key(|verse| {
            (
                super::canonical_book_by_code(&verse.book_code).map(|book| book.number),
                verse.chapter,
                verse.verse,
            )
        });
        verses
    }

    /// The other names, as a Slovak Bible writes them (Šimon, Kéfas).
    pub fn other_names(&self) -> Vec<String> {
        let mut others: Vec<String> = Vec::new();
        for name in self.names.iter().filter_map(|name| name.sk.as_ref()) {
            let shown = self.title().split(' ').any(|word| word == name);
            if !shown && !others.contains(name) {
                others.push(name.clone());
            }
        }
        others
    }
}

#[derive(Debug, Deserialize)]
struct PeopleTable {
    endings: Vec<String>,
    people: Vec<PersonRecord>,
    /// People of no family, who open nothing: a word may name them instead.
    #[serde(default)]
    namesakes: Vec<PersonRecord>,
}

/// A person named in a verse: the word as the text spells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonMention {
    pub id: String,
    pub word: String,
    /// The dataset names the person in this very verse, not only nearby.
    #[serde(default)]
    pub own: bool,
}

/// One name of one person in one chapter, and the chapter's verses with it.
#[derive(Debug)]
struct InChapter {
    person: usize,
    name: usize,
    verses: HashSet<u16>,
}

/// How well a person fits a word, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Verse,
    /// A verse off: a translation splits or joins verses.
    Beside,
    /// Elsewhere in the chapter: the Slovak names whom the English calls "he".
    Chapter,
}

/// A name this often in a chapter is that person's all through it.
const AT_HOME: usize = 2;

/// The table, indexed by chapter.
#[derive(Debug, Default)]
pub struct PeopleIndex {
    endings: HashSet<String>,
    people: Vec<PersonRecord>,
    by_id: HashMap<String, usize>,
    by_chapter: HashMap<(String, u16), Vec<InChapter>>,
    /// The people a tap opens: a relation and more than one verse.
    tappable: HashSet<usize>,
}

impl PeopleIndex {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let table: PeopleTable = serde_json::from_str(json)?;
        let mut index = Self {
            endings: table.endings.into_iter().collect(),
            ..Self::default()
        };
        let related = table.people.len();
        let everybody = table.people.into_iter().chain(table.namesakes);
        for (person, record) in everybody.enumerate() {
            if person < related && record.verses().len() > 1 {
                index.tappable.insert(person);
            }
            for (name, form) in record.names.iter().enumerate() {
                let mut chapters: HashMap<(String, u16), HashSet<u16>> = HashMap::new();
                for verse in form.refs.iter().filter_map(|raw| parse_place_verse(raw)) {
                    chapters
                        .entry((verse.book_code, verse.chapter))
                        .or_default()
                        .insert(verse.verse);
                }
                for (chapter, verses) in chapters {
                    index
                        .by_chapter
                        .entry(chapter)
                        .or_default()
                        .push(InChapter {
                            person,
                            name,
                            verses,
                        });
                }
            }
            if person < related {
                index.by_id.insert(record.id.clone(), person);
            }
            index.people.push(record);
        }
        Ok(index)
    }

    pub fn len(&self) -> usize {
        self.people.len()
    }

    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    pub fn person(&self, id: &str) -> Option<&PersonRecord> {
        self.by_id.get(id).map(|&at| &self.people[at])
    }

    /// The people a verse names, each spelling once, in the order of the text.
    pub fn mentions(
        &self,
        language: PlaceLanguage,
        (book, chapter, verse): (&str, u16, u16),
        text: &str,
    ) -> Vec<PersonMention> {
        let Some(here) = self.by_chapter.get(&(book.to_string(), chapter)) else {
            return Vec::new();
        };
        let mut found: Vec<PersonMention> = Vec::new();
        for word in words(text) {
            if !word.starts_with(char::is_uppercase) || found.iter().any(|m| m.word == word) {
                continue;
            }
            let Some((person, fit)) = self.whom(here, language, verse, word) else {
                continue;
            };
            if self.tappable.contains(&person) {
                found.push(PersonMention {
                    id: self.people[person].id.clone(),
                    word: word.to_string(),
                    own: fit == Fit::Verse,
                });
            }
        }
        found
    }

    /// Whom a word names; `None` when nobody or two people fit alike.
    fn whom(
        &self,
        here: &[InChapter],
        language: PlaceLanguage,
        verse: u16,
        word: &str,
    ) -> Option<(usize, Fit)> {
        let fits: Vec<(Fit, usize)> = here
            .iter()
            .filter(|entry| self.named(entry, language, word))
            .filter_map(|entry| {
                let fit = if entry.verses.contains(&verse) {
                    Fit::Verse
                } else if entry.verses.contains(&(verse + 1))
                    || verse > 0 && entry.verses.contains(&(verse - 1))
                {
                    Fit::Beside
                } else if entry.verses.len() >= AT_HOME {
                    Fit::Chapter
                } else {
                    return None;
                };
                Some((fit, entry.person))
            })
            .collect();
        let &(fit, person) = fits.iter().min()?;
        let rival = fits.iter().any(|&(f, p)| p != person && f == fit);
        (!rival).then_some((person, fit))
    }

    fn named(&self, entry: &InChapter, language: PlaceLanguage, word: &str) -> bool {
        let name = &self.people[entry.person].names[entry.name];
        match language {
            PlaceLanguage::English => name.en.iter().any(|form| form == word),
            PlaceLanguage::Slovak => {
                name.exact.iter().any(|form| form == word)
                    || name.stems.iter().any(|stem| {
                        word.strip_prefix(stem.as_str())
                            .is_some_and(|rest| rest.is_empty() || self.endings.contains(rest))
                    })
            }
        }
    }
}

#[cfg(test)]
#[path = "people_tests.rs"]
mod tests;
