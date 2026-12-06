//! The operator's verse suggestions (#852 C4, spec §7.2, §7.4): what the
//! console's "Návrhy AI" shows, newest first: the HISTORY of one service
//! (#1043, owner 6.12.2026). A card lives [`SUGGESTION_TTL_SECS`] (3 h) after
//! its passage was last heard; the same passage heard again refreshes its card
//! (never a second one), and from ANOTHER mic within [`FUSION_SECS`] it is
//! high confidence. A passage already on the wall today is marked, not
//! repeated. The wire shape ([`SuggestionDto`]) rides on
//! `LiveEvent::BibleSuggestions { items }` and `GET /bible/suggestions`.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::{Confidence, Detection};
use crate::bible::resolver::{segment_label, Segment};
use crate::listen::ai_tips::Speaker;

/// A card's life after the last time its passage was heard: one service
/// (#1043, a history instead of a 3-min hint).
pub const SUGGESTION_TTL_SECS: i64 = 3 * 3600;
/// Two mics naming one passage within this = one high-confidence card.
pub const FUSION_SECS: i64 = 20;
/// Cards kept at most (#1043: a service's history).
pub const MAX_SUGGESTIONS: usize = 30;

/// One suggestion card (camelCase JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionDto {
    /// Increasing per process; a refreshed card keeps its id.
    pub id: u64,
    pub book_code: String,
    pub book_number: u16,
    /// The book as the main translation names it (`Ján`).
    pub book: String,
    pub chapter: u16,
    pub verse_start: Option<u16>,
    pub verse_end: Option<u16>,
    /// `Ján 3:16`, `Matúš 5:13-16`, `Žalm 119`.
    pub label: String,
    /// The verses' text in the main translation (same code/chapter/verse,
    /// spec §7.3 v1); empty for a whole chapter or a long range.
    #[serde(default)]
    pub text: String,
    /// The main translation the label names (the console previews in its own).
    pub translation_code: String,
    pub confidence: Confidence,
    /// What was heard around the reference.
    pub heard: String,
    /// Every mic that named it, newest first.
    pub mic_ids: Vec<String>,
    /// `mic 1`, `mic 1 + mic 2`, `guest`.
    pub mic_label: String,
    pub language: Option<String>,
    /// §7.3: "číslovanie sa môže líšiť".
    pub numbering_may_differ: bool,
    /// The passage was on the wall today.
    pub already_shown: bool,
    pub detected_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// Who said it at its newest hearing (#1043; `None` = not known, absent
    /// from an older server).
    #[serde(default)]
    pub speaker: Option<Speaker>,
}

impl SuggestionDto {
    fn overlaps(&self, detection: &Detection) -> bool {
        if self.book_code != detection.book.code || self.chapter != detection.chapter {
            return false;
        }
        match (
            self.verse_start.zip(self.verse_end),
            detection.verse_start.zip(detection.verse_end),
        ) {
            (Some((a, b)), Some((c, d))) => a <= d && c <= b,
            (None, None) => true,
            _ => false,
        }
    }
}

/// `dante-mic-2` → `mic 2`; any other id as it is.
pub fn mic_label(mic_id: &str) -> String {
    mic_id
        .strip_prefix("dante-mic-")
        .map_or_else(|| mic_id.to_string(), |n| format!("mic {n}"))
}

fn mics_label(mic_ids: &[String]) -> String {
    mic_ids
        .iter()
        .map(|id| mic_label(id))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn segment_of(detection: &Detection) -> Segment {
    match (detection.verse_start, detection.verse_end) {
        (Some(first), last) => Segment::verses(detection.chapter, first, last.unwrap_or(first)),
        (None, _) => Segment::whole(detection.chapter),
    }
}

/// What adding a detection did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    New,
    Refreshed,
}

/// The current cards, newest first.
#[derive(Debug, Default)]
pub struct SuggestionList {
    next_id: u64,
    items: Vec<SuggestionDto>,
}

