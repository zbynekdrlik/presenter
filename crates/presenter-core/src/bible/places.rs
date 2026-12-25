//! Bible places for the study reader (#1048): the generated table
//! `data/places/places.json` (OpenBible.info geocoding, CC BY 4.0) and the rule
//! that finds a place's name in a verse.
//!
//! The rule is the generator's (`scripts/dev/gen_study_places.py`, `find`): a
//! Slovak stem matches at the start of a word, case-sensitive, and the rest of
//! the word must be one of the table's `endings` (or nothing); an exact form and
//! an English (KJV) form must be the whole word. Only the places of the verse's
//! chapter are tried, those listing the verse itself first: a translation may
//! number verses differently, the chapter rarely changes.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// One fact of the dataset, put into Slovak by the generator's templates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceFact {
    pub text: String,
    /// The identification's score reaches the dataset's "high confidence" (500).
    pub sure: bool,
}

/// A Wikimedia Commons photo, its author and licence. `url` = a 500 px
/// thumbnail, `full` = 1280 px (Wikimedia's standard widths), `page` = the
/// file's Commons page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacePhoto {
    pub url: String,
    #[serde(default)]
    pub full: String,
    pub page: String,
    pub credit: String,
    /// "CC BY-SA 4.0", "GFDL", …; empty when the dataset does not say.
    #[serde(default)]
    pub licence: String,
    #[serde(default)]
    pub caption: String,
}

/// One place of the table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceRecord {
    /// The dataset's id, `a` + six hex digits.
    pub id: String,
    /// The Slovak name (the English one when no Slovak form was found).
    pub name: String,
    pub english: String,
    /// "mesto", "územie", "hora", ….
    pub kind: String,
    #[serde(default)]
    pub sk: Vec<String>,
    #[serde(default)]
    pub sk_exact: Vec<String>,
    /// Stems of the Slovak word for who lives there (Týrčan), found in any
    /// chapter (#1130).
    #[serde(default)]
    pub inhabitants: Vec<String>,
    #[serde(default)]
    pub en: Vec<String>,
    /// `2SA.8.1`, the dataset's (English) numbering.
    #[serde(default)]
    pub verses: Vec<String>,
    #[serde(default)]
    pub facts: Vec<PlaceFact>,
    /// `[longitude, latitude]` of the likeliest location.
    #[serde(default)]
    pub lonlat: Option<[f64; 2]>,
    /// The likeliest location reaches "high confidence".
    #[serde(default)]
    pub sure: Option<bool>,
    #[serde(default)]
    pub radius: Option<u32>,
    /// The modern site's name.
    #[serde(default)]
    pub today: Option<String>,
    /// The identified site's curated photos (#1089, up to four).
    #[serde(default)]
    pub photos: Vec<PlacePhoto>,
    /// The identified site's Wikidata item (#1089).
    #[serde(default)]
    pub wikidata: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PlaceTable {
    endings: Vec<String>,
    places: Vec<PlaceRecord>,
}

/// Which forms of a place a translation's text holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceLanguage {
    Slovak,
    English,
}

impl PlaceLanguage {
    /// `slk-seb` → Slovak, `eng-kjv` → English; other languages have no forms.
    pub fn of_translation(code: &str) -> Option<Self> {
        match code.split('-').next()? {
            "slk" => Some(Self::Slovak),
            "eng" => Some(Self::English),
            _ => None,
        }
    }
}

/// A place named in a verse: the word as the text spells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceMention {
    pub id: String,
    pub word: String,
}

/// A place's verse: the dataset's (KJV) numbering, or a translation's once
/// mapped (`kjv_numbering`, #1052).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceVerse {
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    /// The last verse of a range: a psalm's title with its first verse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
}

/// `2SA.8.1`.
pub fn parse_place_verse(raw: &str) -> Option<PlaceVerse> {
    let mut parts = raw.split('.');
    let book_code = parts.next()?.to_string();
    let chapter = parts.next()?.parse().ok()?;
    let verse = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some(PlaceVerse {
        book_code,
        chapter,
        verse,
        verse_end: None,
    })
}

