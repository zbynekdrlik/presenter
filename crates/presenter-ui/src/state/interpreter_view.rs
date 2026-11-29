//! Pure rules of the interpreter display's C5a controls and Bible area (#852
//! spec §8.2 / §8.4), host-tested with `cargo test --lib` in
//! `crates/presenter-ui`. No clock and no DOM: the callers pass `now_ms`.

use presenter_core::interpreter_tips::TipDto;

/// The A− / A+ steps (a factor on every text size of the page).
pub const TEXT_SCALES: [f64; 8] = [0.8, 0.9, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0];
/// The scale without a stored choice.
pub const DEFAULT_TEXT_SCALE: f64 = 1.0;
/// Per device (`state::session::get_persistent`).
pub const TEXT_SCALE_KEY: &str = "interpreterTextScale";

/// The stored scale, or the default for a missing / unknown value.
pub fn parse_text_scale(stored: Option<&str>) -> f64 {
    stored
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .and_then(|value| {
            TEXT_SCALES
                .iter()
                .copied()
                .find(|step| (step - value).abs() < 1e-6)
        })
        .unwrap_or(DEFAULT_TEXT_SCALE)
}

/// The next step up (A+) or down (A−); the ends stay where they are.
pub fn step_text_scale(current: f64, up: bool) -> f64 {
    let index = TEXT_SCALES
        .iter()
        .position(|step| (step - current).abs() < 1e-6)
        .unwrap_or(2);
    let next = if up {
        (index + 1).min(TEXT_SCALES.len() - 1)
    } else {
        index.saturating_sub(1)
    };
    TEXT_SCALES[next]
}

/// A− is possible / A+ is possible.
pub fn can_step(current: f64, up: bool) -> bool {
    (step_text_scale(current, up) - current).abs() > 1e-6
}

/// How long the Bible area keeps a verse (spec §8.4: until replaced or 5 min).
pub const BIBLE_AREA_TTL_MS: f64 = 5.0 * 60.0 * 1_000.0;

/// Where the Bible area's verse came from (spec §8.4 source priority).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerseSource {
    /// `BibleSlide`: on the wall now (operator-confirmed).
    Wall,
    /// Was on the wall, the wall was cleared since (`BibleCleared`).
    WallCleared,
    /// A reference the verse detection (#852 C4, lane T4) heard.
    Detected,
}

impl VerseSource {
    /// `data-source` of the area.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::WallCleared => "wall-cleared",
            Self::Detected => "detected",
        }
    }
}

/// The verse the Bible area shows: reference + text in the wall's main
/// translation (both from the database: the wall's `BibleSlideOutput`, or
/// the detected reference resolved by its producer).
#[derive(Debug, Clone, PartialEq)]
pub struct BibleAreaVerse {
    pub reference: String,
    pub text: String,
    pub source: VerseSource,
    /// Client clock (ms) of when it arrived; the 5 min run from here.
    pub shown_at_ms: f64,
    /// A line under the text, e.g. the §7.3 numbering warning of a detected
    /// reference ("číslovanie sa môže líšiť"); `None` for a wall verse.
    pub note: Option<String>,
}

/// The wall was cleared (`BibleCleared`, or `GET /bible/active-slide`
/// answering nothing after a reconnect): its verse stays, but no longer
/// beats a detected reference.
pub fn demote_wall(held: &mut Option<BibleAreaVerse>) {
    if let Some(verse) = held.as_mut().filter(|v| v.source == VerseSource::Wall) {
        verse.source = VerseSource::WallCleared;
    }
}

/// The verse still shows at `now_ms`.
pub fn verse_is_current(verse: &BibleAreaVerse, now_ms: f64) -> bool {
    now_ms - verse.shown_at_ms < BIBLE_AREA_TTL_MS
}

/// `incoming` replaces `current`: a wall verse always does; a detected one
/// only where no verse is on the wall now (nothing, an expired verse, a
/// cleared wall's verse or an earlier detection).
/// An incoming verse already past its 5 min (a wall verse read back after a
/// reconnect, shown long ago) never takes the place.
pub fn takes_place(
    current: Option<&BibleAreaVerse>,
    incoming: &BibleAreaVerse,
    now_ms: f64,
) -> bool {
    if !verse_is_current(incoming, now_ms) {
        return false;
    }
    match (incoming.source, current) {
        (VerseSource::Wall | VerseSource::WallCleared, _) | (_, None) => true,
        (VerseSource::Detected, Some(held)) => {
            held.source != VerseSource::Wall || !verse_is_current(held, now_ms)
        }
    }
}