impl SuggestionList {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            items: Vec::new(),
        }
    }

    /// Put a detection on the list. `translation_code` = the main
    /// translation its book name comes from; `text` = the verses' text there
    /// (empty when not read); `shown` = the passage was on the wall today.
    pub fn add(
        &mut self,
        detection: &Detection,
        translation_code: &str,
        text: String,
        shown: bool,
    ) -> Added {
        let expires_at = detection.at + Duration::seconds(SUGGESTION_TTL_SECS);
        if let Some(position) = self.items.iter().position(|item| item.overlaps(detection)) {
            let mut item = self.items.remove(position);
            let other_mic = !item.mic_ids.contains(&detection.mic_id);
            let fused =
                other_mic && detection.at - item.detected_at <= Duration::seconds(FUSION_SECS);
            item.mic_ids.retain(|id| *id != detection.mic_id);
            item.mic_ids.insert(0, detection.mic_id.clone());
            item.mic_label = mics_label(&item.mic_ids);
            item.confidence = if fused {
                Confidence::High
            } else {
                item.confidence.max(detection.confidence)
            };
            // The newest hearing names the passage ("John 3:16" then
            // "John 3:16-18" = the card now reads 3:16-18).
            // A relative "verse 17" (low) inside "3:16-18" keeps the range.
            if detection.confidence != Confidence::Low {
                item.verse_start = detection.verse_start;
                item.verse_end = detection.verse_end;
                item.label = segment_label(&item.book, &segment_of(detection));
            }
            item.text = text;
            item.heard = detection.heard.clone();
            item.numbering_may_differ |= detection.numbering_may_differ;
            item.already_shown |= shown;
            item.detected_at = detection.at;
            item.expires_at = expires_at;
            self.items.insert(0, item);
            return Added::Refreshed;
        }
        let segment = segment_of(detection);
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.items.insert(
            0,
            SuggestionDto {
                id,
                book_code: detection.book.code.clone(),
                book_number: detection.book.number,
                book: detection.book.name.clone(),
                chapter: detection.chapter,
                verse_start: detection.verse_start,
                verse_end: detection.verse_end,
                label: segment_label(&detection.book.name, &segment),
                text,
                translation_code: translation_code.to_string(),
                confidence: detection.confidence,
                heard: detection.heard.clone(),
                mic_ids: vec![detection.mic_id.clone()],
                mic_label: mic_label(&detection.mic_id),
                language: detection.language.clone(),
                numbering_may_differ: detection.numbering_may_differ,
                already_shown: shown,
                detected_at: detection.at,
                expires_at,
                speaker: None,
            },
        );
        self.items.truncate(MAX_SUGGESTIONS);
        Added::New
    }

    /// The speaker of the card the last [`Self::add`] put on top (a new or a
    /// refreshed one: `add` always leaves it first); a known speaker
    /// replaces the old one, an unknown one keeps it.
    pub fn set_newest_speaker(&mut self, speaker: Option<Speaker>) {
        if let (Some(first), Some(speaker)) = (self.items.first_mut(), speaker) {
            first.speaker = Some(speaker);
        }
    }

    /// Drop the expired cards; `true` when one went.
    pub fn expire(&mut self, now: DateTime<Utc>) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.expires_at > now);
        self.items.len() != before
    }

    /// Mark the cards of a passage that went on the wall; `true` when one
    /// changed. Verses overlap = the same passage.
    pub fn mark_shown(&mut self, code: &str, chapter: u16, start: u16, end: u16) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            let hit = item.book_code == code
                && item.chapter == chapter
                && item
                    .verse_start
                    .zip(item.verse_end)
                    .is_none_or(|(first, last)| first <= end && start <= last);
            if hit && !item.already_shown {
                item.already_shown = true;
                changed = true;
            }
        }
        changed
    }

    /// The cards, newest first.
    pub fn items(&self) -> Vec<SuggestionDto> {
        self.items.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
