//! Pure rules of the interpreter display's C5a controls (#852 spec §8.2;
//! the wall-driven Bible area went with #1042), host-tested with `cargo test --lib` in
//! `crates/presenter-ui`. No clock and no DOM: the callers pass `now_ms`.

use presenter_core::interpreter_tips::TipDto;

/// The A− / A+ steps (a factor on every text size of the page).
pub const TEXT_SCALES: [f64; 8] = [0.8, 0.9, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0];
/// The scale without a stored choice.
pub const DEFAULT_TEXT_SCALE: f64 = 1.0;
/// From this scale on a row of the list of places is laid out differently.
pub const LARGE_LETTERS: f64 = 1.5;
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
}
