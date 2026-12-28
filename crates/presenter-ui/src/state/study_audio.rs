//! The read-aloud player's pure half (#1051): which verse is being read, where
//! ⏮ / ⏭ go, the labels, what the reader keeps per device. No DOM.

use std::collections::BTreeMap;

use presenter_api::study::audio::{Audio, VerseStart, Voice};

/// The NLT is fetched on demand and never stored, so it is never read aloud.
pub const REMOTE_TRANSLATION: &str = "eng-nlt";
pub const NOT_CONFIGURED: &str = "Čítanie nahlas nie je nastavené";
pub const NO_VOICE: &str = "Pre tento preklad čítanie nahlas nie je";
pub const NOT_LOADED: &str = "Čítanie nahlas sa nepodarilo načítať";

/// The speeds on offer (`playbackRate`: no new recording).
pub const SPEEDS: [f64; 4] = [0.8, 1.0, 1.2, 1.5];
pub const DEFAULT_SPEED: f64 = 1.0;
/// A verse starts this much before its stamp, so the highlight is never late.
const LEAD_SECONDS: f64 = 0.05;
/// ⏮ in the first seconds of a verse goes to the verse before it.
const RESTART_SECONDS: f64 = 1.5;

/// localStorage: the voice per translation (JSON map), the speed, whether the
/// next chapter follows.
pub const KEY_VOICES: &str = "study.audioVoices";
pub const KEY_SPEED: &str = "study.audioSpeed";
pub const KEY_CONTINUE: &str = "study.audioContinue";

/// The verse read at `time` (seconds): the last that started.
pub fn verse_at(verses: &[VerseStart], time: f64) -> Option<u16> {
    verses
        .iter()
        .take_while(|verse| verse.start <= time + LEAD_SECONDS)
        .last()
        .or_else(|| verses.first())
        .map(|verse| verse.verse)
}

/// Where reading from `verse` starts: that verse, else the next one there is
/// (a verse with no text has no stamp), else the start.
pub fn start_of(verses: &[VerseStart], verse: u16) -> f64 {
    verses
        .iter()
        .find(|v| v.verse >= verse)
        .map_or(0.0, |v| v.start)
}

/// ⏮ (`-1`) / ⏭ (`1`) from `time`: a verse's start, `None` past the last verse.
/// ⏮ a moment into a verse goes back to its start, at once to the one before.
pub fn step(verses: &[VerseStart], time: f64, direction: i32) -> Option<f64> {
    let index = verses
        .iter()
        .rposition(|verse| verse.start <= time + LEAD_SECONDS)
        .unwrap_or(0);
    if direction > 0 {
        return verses.get(index + 1).map(|verse| verse.start);
    }
    let current = verses.get(index)?;
    if time - current.start > RESTART_SECONDS || index == 0 {
        Some(current.start)
    } else {
        verses.get(index - 1).map(|verse| verse.start)
    }
}

/// "verš 2 z 18": the verse's place among the read ones.
pub fn position_text(verses: &[VerseStart], verse: Option<u16>) -> String {
    let index = verse.and_then(|n| verses.iter().position(|v| v.verse == n));
    match (index, verses.last()) {
        (Some(index), Some(last)) => format!("verš {} z {}", verses[index].verse, last.verse),
        _ => String::new(),
    }
}

/// `1,0×`.
pub fn speed_label(speed: f64) -> String {
    format!("{speed:.1}×").replace('.', ",")
}

/// A stored speed, if it is one on offer.
pub fn parse_speed(stored: Option<&str>) -> f64 {
    stored
        .and_then(|raw| raw.parse::<f64>().ok())
        .filter(|speed| SPEEDS.iter().any(|s| (s - speed).abs() < 1e-9))
        .unwrap_or(DEFAULT_SPEED)
}

/// The next chapter follows unless the reader turned it off.
pub fn parse_continue(stored: Option<&str>) -> bool {
    stored != Some("0")
}

pub fn parse_voices(stored: Option<&str>) -> BTreeMap<String, String> {
    stored
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

pub fn voices_text(voices: &BTreeMap<String, String>) -> String {
    serde_json::to_string(voices).unwrap_or_default()
}

/// The voices on offer for a translation's language.
pub fn voices_for<'a>(config: &'a Audio, language: &str) -> &'a [Voice] {
    config.voices.get(language).map_or(&[], Vec::as_slice)
}