/// When an answer of `GET /bible/active-slide` (on load / reconnect) counts
/// as shown: its own `triggered_at`, never in the future of this clock (a
/// verse shown two hours ago is not news for five more minutes).
pub fn fetched_shown_at(triggered_at_ms: f64, now_ms: f64) -> f64 {
    triggered_at_ms.min(now_ms)
}

/// The Bible text size (px, before the A−/A+ scale): 28 px for a short
/// verse down to 22 px for a long range (spec §8.2 "Bible 22–28 px
/// auto-fit"); the area scrolls past that.
pub fn bible_text_px(chars: usize) -> f64 {
    const LONG: usize = 420;
    const SHORT: usize = 120;
    if chars <= SHORT {
        return 28.0;
    }
    if chars >= LONG {
        return 22.0;
    }
    let share = (chars - SHORT) as f64 / (LONG - SHORT) as f64;
    28.0 - 6.0 * share
}

/// The TV shows a tip this long after it was sent (spec §8.3, a TV-side
/// filter: the server list is shared with the tablet).
pub const TV_TIP_MAX_AGE_MS: f64 = 5.0 * 60.0 * 1_000.0;
/// Tips on the TV at most.
pub const TV_TIPS: usize = 2;
/// Closed sentences on the TV (+ the open one = spec §8.3 "last 2–3").
pub const TV_SENTENCES: usize = 2;

