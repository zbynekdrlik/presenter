//! The Bible places the GUEST named, for the interpreter's screen (#1042,
//! owner 6.12.2026). Pure: the server feeds it what the detector found in
//! the guest's speech (`guest_mic::interpreter_hears` decides whose speech
//! that is) and publishes [`GuestPlaces::items`] to every interpreter page.
//!
//! - **History, newest first:** at most [`MAX_PLACES`], each kept
//!   [`PLACE_LIFE_SECS`]. The same place said again (same book and chapter,
//!   overlapping verses or a whole chapter) moves to the top with the new
//!   time and keeps its id — "Luke 24" then "Luke 24:38" refines it.
//! - **Low latency:** places of a mic's OPEN sentence ([`GuestPlaces::set_open`],
//!   from the transcript's tail) show at once and are replaced on every tail;
//!   [`GuestPlaces::settle`] takes the closed sentence's places in their stead.
//!   An open place keeps the id (and time) of the place it repeats.
//! - **The translation the guest names** rides on the place: from the same
//!   sentence (the detector), or a sentence of that mic naming one alone
//!   within [`LATE_TRANSLATION_SECS`] after a place that has none.
//!
//! The wire shape [`PlaceDto`] rides on `LiveEvent::InterpreterPlaces` and
//! `GET /interpreter/places`.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::detect::Detection;
use crate::bible::resolver::{segment_label, Segment};

/// Places kept at most.
pub const MAX_PLACES: usize = 20;
/// A place's life after it was last heard (one service and a bit).
pub const PLACE_LIFE_SECS: i64 = 4 * 60 * 60;
/// A translation named alone names the mic's place heard this shortly before.
pub const LATE_TRANSLATION_SECS: i64 = 20;
/// Wordings of one place kept for the transcript underline (newest last).
pub const MAX_SAID: usize = 4;

/// One place the guest named (camelCase JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceDto {
    /// Increasing per process; the same place said again keeps its id.
    pub id: u64,
    pub book_code: String,
    pub book_number: u16,
    /// The book as the main translation names it (`Lukáš`).
    pub book: String,
    pub chapter: u16,
    pub verse_start: Option<u16>,
    pub verse_end: Option<u16>,
    /// `Lukáš 24:38`, `Rimanom 8:28-30`, `Žalm 23`.
    pub label: String,
    /// The main translation the label's book name comes from.
    pub translation_code: String,
    /// The translation the guest named (`NIV`, `KJV`), if he did.
    pub translation: Option<String>,
    /// What was heard around the reference.
    pub heard: String,
    /// The words each CLOSED sentence named this place with, as transcribed
    /// (`Luke chapter 24`, then `verse 38`; ≤ [`MAX_SAID`], newest last): the
    /// interpreter's transcript underlines them in that mic's text (mockup
    /// v1 screen 1). An open sentence adds none — its words may still change.
    #[serde(default)]
    pub said: Vec<String>,
    pub mic_id: String,
    /// §7.3: "číslovanie sa môže líšiť".
    pub numbering_may_differ: bool,
    /// When it was (last) heard.
    pub heard_at: DateTime<Utc>,
    /// From the sentence still being spoken: it may yet change.
    pub open: bool,
}

impl PlaceDto {
    fn is_same_place(&self, detection: &Detection) -> bool {
        if self.book_code != detection.book.code || self.chapter != detection.chapter {
            return false;
        }
        match (
            self.verse_start.zip(self.verse_end),
            detection.verse_start.zip(detection.verse_end),
        ) {
            (Some((a, b)), Some((c, d))) => a <= d && c <= b,
            // a whole chapter and a verse of it: the same place, refined
            _ => true,
        }
    }
}

fn label_of(detection: &Detection) -> String {
    let segment = match (detection.verse_start, detection.verse_end) {
        (Some(first), last) => Segment::verses(detection.chapter, first, last.unwrap_or(first)),
        (None, _) => Segment::whole(detection.chapter),
    };
    segment_label(&detection.book.name, &segment)
}

/// `said` plus one more wording of the place (once, newest last, ≤ [`MAX_SAID`]).
fn with_wording(mut said: Vec<String>, words: &str) -> Vec<String> {
    let words = words.trim();
    if words.is_empty() {
        return said;
    }
    said.retain(|kept| kept != words);
    said.push(words.to_string());
    let extra = said.len().saturating_sub(MAX_SAID);
    said.drain(..extra);
    said
}

/// The guest's places: settled ones (closed sentences) and each mic's open
/// sentence's.
#[derive(Debug)]
pub struct GuestPlaces {
    next_id: u64,
    settled: Vec<PlaceDto>,
    open: BTreeMap<String, Vec<PlaceDto>>,
}

impl Default for GuestPlaces {
    fn default() -> Self {
        Self::new()
    }
}