/// The voice the reader chose for this translation, if it is still on offer.
pub fn chosen_voice(
    config: &Audio,
    language: &str,
    stored: &BTreeMap<String, String>,
    translation: &str,
) -> Option<String> {
    let wanted = stored.get(translation)?;
    voices_for(config, language)
        .iter()
        .any(|voice| &voice.name == wanted)
        .then(|| wanted.clone())
}

/// Why "Počúvať" cannot read this translation; `None` = it can. `config`:
/// `None` while it loads, `Some(Err)` when it failed.
pub fn unavailable(
    config: Option<&Result<Audio, String>>,
    translation: &str,
    language: Option<&str>,
) -> Option<String> {
    if translation == REMOTE_TRANSLATION {
        return Some(format!("{NO_VOICE} (NLT sa neukladá)"));
    }
    match config {
        None => Some("Načítavam…".to_string()),
        Some(Err(_)) => Some(NOT_LOADED.to_string()),
        Some(Ok(config)) if !config.enabled => Some(
            config
                .reason
                .clone()
                .unwrap_or_else(|| NOT_CONFIGURED.to_string()),
        ),
        Some(Ok(config)) => match language {
            Some(language) if !voices_for(config, language).is_empty() => None,
            _ => Some(NO_VOICE.to_string()),
        },
    }
}

/// #1067: the length of a plan range's fade in and fade out (seconds of the
/// speakers' clock).
pub const FADE_SECONDS: f64 = 0.06;
/// A range's fade out is scheduled once its end is this near (wall clock):
/// above `timeupdate`'s ~0.25 s spacing, so one update always lands inside.
pub const FADE_ARM_SECONDS: f64 = 0.35;
/// A range that starts playing this near its file's start fades in.
const FADE_IN_WITHIN_SECONDS: f64 = 0.15;

/// Where the range ending with verse `to` stops in its chapter's file: the
/// start of the next verse there is, `None` = the file's end.
pub fn end_of(verses: &[VerseStart], to: u16) -> Option<f64> {
    verses
        .iter()
        .find(|verse| verse.verse > to)
        .map(|verse| verse.start)
}

/// The server's cut of verses `from..=to` of a chapter recording, its own MP3,
/// after the recording `place` of where they are (#1171).
pub fn slice_url(url: &str, from: u16, to: u16, place: Option<&str>) -> String {
    let place = place.map_or_else(String::new, |place| format!("&place={place}"));
    format!("{url}?from={from}&to={to}{place}")
}

/// Where a file being played stands in its chapter's recording (seconds).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FileClock {
    /// The place said before the first verse (#1171).
    pub lead: f64,
    /// Where the first verse of the file starts in the chapter.
    pub start: f64,
}

impl FileClock {
    /// The chapter's time when the file is at `time`: its first verse's start
    /// while the place is being said.
    pub fn chapter_time(self, time: f64) -> f64 {
        self.start + (time - self.lead).max(0.0)
    }

    /// ⏮ (`-1`) / ⏭ (`1`) at `time` of the file while the place is being said, or
    /// a moment after it: the place once more, or its first verse. `None` = a step
    /// between the verses ([`step`]).
    pub fn step_at_place(self, time: f64, direction: i32) -> Option<f64> {
        if direction > 0 {
            (time < self.lead).then_some(self.lead)
        } else {
            (self.lead > 0.0 && time < self.lead + RESTART_SECONDS).then_some(0.0)
        }
    }

    /// Where the file has the chapter's `at`; `None` = before its first verse.
    pub fn file_time(self, at: f64) -> Option<f64> {
        (at + 1e-6 >= self.start).then_some(at - self.start + self.lead)
    }
}

/// The verse read at `time` (the chapter's clock) inside a range ending with
/// verse `to`: never a verse after it, even within the highlight's lead.
pub fn verse_in_range(verses: &[VerseStart], time: f64, to: Option<u16>) -> Option<u16> {
    match to {
        None => verse_at(verses, time),
        Some(to) => {
            let held: Vec<VerseStart> = verses.iter().copied().filter(|v| v.verse <= to).collect();
            verse_at(&held, time).or_else(|| verse_at(verses, time))
        }
    }
}