/// The TV's tips: the newest [`TV_TIPS`] of the active list (newest first,
/// as the server sends it) sent less than five minutes ago.
pub fn tv_tips(tips: &[TipDto], now_ms: f64) -> Vec<TipDto> {
    tips.iter()
        .filter(|tip| now_ms - (tip.created_at.timestamp_millis() as f64) < TV_TIP_MAX_AGE_MS)
        .take(TV_TIPS)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn tip(id: i64, minute: u32) -> TipDto {
        TipDto {
            id,
            service_date: "2026-11-29".into(),
            source_term: Some("atonement".into()),
            target_term: Some("zmierenie".into()),
            note: None,
            sender_name: "Peter".into(),
            created_at: Utc
                .with_ymd_and_hms(2026, 11, 29, 9, minute, 0)
                .single()
                .unwrap(),
            dismissed_at: None,
        }
    }

    #[test]
    fn the_tv_shows_the_newest_two_tips_younger_than_five_minutes() {
        let now = Utc
            .with_ymd_and_hms(2026, 11, 29, 9, 10, 0)
            .single()
            .unwrap()
            .timestamp_millis() as f64;
        let tips = [tip(4, 9), tip(3, 8), tip(2, 7), tip(1, 2)];
        let ids: Vec<i64> = tv_tips(&tips, now).iter().map(|t| t.id).collect();
        assert_eq!(ids, [4, 3]);
        let old = [tip(2, 5), tip(1, 2)];
        let ids: Vec<i64> = tv_tips(&old, now).iter().map(|t| t.id).collect();
        assert!(ids.is_empty(), "five minutes old is gone: {ids:?}");
    }

    fn verse(source: VerseSource, shown_at_ms: f64) -> BibleAreaVerse {
        BibleAreaVerse {
            reference: "Rimanom 8:37 (SEB)".into(),
            text: "Ale v tomto všetkom slávne víťazíme.".into(),
            source,
            shown_at_ms,
            note: None,
        }
    }

    #[test]
    fn the_scale_steps_through_its_list_and_stops_at_the_ends() {
        assert_eq!(step_text_scale(1.0, true), 1.15);
        assert_eq!(step_text_scale(1.0, false), 0.9);
        assert_eq!(step_text_scale(2.0, true), 2.0);
        assert_eq!(step_text_scale(0.8, false), 0.8);
        assert!(!can_step(2.0, true));
        assert!(can_step(2.0, false));
        assert!(!can_step(0.8, false));
        assert_eq!(
            step_text_scale(1.07, true),
            1.15,
            "an unknown value steps from 1"
        );
    }

    #[test]
    fn a_stored_scale_is_read_only_when_it_is_one_of_the_steps() {
        assert_eq!(parse_text_scale(Some("1.3")), 1.3);
        assert_eq!(parse_text_scale(Some(" 0.8 ")), 0.8);
        assert_eq!(parse_text_scale(Some("7")), DEFAULT_TEXT_SCALE);
        assert_eq!(parse_text_scale(Some("big")), DEFAULT_TEXT_SCALE);
        assert_eq!(parse_text_scale(None), DEFAULT_TEXT_SCALE);
    }

    #[test]
    fn the_wall_beats_a_detected_reference_until_it_is_cleared_or_old() {
        let wall = verse(VerseSource::Wall, 1_000.0);
        let heard = verse(VerseSource::Detected, 2_000.0);
        assert!(takes_place(None, &heard, 2_000.0));
        assert!(!takes_place(Some(&wall), &heard, 2_000.0));
        let late = verse(VerseSource::Detected, 1_000.0 + BIBLE_AREA_TTL_MS);
        assert!(
            takes_place(Some(&wall), &late, 1_000.0 + BIBLE_AREA_TTL_MS),
            "after five minutes the wall verse is gone"
        );
        let cleared = verse(VerseSource::WallCleared, 1_000.0);
        assert!(takes_place(Some(&cleared), &heard, 2_000.0));
        let detected = verse(VerseSource::Detected, 1_000.0);
        assert!(takes_place(Some(&detected), &heard, 2_000.0));
        let new_wall = verse(VerseSource::Wall, 2_000.0);
        assert!(takes_place(Some(&detected), &new_wall, 2_000.0));
        assert!(takes_place(Some(&wall), &new_wall, 2_000.0));
    }

    #[test]
    fn an_old_wall_verse_read_back_never_replaces_a_current_one() {
        let now = 10.0 * BIBLE_AREA_TTL_MS;
        let detected = verse(VerseSource::Detected, now - 1_000.0);
        let read_back = verse(VerseSource::Wall, now - 2.0 * BIBLE_AREA_TTL_MS);
        assert!(!takes_place(Some(&detected), &read_back, now));
        assert!(
            !takes_place(None, &read_back, now),
            "nor fills an empty area"
        );
    }

    #[test]
    fn a_cleared_wall_demotes_only_a_wall_verse() {
        let mut held = Some(verse(VerseSource::Wall, 1_000.0));
        demote_wall(&mut held);
        assert_eq!(
            held.as_ref().map(|v| v.source),
            Some(VerseSource::WallCleared)
        );
        let mut detected = Some(verse(VerseSource::Detected, 1_000.0));
        demote_wall(&mut detected);
        assert_eq!(
            detected.as_ref().map(|v| v.source),
            Some(VerseSource::Detected)
        );
        let mut empty = None;
        demote_wall(&mut empty);
        assert!(empty.is_none());
    }

    #[test]
    fn a_verse_stays_five_minutes() {
        let wall = verse(VerseSource::Wall, 10_000.0);
        assert!(verse_is_current(&wall, 10_000.0 + BIBLE_AREA_TTL_MS - 1.0));
        assert!(!verse_is_current(&wall, 10_000.0 + BIBLE_AREA_TTL_MS));
        assert_eq!(fetched_shown_at(5_000.0, 9_000.0), 5_000.0);
        assert_eq!(
            fetched_shown_at(12_000.0, 9_000.0),
            9_000.0,
            "a server clock ahead never makes it last longer"
        );
    }

    #[test]
    fn the_bible_text_shrinks_with_its_length_between_28_and_22_px() {
        assert_eq!(bible_text_px(40), 28.0);
        assert_eq!(bible_text_px(120), 28.0);
        assert_eq!(bible_text_px(270), 25.0);
        assert_eq!(bible_text_px(420), 22.0);
        assert_eq!(bible_text_px(2_000), 22.0);
        assert_eq!(VerseSource::WallCleared.as_str(), "wall-cleared");
    }
}