/// A chapter's places: (place, the chapter's verses that list it).
type ChapterPlaces = Vec<(usize, HashSet<u16>)>;

/// The table, indexed by chapter.
#[derive(Debug, Default)]
pub struct PlaceIndex {
    endings: HashSet<String>,
    places: Vec<PlaceRecord>,
    by_id: HashMap<String, usize>,
    /// (book, chapter) → (place, the chapter's verses that list it).
    by_chapter: HashMap<(String, u16), ChapterPlaces>,
    /// The places with a word for their inhabitants.
    with_inhabitants: Vec<usize>,
}

impl PlaceIndex {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let table: PlaceTable = serde_json::from_str(json)?;
        let mut index = Self {
            endings: table.endings.into_iter().collect(),
            ..Self::default()
        };
        for (at, place) in table.places.into_iter().enumerate() {
            let mut chapters: HashMap<(String, u16), HashSet<u16>> = HashMap::new();
            for verse in place.verses.iter().filter_map(|raw| parse_place_verse(raw)) {
                chapters
                    .entry((verse.book_code, verse.chapter))
                    .or_default()
                    .insert(verse.verse);
            }
            for (key, verses) in chapters {
                index.by_chapter.entry(key).or_default().push((at, verses));
            }
            if !place.inhabitants.is_empty() {
                index.with_inhabitants.push(at);
            }
            index.by_id.insert(place.id.clone(), at);
            index.places.push(place);
        }
        Ok(index)
    }

    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    pub fn place(&self, id: &str) -> Option<&PlaceRecord> {
        self.by_id.get(id).map(|&at| &self.places[at])
    }

    /// The places a verse names, each once, in the order of the text.
    pub fn mentions(
        &self,
        language: PlaceLanguage,
        (book, chapter, verse): (&str, u16, u16),
        text: &str,
    ) -> Vec<PlaceMention> {
        let ordered = self.candidates(book, chapter, verse);
        let mut found: Vec<PlaceMention> = Vec::new();
        for word in words(text) {
            let hit = ordered
                .iter()
                .map(|&at| &self.places[at])
                .find(|place| self.names(place, language, word))
                .or_else(|| self.home_of(language, word));
            if let Some(place) = hit {
                if !found.iter().any(|m| m.id == place.id && m.word == word) {
                    found.push(PlaceMention {
                        id: place.id.clone(),
                        word: word.to_string(),
                    });
                }
            }
        }
        found
    }

    /// #1089: the places of a chapter (KJV numbering) first, then its
    /// neighbours' (±1), each once, only located ones, at most `limit`; a
    /// chapter's own places by how many of its verses name them.
    pub fn chapter_places(&self, book: &str, chapter: u16, limit: usize) -> Vec<&PlaceRecord> {
        let mut ranked: Vec<(u8, std::cmp::Reverse<usize>, &str, usize)> = Vec::new();
        for (rank, at_chapter) in [
            (0, chapter),
            (1, chapter.saturating_sub(1)),
            (1, chapter.saturating_add(1)),
        ] {
            if rank == 1 && at_chapter == chapter {
                continue;
            }
            for (at, verses) in self
                .by_chapter
                .get(&(book.to_string(), at_chapter))
                .into_iter()
                .flatten()
            {
                let place = &self.places[*at];
                if place.lonlat.is_some() {
                    ranked.push((
                        rank,
                        std::cmp::Reverse(verses.len()),
                        place.id.as_str(),
                        *at,
                    ));
                }
            }
        }
        ranked.sort_unstable();
        let mut seen = HashSet::new();
        ranked
            .into_iter()
            .filter(|(_, _, _, at)| seen.insert(*at))
            .take(limit)
            .map(|(_, _, _, at)| &self.places[at])
            .collect()
    }

    /// The places to try, best first: the chapter's places listing this very
    /// verse, the chapter's others, then the neighbouring chapters' (the
    /// dataset numbers like the KJV: SEB's Joel 4 is its Joel 3).
    fn candidates(&self, book: &str, chapter: u16, verse: u16) -> Vec<usize> {
        let mut ranked: Vec<(u8, usize)> = Vec::new();
        let near = [
            (chapter, true),
            (chapter.saturating_sub(1), false),
            (chapter.saturating_add(1), false),
        ];
        for (at_chapter, own) in near {
            if !own && at_chapter == chapter {
                continue;
            }
            let Some(places) = self.by_chapter.get(&(book.to_string(), at_chapter)) else {
                continue;
            };
            for (at, verses) in places {
                let rank = match (own, verses.contains(&verse)) {
                    (true, true) => 0,
                    (true, false) => 1,
                    (false, _) => 2,
                };
                ranked.push((rank, *at));
            }
        }
        ranked.sort_unstable();
        let mut seen = HashSet::new();
        ranked
            .into_iter()
            .map(|(_, at)| at)
            .filter(|at| seen.insert(*at))
            .collect()
    }

    /// The land of the people a word names (Týrčana).
    fn home_of(&self, language: PlaceLanguage, word: &str) -> Option<&PlaceRecord> {
        if language != PlaceLanguage::Slovak {
            return None;
        }
        self.with_inhabitants
            .iter()
            .map(|&at| &self.places[at])
            .find(|place| self.starts(&place.inhabitants, word))
    }

    /// One of the stems with a known ending or none.
    fn starts(&self, stems: &[String], word: &str) -> bool {
        stems.iter().any(|stem| {
            word.strip_prefix(stem.as_str())
                .is_some_and(|rest| rest.is_empty() || self.endings.contains(rest))
        })
    }

    fn names(&self, place: &PlaceRecord, language: PlaceLanguage, word: &str) -> bool {
        match language {
            PlaceLanguage::English => place.en.iter().any(|form| form == word),
            PlaceLanguage::Slovak => {
                place.sk_exact.iter().any(|form| form == word)
                    || self.starts(&place.sk, word)
            }
        }
    }
}