/// Does a play starting at `time` (the file's clock) fade in? Only a range's
/// start: a resume mid-range, or the reader's whole chapter, is at full gain.
pub fn fade_in_needed(ranged: bool, time: f64) -> bool {
    ranged && time < FADE_IN_WITHIN_SECONDS
}

/// The fade out of a range ending `wall` seconds after `now` (the speakers'
/// clock): (begin, end), never before `now`.
pub fn fade_out_window(now: f64, wall: f64) -> (f64, f64) {
    let end = now + wall.max(0.0);
    ((end - FADE_SECONDS).max(now), end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_starts_with_its_place_is_read_on_the_chapters_clock() {
        // Verse 4 starts at 9 s in the chapter; the voice says the place for 3 s.
        let clock = FileClock {
            lead: 3.0,
            start: 9.0,
        };
        let verse = |time| verse_in_range(&starts(), clock.chapter_time(time), Some(5));
        assert_eq!([0.0, 2.9, 3.0].map(verse), [Some(4); 3], "its first verse");
        assert_eq!(verse(9.0), Some(5));
        assert_eq!(clock.file_time(15.0), Some(9.0));
        assert_eq!(clock.file_time(9.0), Some(3.0), "after the place");
        assert_eq!(clock.file_time(4.0), None, "not in this file");
        // ⏮ says the place again, ⏭ goes to the first verse.
        assert_eq!(clock.step_at_place(1.0, -1), Some(0.0));
        assert_eq!(clock.step_at_place(1.0, 1), Some(3.0));
        assert_eq!(clock.step_at_place(4.0, -1), Some(0.0), "just after it");
        assert_eq!(clock.step_at_place(4.0, 1), None);
        assert_eq!(clock.step_at_place(5.0, -1), None);
        let silent = FileClock {
            lead: 0.0,
            start: 9.0,
        };
        assert_eq!(silent.step_at_place(0.0, -1), None, "no place is said");
        assert_eq!(silent.step_at_place(0.0, 1), None);
        let whole = FileClock::default();
        assert_eq!(
            (whole.chapter_time(4.0), whole.file_time(4.0)),
            (4.0, Some(4.0))
        );
    }

    fn starts() -> Vec<VerseStart> {
        [(1, 0.0), (2, 4.0), (4, 9.0), (5, 15.0)]
            .into_iter()
            .map(|(verse, start)| VerseStart { verse, start })
            .collect()
    }

    fn config(enabled: bool) -> Audio {
        let mut voices = BTreeMap::new();
        voices.insert(
            "sk".to_string(),
            vec![
                Voice {
                    name: "Adrian".into(),
                    label: "Adrian".into(),
                },
                Voice {
                    name: "Iris".into(),
                    label: "Iris".into(),
                },
            ],
        );
        Audio {
            enabled,
            reason: (!enabled).then(|| NOT_CONFIGURED.to_string()),
            voices: if enabled { voices } else { BTreeMap::new() },
            used_characters: 0,
            monthly_characters: 1_000_000,
        }
    }

    #[test]
    fn the_verse_read_is_the_last_that_started() {
        let verses = starts();
        assert_eq!(verse_at(&verses, 0.0), Some(1));
        assert_eq!(verse_at(&verses, 3.9), Some(1));
        assert_eq!(verse_at(&verses, 3.96), Some(2));
        assert_eq!(verse_at(&verses, 12.0), Some(4));
        assert_eq!(verse_at(&verses, 99.0), Some(5));
        assert_eq!(verse_at(&[], 1.0), None);
    }

    #[test]
    fn reading_from_a_verse_without_a_stamp_starts_at_the_next() {
        let verses = starts();
        assert_eq!(start_of(&verses, 2), 4.0);
        assert_eq!(start_of(&verses, 3), 9.0);
        assert_eq!(start_of(&verses, 1), 0.0);
        assert_eq!(start_of(&verses, 40), 0.0);
    }

    #[test]
    fn steps_go_verse_by_verse() {
        let verses = starts();
        assert_eq!(step(&verses, 5.0, 1), Some(9.0));
        assert_eq!(step(&verses, 16.0, 1), None);
        // A moment into verse 2: back to verse 1; later: verse 2's start.
        assert_eq!(step(&verses, 4.5, -1), Some(0.0));
        assert_eq!(step(&verses, 7.0, -1), Some(4.0));
        assert_eq!(step(&verses, 0.5, -1), Some(0.0));
    }

    #[test]
    fn labels_read_like_the_mockup() {
        assert_eq!(position_text(&starts(), Some(2)), "verš 2 z 5");
        assert_eq!(position_text(&starts(), None), "");
        assert_eq!(speed_label(1.0), "1,0×");
        assert_eq!(speed_label(1.5), "1,5×");
    }

    #[test]
    fn stored_choices_are_checked() {
        assert_eq!(parse_speed(Some("1.2")), 1.2);
        assert_eq!(parse_speed(Some("3")), DEFAULT_SPEED);
        assert_eq!(parse_speed(None), DEFAULT_SPEED);
        assert!(parse_continue(None));
        assert!(!parse_continue(Some("0")));
        let mut stored = parse_voices(Some(r#"{"slk-seb":"Iris","slk-roh":"gone"}"#));
        assert_eq!(
            chosen_voice(&config(true), "sk", &stored, "slk-seb").as_deref(),
            Some("Iris")
        );
        assert_eq!(chosen_voice(&config(true), "sk", &stored, "slk-roh"), None);
        stored.insert("eng-kjv".into(), "x".into());
        assert_eq!(parse_voices(Some(&voices_text(&stored))), stored);
        assert!(parse_voices(Some("not json")).is_empty());
    }

    #[test]
    fn the_button_says_why_it_cannot_read() {
        let on = Ok(config(true));
        let off = Ok(config(false));
        assert_eq!(unavailable(Some(&on), "slk-seb", Some("sk")), None);
        assert_eq!(
            unavailable(Some(&off), "slk-seb", Some("sk")).as_deref(),
            Some(NOT_CONFIGURED)
        );
        assert_eq!(
            unavailable(Some(&on), "eng-kjv", Some("en")).as_deref(),
            Some(NO_VOICE)
        );
        assert!(unavailable(Some(&on), REMOTE_TRANSLATION, Some("en"))
            .unwrap()
            .contains("NLT"));
        assert_eq!(
            unavailable(Some(&Err("x".into())), "slk-seb", Some("sk")).as_deref(),
            Some(NOT_LOADED)
        );
        assert!(unavailable(None, "slk-seb", Some("sk")).is_some());
    }

    #[test]
    fn a_range_ends_where_the_next_verse_starts_or_at_the_file_end() {
        // Verse 3 has no recording of its own: a range to 2 or 3 runs to verse 4.
        assert_eq!(end_of(&starts(), 1), Some(4.0));
        assert_eq!(end_of(&starts(), 2), Some(9.0));
        assert_eq!(end_of(&starts(), 3), Some(9.0));
        assert_eq!(end_of(&starts(), 5), None);
        assert_eq!(slice_url("/f/k.mp3", 9, 14, None), "/f/k.mp3?from=9&to=14");
        assert_eq!(
            slice_url("/f/k.mp3", 9, 14, Some("p")),
            "/f/k.mp3?from=9&to=14&place=p"
        );
    }

    #[test]
    fn a_range_never_shows_the_verse_after_it() {
        // 8.97 s is within the highlight's lead of verse 4 (9.0 s).
        assert_eq!(verse_at(&starts(), 8.97), Some(4));
        assert_eq!(verse_in_range(&starts(), 8.97, Some(2)), Some(2));
        assert_eq!(verse_in_range(&starts(), 8.97, None), Some(4));
        assert_eq!(verse_in_range(&starts(), 0.0, Some(1)), Some(1));
    }

    #[test]
    fn a_range_fades_in_at_its_start_and_out_into_its_end() {
        assert!(fade_in_needed(true, 0.0));
        assert!(
            !fade_in_needed(true, 2.0),
            "a resume mid-range is at full gain"
        );
        assert!(
            !fade_in_needed(false, 0.0),
            "the reader's chapter never fades"
        );
        assert_eq!(
            fade_out_window(10.0, 0.3),
            (10.0 + 0.3 - FADE_SECONDS, 10.3)
        );
        // Already closer than the fade: it starts now and still ends with the file.
        assert_eq!(fade_out_window(10.0, 0.02), (10.0, 10.02));
        assert_eq!(fade_out_window(10.0, -1.0), (10.0, 10.0));
    }
}
