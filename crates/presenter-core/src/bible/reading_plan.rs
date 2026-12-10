//! Reading plans for the study page (#1067): a day = an ordered list of
//! passages, as the plan's author typed them (`Lk 1:1-4`, `Ján 1:19-4:42`).
//!
//! The plan is committed as REFERENCES only (`data/reading-plans/*.json`,
//! made by `scripts/dev/gen_reading_plan.py`); the text stays in the installed
//! translations. [`bind_plan`] reads every reference with the ONE resolver
//! against the translations the plan may use, in order: a passage the plan's
//! own translation lacks (MIL holds only the Gospels) comes from the next.

use std::sync::OnceLock;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::resolver::{parse, resolve, Resolution, Segment, Versification};

/// The chronological Gospels (owner's workbook, 1.1.–28.2.2027).
pub const GOSPELS_PLAN: &str =
    include_str!("../../../../data/reading-plans/evanjelia-chronologicky.json");

/// A plan as committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPlan {
    pub id: String,
    pub title: String,
    /// The translation the plan is read in (`slk-mil`).
    pub translation: String,
    /// Where a passage the translation lacks is read, in order (`slk-seb`).
    #[serde(default)]
    pub fallback_translations: Vec<String>,
    pub days: Vec<PlanDay>,
    #[serde(default)]
    pub weeks: Vec<PlanWeek>,
}

impl ReadingPlan {
    /// The translations a passage may come from, the plan's own first.
    pub fn source_codes(&self) -> Vec<&str> {
        std::iter::once(self.translation.as_str())
            .chain(self.fallback_translations.iter().map(String::as_str))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanDay {
    pub day: u16,
    pub date: NaiveDate,
    /// The references in reading order, as typed.
    pub refs: Vec<String>,
}

/// One week of the plan (the video, its speaker and topic).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanWeek {
    pub week: u16,
    pub first_day: u16,
    pub last_day: u16,
    pub speaker: String,
    pub topic: String,
}

/// The verses of one chapter a passage reads, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageChapter {
    pub chapter: u16,
    pub verse_start: u16,
    pub verse_end: u16,
}

/// One passage of a day, bound to the translation it is read in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundPassage {
    /// `Lukáš 1:1-4`: the book as that translation names it + the typed verses.
    pub label: String,
    /// `None` = no listed translation has it; the page says so.
    pub translation: Option<String>,
    pub book_code: Option<String>,
    pub chapters: Vec<PassageChapter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundDay {
    pub day: u16,
    pub date: NaiveDate,
    pub passages: Vec<BoundPassage>,
}

/// `GET /bible/study/plans/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundPlan {
    pub id: String,
    pub title: String,
    pub translation: String,
    pub days: Vec<BoundDay>,
    pub weeks: Vec<PlanWeek>,
}

/// Why a typed reference does not bind to a translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanRefError {
    /// Not `<book> <verses>`.
    Shape,
    /// The translation has no such book or verses, or the reading is a guess.
    NotFound,
    /// Words the resolver did not use (`Lk 4,15.` would be one).
    Leftover(String),
}

/// The committed plans, parsed once. A plan that does not parse is an error
/// of the build (the tests read it), never an unknown id.
fn committed_plans() -> Result<&'static [ReadingPlan], &'static str> {
    static PLANS: OnceLock<Result<Vec<ReadingPlan>, String>> = OnceLock::new();
    PLANS
        .get_or_init(|| {
            serde_json::from_str::<ReadingPlan>(GOSPELS_PLAN)
                .map(|plan| vec![plan])
                .map_err(|err| err.to_string())
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(String::as_str)
}

/// The committed plan with this id; `Ok(None)` = no such plan.
pub fn committed_plan(id: &str) -> Result<Option<ReadingPlan>, &'static str> {
    Ok(committed_plans()?
        .iter()
        .find(|plan| plan.id == id)
        .cloned())
}

/// `Mk 10:1a` → `Mk 10:1`: the plan reads the whole verse of a half-verse
/// reference (the label keeps the `a`). Only a TRAILING half verse: `1:1a-5`
/// or `1:1a, 3` stay as typed and are refused as leftover (the tests read
/// every committed reference, so such data fails before it ships).
fn without_half_verse(spec: &str) -> &str {
    let trimmed = spec.trim_end();
    let mut chars = trimmed.chars().rev();
    match (chars.next(), chars.next()) {
        (Some('a' | 'b'), Some(digit)) if digit.is_ascii_digit() => &trimmed[..trimmed.len() - 1],
        _ => trimmed,
    }
}

/// One typed reference read against one translation's structure. A plan
/// reference is never a guess: an ambiguous reading is refused. The book is
/// the text before the first space (`1Kor 11:23`, `Ján 1:1`): a spaced book
/// name (`1 Kor`) would be refused, and the committed data has none.
pub fn bind_reference(
    text: &str,
    structure: &Versification,
) -> Result<(String, String, Vec<PassageChapter>), PlanRefError> {
    let (book_text, spec) = text
        .trim()
        .split_once(char::is_whitespace)
        .ok_or(PlanRefError::Shape)?;
    let spec = spec.trim();
    let query = parse(&format!("{book_text} {}", without_half_verse(spec)));
    if !query.leftover.trim().is_empty() {
        return Err(PlanRefError::Leftover(query.leftover.trim().to_string()));
    }
    let Resolution::Passage { passage, .. } = resolve(&query, structure) else {
        return Err(PlanRefError::NotFound);
    };
    let book = structure
        .book(&passage.book.code)
        .ok_or(PlanRefError::NotFound)?;
    let chapters = passage
        .segments
        .iter()
        .map(|segment| chapter_range(*segment, book.verse_count(segment.chapter)))
        .collect::<Option<Vec<_>>>()
        .ok_or(PlanRefError::NotFound)?;
    let label = format!("{} {spec}", passage.book.name);
    Ok((passage.book.code, label, chapters))
}

fn chapter_range(segment: Segment, count: Option<u16>) -> Option<PassageChapter> {
    let count = count?;
    Some(PassageChapter {
        chapter: segment.chapter,
        verse_start: segment.verse_start.unwrap_or(1),
        verse_end: segment.verse_end.unwrap_or(count),
    })
}

/// A typed reference bound to the first translation in `sources` that has it.
pub fn bind_passage(text: &str, sources: &[(&str, &Versification)]) -> BoundPassage {
    sources
        .iter()
        .find_map(|(code, structure)| {
            let (book, label, chapters) = bind_reference(text, structure).ok()?;
            Some(BoundPassage {
                label,
                translation: Some((*code).to_string()),
                book_code: Some(book),
                chapters,
            })
        })
        .unwrap_or_else(|| BoundPassage {
            label: text.trim().to_string(),
            translation: None,
            book_code: None,
            chapters: Vec::new(),
        })
}

/// Every day of `plan` bound to `sources` (the plan's translation first).
pub fn bind_plan(plan: &ReadingPlan, sources: &[(&str, &Versification)]) -> BoundPlan {
    BoundPlan {
        id: plan.id.clone(),
        title: plan.title.clone(),
        translation: plan.translation.clone(),
        days: plan
            .days
            .iter()
            .map(|day| BoundDay {
                day: day.day,
                date: day.date,
                passages: day
                    .refs
                    .iter()
                    .map(|text| bind_passage(text, sources))
                    .collect(),
            })
            .collect(),
        weeks: plan.weeks.clone(),
    }
}

#[cfg(test)]
mod tests;