/// The words of a text: letters, with inner hyphens (`Meteg-Ammu`). The
/// generator's `WORD` pattern.
pub fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let joins = c == '-'
            && start.is_some()
            && chars.peek().is_some_and(|(_, next)| next.is_alphabetic());
        if c.is_alphabetic() || joins {
            start.get_or_insert(at);
            continue;
        }
        if let Some(from) = start.take() {
            out.push(&text[from..at]);
        }
    }
    if let Some(from) = start {
        out.push(&text[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = r#"{
      "source": "test",
      "endings": ["a", "u", "om", "ou"],
      "places": [
        {"id": "a0a52ec", "name": "Meteg-Amma", "english": "Metheg-ammah", "kind": "mesto",
         "sk": ["Meteg-Amm", "Meteg-amm"], "skExact": [], "en": ["Metheg-ammah"],
         "verses": ["2SA.8.1"], "facts": [{"text": "Iné meno pre: Gát", "sure": false}],
         "lonlat": [34.84694, 31.69972], "sure": false},
        {"id": "a18873f", "name": "Gát", "english": "Gath", "kind": "mesto",
         "sk": [], "skExact": ["Gát", "Gátu"], "en": ["Gath"],
         "verses": ["2SA.8.5", "1SA.17.4"]},
        {"id": "a0000aa", "name": "Gáta", "english": "Gatha", "kind": "mesto",
         "sk": [], "skExact": ["Gát"], "en": [], "verses": ["2SA.8.1"]}
      ]
    }"#;

    fn index() -> PlaceIndex {
        PlaceIndex::parse(TABLE).expect("the test table parses")
    }

    /// #1089: the era scene's prompt gets the chapter's located places first,
    /// then the neighbours'; an unlocated place never.
    #[test]
    fn a_chapters_places_come_first_then_its_neighbours_located_only() {
        let index = index();

        let ids: Vec<&str> = index
            .chapter_places("2SA", 8, 10)
            .iter()
            .map(|place| place.id.as_str())
            .collect();
        let neighbours: Vec<&str> = index
            .chapter_places("2SA", 9, 10)
            .iter()
            .map(|place| place.id.as_str())
            .collect();

        assert_eq!(ids, ["a0a52ec"], "Gát and Gáta have no location");
        assert_eq!(
            neighbours,
            ["a0a52ec"],
            "chapter 8 is chapter 9's neighbour"
        );
        assert!(index.chapter_places("2SA", 8, 0).is_empty());
    }

    #[test]
    fn a_declined_slovak_form_names_its_place() {
        let found = index().mentions(
            PlaceLanguage::Slovak,
            ("2SA", 8, 1),
            "Potom Dávid porazil Filištíncov, pokoril ich a odobral im Meteg-Ammu.",
        );
        assert_eq!(
            found,
            vec![PlaceMention {
                id: "a0a52ec".into(),
                word: "Meteg-Ammu".into()
            }]
        );
    }

    #[test]
    fn the_roh_spelling_and_the_kjv_form_match_too() {
        let index = index();
        let roh = index.mentions(
            PlaceLanguage::Slovak,
            ("2SA", 8, 1),
            "A Dávid vzal mesto Meteg-amma z ruky Filištínov.",
        );
        assert_eq!(roh[0].word, "Meteg-amma");
        let kjv = index.mentions(
            PlaceLanguage::English,
            ("2SA", 8, 1),
            "and David took Metheg-ammah out of the hand of the Philistines.",
        );
        assert_eq!(kjv[0].id, "a0a52ec");
    }

    #[test]
    fn an_unknown_ending_or_a_lower_case_word_is_no_name() {
        let index = index();
        for text in ["Meteg-Ammovci", "meteg-ammu", "Meteg-Amm-x"] {
            let found = index.mentions(PlaceLanguage::Slovak, ("2SA", 8, 1), text);
            assert!(found.is_empty(), "{text}");
        }
    }

    #[test]
    fn only_the_chapters_and_its_neighbours_places_are_tried() {
        let index = index();
        let text = "odobral im Meteg-Ammu";
        // A translation numbering one chapter further still finds it.
        let next = index.mentions(PlaceLanguage::Slovak, ("2SA", 9, 1), text);
        assert_eq!(next.first().map(|m| m.id.as_str()), Some("a0a52ec"));
        let before = index.mentions(PlaceLanguage::Slovak, ("2SA", 7, 1), text);
        assert_eq!(before.len(), 1);
        assert!(index
            .mentions(PlaceLanguage::Slovak, ("2SA", 10, 1), text)
            .is_empty());
        assert!(index
            .mentions(PlaceLanguage::Slovak, ("1SA", 8, 1), text)
            .is_empty());
    }

    #[test]
    fn the_chapters_own_place_beats_a_neighbours_form() {
        // In 2SA 8 both "Gát" places are the chapter's own; verse 5 lists Gath.
        // In 2SA 9 both are neighbours and the dataset's order decides.
        let index = index();
        let own = index.mentions(PlaceLanguage::Slovak, ("2SA", 8, 5), "do Gát.");
        assert_eq!(own[0].id, "a18873f");
        let near = index.mentions(PlaceLanguage::Slovak, ("2SA", 9, 3), "do Gát.");
        assert_eq!(near[0].id, "a18873f");
        // A chapter-own place beats a neighbour's: 1SA 17 lists only Gath.
        let gath = index.mentions(PlaceLanguage::Slovak, ("1SA", 17, 4), "z Gátu");
        assert_eq!(gath[0].id, "a18873f");
    }

    #[test]
    fn a_place_listing_the_verse_wins_a_shared_form() {
        let index = index();
        // Verse 1 lists the other "Gát"; verse 5 lists Gath.
        let one = index.mentions(PlaceLanguage::Slovak, ("2SA", 8, 1), "do Gát.");
        assert_eq!(one[0].id, "a0000aa");
        let five = index.mentions(PlaceLanguage::Slovak, ("2SA", 8, 5), "do Gát.");
        assert_eq!(five[0].id, "a18873f");
    }

    #[test]
    fn a_name_twice_in_a_verse_is_one_mention() {
        let found = index().mentions(PlaceLanguage::Slovak, ("2SA", 8, 5), "Gát a Gátu a Gát");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].word, "Gát");
        assert_eq!(found[1].word, "Gátu");
    }

    #[test]
    fn languages_come_from_the_translation_code() {
        assert_eq!(
            PlaceLanguage::of_translation("slk-seb"),
            Some(PlaceLanguage::Slovak)
        );
        assert_eq!(
            PlaceLanguage::of_translation("eng-nlt"),
            Some(PlaceLanguage::English)
        );
        assert_eq!(PlaceLanguage::of_translation("ces-csp"), None);
    }

    #[test]
    fn words_keep_inner_hyphens_only() {
        assert_eq!(
            words("im Meteg-Ammu. -x a- b"),
            vec!["im", "Meteg-Ammu", "x", "a", "b"]
        );
    }

    #[test]
    fn a_place_verse_parses_three_parts_only() {
        assert_eq!(
            parse_place_verse("2SA.8.1"),
            Some(PlaceVerse {
                book_code: "2SA".into(),
                chapter: 8,
                verse: 1,
                verse_end: None,
            })
        );
        assert_eq!(parse_place_verse("2SA.8"), None);
        assert_eq!(parse_place_verse("2SA.8.1.2"), None);
    }

    #[test]
    fn the_committed_table_parses_and_finds_the_owners_example() {
        let json = include_str!("../../../../data/places/places.json");
        let index = PlaceIndex::parse(json).expect("data/places/places.json parses");
        assert!(index.len() > 900, "{} places", index.len());
        let place = index
            .place("a0a52ec")
            .expect("Metheg-ammah is in the table");
        assert_eq!(place.name, "Meteg-Amma");
        assert_eq!(place.sure, Some(false));
        let found = index.mentions(
            PlaceLanguage::Slovak,
            ("2SA", 8, 1),
            "Potom Dávid porazil Filištíncov, pokoril ich a odobral im Meteg-Ammu.",
        );
        assert!(
            found
                .iter()
                .any(|m| m.id == "a0a52ec" && m.word == "Meteg-Ammu"),
            "{found:?}"
        );
    }

    /// #1130: Hiram "the Tyrian", and a people in a chapter that never names
    /// its land.
    #[test]
    fn a_word_for_inhabitants_is_their_land() {
        let json = include_str!("../../../../data/places/places.json");
        let index = PlaceIndex::parse(json).expect("data/places/places.json parses");
        for (at, word, id) in [
            (("1KI", 7, 13), "Týrčana", "a160272"),
            (("1CH", 22, 4), "Sidončania", "a98e4d7"),
            (("1SA", 17, 1), "Filištínci", "ac71e65"),
            (("JDG", 7, 1), "Midjánčanov", "acc6d8e"),
        ] {
            let found = index.mentions(PlaceLanguage::Slovak, at, word);
            let ids: Vec<&str> = found.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(ids, [id], "{word}");
        }
    }

    /// #1056, the owner's verse (09.12.2026): Damasku was not tappable.
    #[test]
    fn genesis_14_15_names_chobu_and_damask() {
        let json = include_str!("../../../../data/places/places.json");
        let index = PlaceIndex::parse(json).expect("data/places/places.json parses");
        let found = index.mentions(
            PlaceLanguage::Slovak,
            ("GEN", 14, 15),
            "a prenasledoval až po Chóbu, ktorá leží na sever od Damasku.",
        );
        let words: Vec<(&str, &str)> = found
            .iter()
            .map(|m| (m.id.as_str(), m.word.as_str()))
            .collect();
        assert_eq!(
            words,
            vec![("a6779cd", "Chóbu"), ("a69c1d4", "Damasku")],
            "{found:?}"
        );
        assert_eq!(
            index.place("a69c1d4").map(|p| p.name.as_str()),
            Some("Damask")
        );
        assert_eq!(
            index.place("a6779cd").map(|p| p.name.as_str()),
            Some("Chóba")
        );
    }
}