impl GuestPlaces {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            settled: Vec::new(),
            open: BTreeMap::new(),
        }
    }

    fn new_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    /// The place a detection repeats: an open one of its mic, else a settled
    /// one — never one already `claimed` by another detection of the same
    /// sentence ("Luke 24 … verse 38 … verse 44": the chapter is refined
    /// by 38 only, 44 is a place of its own).
    fn known(&self, detection: &Detection, claimed: &[u64]) -> Option<PlaceDto> {
        let free = |p: &&PlaceDto| !claimed.contains(&p.id) && p.is_same_place(detection);
        self.open
            .get(&detection.mic_id)
            .and_then(|open| open.iter().find(free))
            .or_else(|| self.settled.iter().find(free))
            .cloned()
    }

    fn place(
        &mut self,
        detection: &Detection,
        translation_code: &str,
        open: bool,
        reuse: Option<&PlaceDto>,
    ) -> PlaceDto {
        let id = reuse.map_or_else(|| self.new_id(), |known| known.id);
        // An open repeat keeps the time it was first heard: the list does
        // not reorder on every tail of one sentence.
        let heard_at = match reuse {
            Some(known) if open && known.open => known.heard_at,
            _ => detection.at,
        };
        let translation = detection
            .translation
            .clone()
            .or_else(|| reuse.and_then(|known| known.translation.clone()));
        // An open repeat keeps the words it was first shown with: a tail that
        // only grew is no change (no event to every live socket).
        let heard = match reuse {
            Some(known) if open && known.open && known.label == label_of(detection) => {
                known.heard.clone()
            }
            _ => detection.heard.clone(),
        };
        let earlier = reuse.map(|known| known.said.clone()).unwrap_or_default();
        let said = if open {
            earlier
        } else {
            with_wording(earlier, &detection.said)
        };
        PlaceDto {
            id,
            book_code: detection.book.code.clone(),
            book_number: detection.book.number,
            book: detection.book.name.clone(),
            chapter: detection.chapter,
            verse_start: detection.verse_start,
            verse_end: detection.verse_end,
            label: label_of(detection),
            translation_code: translation_code.to_string(),
            translation,
            heard,
            said,
            mic_id: detection.mic_id.clone(),
            numbering_may_differ: detection.numbering_may_differ,
            heard_at,
            open,
        }
    }

    /// The places of `mic`'s OPEN sentence (all its words so far), in the
    /// order said; they replace the ones of its previous tail. `true` when
    /// the list changed.
    pub fn set_open(
        &mut self,
        mic: &str,
        detections: &[Detection],
        translation_code: &str,
    ) -> bool {
        let before = self.items();
        let mut open: Vec<PlaceDto> = Vec::with_capacity(detections.len());
        // ids in the order said (a known chapter is refined by its first
        // verse, as `settle` does), shown newest first
        for detection in detections {
            let claimed: Vec<u64> = open.iter().map(|p| p.id).collect();
            let known = self.known(detection, &claimed);
            open.push(self.place(detection, translation_code, true, known.as_ref()));
        }
        open.reverse();
        if open.is_empty() {
            let _gone = self.open.remove(mic);
        } else {
            let _previous = self.open.insert(mic.to_string(), open);
        }
        self.items() != before
    }

    /// `mic`'s sentence closed with these places (in the order said): its
    /// open places go, these settle on top. `true` when the list changed.
    pub fn settle(&mut self, mic: &str, detections: &[Detection], translation_code: &str) -> bool {
        let before = self.items();
        let mut claimed = Vec::with_capacity(detections.len());
        for detection in detections {
            let known = self.known(detection, &claimed);
            let place = self.place(detection, translation_code, false, known.as_ref());
            claimed.push(place.id);
            self.settled.retain(|held| held.id != place.id);
            self.settled.insert(0, place);
        }
        let _open = self.open.remove(mic);
        self.settled.truncate(MAX_PLACES);
        self.items() != before
    }

    /// A sentence of `mic` named a translation and no place: it names the
    /// mic's newest place, when that one has none yet and was heard at most
    /// [`LATE_TRANSLATION_SECS`] before. `true` when the place took it.
    pub fn name_translation(&mut self, mic: &str, label: &str, at: DateTime<Utc>) -> bool {
        let Some(place) = self.settled.iter_mut().find(|p| p.mic_id == mic) else {
            return false;
        };
        let recent = at - place.heard_at <= Duration::seconds(LATE_TRANSLATION_SECS);
        if place.translation.is_some() || !recent {
            return false;
        }
        place.translation = Some(label.to_string());
        true
    }

    /// Drop the places last heard more than [`PLACE_LIFE_SECS`] before
    /// `now`; `true` when one went.
    pub fn expire(&mut self, now: DateTime<Utc>) -> bool {
        let before = self.settled.len();
        let life = Duration::seconds(PLACE_LIFE_SECS);
        self.settled.retain(|place| now - place.heard_at <= life);
        self.settled.len() != before
    }

    /// Every place, newest first: the open sentences' (newest mic first),
    /// then the settled ones they do not repeat.
    pub fn items(&self) -> Vec<PlaceDto> {
        let mut open: Vec<PlaceDto> = self.open.values().flatten().cloned().collect();
        open.sort_by_key(|place| std::cmp::Reverse(place.heard_at));
        // Two mics repeating one place: the newest shows it once.
        let mut items: Vec<PlaceDto> = Vec::with_capacity(open.len() + self.settled.len());
        for place in open {
            if !items.iter().any(|held| held.id == place.id) {
                items.push(place);
            }
        }
        let shown: Vec<u64> = items.iter().map(|p| p.id).collect();
        items.extend(
            self.settled
                .iter()
                .filter(|p| !shown.contains(&p.id))
                .cloned(),
        );
        items.truncate(MAX_PLACES);
        items
    }
}

#[cfg(test)]
mod tests;
