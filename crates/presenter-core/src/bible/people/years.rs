//! About when a person of the Bible lived (#1102).

use serde::{Deserialize, Serialize};

use super::{PeopleIndex, PersonRecord};
use crate::bible::chronology::{chapter_years, years_label, Years};
use crate::bible::places::PlaceVerse;

/// What the years say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum YearsKind {
    /// Birth to death.
    Lived,
    Reigned,
    /// The chapters where the person acts.
    Appears,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonYears {
    pub kind: YearsKind,
    /// "okolo 1040 – 970 pred Kr.".
    pub label: String,
    /// The first year, negative before Christ.
    pub from: i32,
}

impl PersonYears {
    fn new(kind: YearsKind, (from, to): (i32, i32)) -> Self {
        Self {
            kind,
            label: years_label(Years { from, to }),
            from,
        }
    }

    /// "1040 pred Kr.", the first year alone.
    pub fn first_year(&self) -> String {
        let era = if self.from < 0 { "pred Kr." } else { "po Kr." };
        format!("{} {era}", self.from.unsigned_abs())
    }
}

/// A long life in the time of the kings and the judges.
const LIFETIME: i32 = 80;

/// The letters, the Revelation and the wisdom books look back at people: their
/// year is the year of writing. They count only for somebody named nowhere else.
const LOOKING_BACK: &str = "PSA PRO ECC SNG ROM 1CO 2CO GAL EPH PHP COL 1TH 2TH 1TI 2TI TIT PHM \
HEB JAS 1PE 2PE 1JN 2JN 3JN JUD REV";

fn looks_back(verse: &PlaceVerse) -> bool {
    LOOKING_BACK
        .split_whitespace()
        .any(|book| book == verse.book_code)
}

/// Genealogies and lists of clans name forefathers of centuries: the year of
/// the chapter is not theirs.
fn genealogy(verse: &PlaceVerse) -> bool {
    match (verse.book_code.as_str(), verse.chapter) {
        ("MAT", 1) => verse.verse <= 17,
        ("LUK", 3) => verse.verse >= 23,
        ("RUT", 4) => verse.verse >= 18,
        ("EXO", 6) => (14..=25).contains(&verse.verse),
        ("NUM", 3) => (17..=20).contains(&verse.verse),
        ("NUM", 26) => true,
        ("EZR", 7) => verse.verse <= 5,
        ("NEH", 11) => (11..=13).contains(&verse.verse),
        ("NEH", 12) => verse.verse == 35,
        ("1CH", 23..=26) => true,
        _ => false,
    }
}

/// Genesis 1-11 has no year, so whoever starts there has none: the Gospels
/// that remember Noah are not his time.
fn before_any_year(first: &PlaceVerse) -> bool {
    first.book_code == "GEN" && chapter_years("GEN", first.chapter).is_none()
}

/// The years of the chapters naming the person, from the first of them on for
/// one lifetime: later ones remember the person (Zechariah in the Gospels) or
/// mean a people of that name (Kedar in the prophets).
fn acts(verses: &[PlaceVerse]) -> Option<(i32, i32)> {
    let dated = |back: bool| -> Vec<Years> {
        verses
            .iter()
            .filter(|verse| looks_back(verse) == back && !genealogy(verse))
            .filter_map(|verse| chapter_years(&verse.book_code, verse.chapter))
            .collect()
    };
    let mut years = dated(false);
    if years.is_empty() {
        years = dated(true);
    }
    let from = years.iter().map(|y| y.from).min()?;
    let within = years.iter().filter(|y| y.to <= from + LIFETIME);
    // One chapter alone may span more than a lifetime (Exodus 1).
    let to = within
        .map(|y| y.to)
        .max()
        .or_else(|| years.iter().filter(|y| y.from == from).map(|y| y.to).max())?;
    Some((from, to))
}

impl PeopleIndex {
    /// About when the person lived; `None` where the Bible gives no hold.
    pub fn years(&self, person: &PersonRecord) -> Option<PersonYears> {
        if let Some(lived) = person.lived {
            return Some(PersonYears::new(YearsKind::Lived, lived));
        }
        if let Some(reigned) = person.reigned {
            return Some(PersonYears::new(YearsKind::Reigned, reigned));
        }
        if let Some(appears) = person.appears {
            return Some(PersonYears::new(YearsKind::Appears, appears));
        }
        let verses = person.verses();
        if person.undated || verses.first().is_some_and(before_any_year) {
            return None;
        }
        acts(&verses).map(|years| PersonYears::new(YearsKind::Appears, years))
    }
}
