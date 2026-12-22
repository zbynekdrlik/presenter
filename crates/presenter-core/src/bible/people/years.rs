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

/// The genealogies of Jesus name forefathers of two thousand years: the year of
/// the Gospel is nobody's.
fn genealogy(verse: &PlaceVerse) -> bool {
    match (verse.book_code.as_str(), verse.chapter) {
        ("MAT", 1) => verse.verse <= 17,
        ("LUK", 3) => verse.verse >= 23,
        _ => false,
    }
}

/// Genesis 1-11 has no year, so whoever starts there has none: the Gospels
/// that remember Noah are not his time.
fn before_any_year(first: &PlaceVerse) -> bool {
    first.book_code == "GEN" && chapter_years("GEN", first.chapter).is_none()
}

/// The years of the chapters within one lifetime that name the person most:
/// a prophecy before (Josiah in 1 Kings 13) or a memory after (David in the
/// Gospels) stays out.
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
    let within = |from: i32| {
        years
            .iter()
            .filter(move |y| y.from >= from && y.to <= from + LIFETIME)
    };
    let from = years
        .iter()
        .map(|y| y.from)
        .max_by_key(|&from| (within(from).count(), std::cmp::Reverse(from)))?;
    let to = within(from).map(|y| y.to).max();
    // One chapter alone may span more than a lifetime (Exodus 1).
    let to = to.or_else(|| years.iter().filter(|y| y.from == from).map(|y| y.to).max())?;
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
        let verses = person.verses();
        if verses.first().is_some_and(before_any_year) {
            return None;
        }
        acts(&verses).map(|years| PersonYears::new(YearsKind::Appears, years))
    }
}
