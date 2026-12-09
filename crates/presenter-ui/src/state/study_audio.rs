//! The read-aloud player's pure half (#1051): which verse is being read, where
//! ⏮ / ⏭ go, the labels, what the reader keeps per device. No DOM.

use std::collections::BTreeMap;

use crate::api::study_audio::{AudioConfig, AudioVoice, VerseStart};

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

/// `2:34` (minutes:seconds; a negative or unknown time is 0:00).
pub fn clock(seconds: f64) -> String {
    let whole = if seconds.is_finite() && seconds > 0.0 {
        seconds.floor() as u64
    } else {
        0
    };
    format!("{}:{:02}", whole / 60, whole % 60)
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
pub fn voices_for<'a>(config: &'a AudioConfig, language: &str) -> &'a [AudioVoice] {
    config.voices.get(language).map_or(&[], Vec::as_slice)
}

/// The voice the reader chose for this translation, if it is still on offer.
pub fn chosen_voice(
    config: &AudioConfig,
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
    config: Option<&Result<AudioConfig, String>>,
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

/// The 🎧 in the reader's header (approved mockup, owner bounce 09.12.2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderListen {
    /// This translation is never read here (no key, the NLT, no voice): no
    /// button at all, no dead one.
    Hidden,
    /// The settings (or their retry after a failed read), the translations or
    /// the chapter are still coming: shown, disabled.
    Waiting,
    /// A tap reads the chapter from verse 1.
    Ready,
}

/// What the header's 🎧 is for the translation on screen. `language`: `None`
/// while the translations are still coming; `settled`: the chapter on screen
/// is the one the route names.
pub fn header_listen(
    config: Option<&Result<AudioConfig, String>>,
    translation: &str,
    language: Option<&str>,
    settled: bool,
) -> HeaderListen {
    if translation == REMOTE_TRANSLATION {
        return HeaderListen::Hidden;
    }
    let config = match config {
        // A failed read is asked again (`audio::load_config`): shown, disabled.
        None | Some(Err(_)) => return HeaderListen::Waiting,
        Some(Ok(config)) if !config.enabled => return HeaderListen::Hidden,
        Some(Ok(config)) => config,
    };
    let Some(language) = language else {
        return HeaderListen::Waiting;
    };
    if voices_for(config, language).is_empty() {
        HeaderListen::Hidden
    } else if settled {
        HeaderListen::Ready
    } else {
        HeaderListen::Waiting
    }
}

/// The verse starts as percentages of the file, for the ticks of the bar.
pub fn ticks(verses: &[VerseStart], duration: f64) -> Vec<f64> {
    if duration <= 0.0 {
        return Vec::new();
    }
    verses
        .iter()
        .skip(1)
        .map(|verse| (verse.start / duration * 100.0).clamp(0.0, 100.0))
        .collect()
}

/// How far through the file, 0–100.
pub fn percent(time: f64, duration: f64) -> f64 {
    if duration > 0.0 && time.is_finite() {
        (time / duration * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts() -> Vec<VerseStart> {
        [(1, 0.0), (2, 4.0), (4, 9.0), (5, 15.0)]
            .into_iter()
            .map(|(verse, start)| VerseStart { verse, start })
            .collect()
    }

    fn config(enabled: bool) -> AudioConfig {
        let mut voices = BTreeMap::new();
        voices.insert(
            "sk".to_string(),
            vec![
                AudioVoice {
                    name: "Adrian".into(),
                    label: "Adrian".into(),
                },
                AudioVoice {
                    name: "Iris".into(),
                    label: "Iris".into(),
                },
            ],
        );
        AudioConfig {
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
        assert_eq!(clock(154.9), "2:34");
        assert_eq!(clock(-1.0), "0:00");
        assert_eq!(clock(f64::NAN), "0:00");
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
    fn the_header_button_shows_only_where_it_can_read() {
        let on = Ok(config(true));
        let off = Ok(config(false));
        let failed: Result<AudioConfig, String> = Err("x".into());
        let ready = header_listen(Some(&on), "slk-seb", Some("sk"), true);
        assert_eq!(ready, HeaderListen::Ready);
        // Still coming: shown, disabled.
        assert_eq!(
            header_listen(Some(&on), "slk-seb", Some("sk"), false),
            HeaderListen::Waiting
        );
        assert_eq!(
            header_listen(None, "slk-seb", Some("sk"), true),
            HeaderListen::Waiting
        );
        assert_eq!(
            header_listen(Some(&on), "slk-seb", None, true),
            HeaderListen::Waiting
        );
        // Never read here: no button.
        assert_eq!(
            header_listen(Some(&off), "slk-seb", Some("sk"), true),
            HeaderListen::Hidden
        );
        // A failed settings read is asked again: the button waits, it does not go.
        assert_eq!(
            header_listen(Some(&failed), "slk-seb", Some("sk"), true),
            HeaderListen::Waiting
        );
        assert_eq!(
            header_listen(Some(&on), "eng-kjv", Some("en"), true),
            HeaderListen::Hidden
        );
        assert_eq!(
            header_listen(Some(&on), REMOTE_TRANSLATION, Some("en"), true),
            HeaderListen::Hidden
        );
        assert_eq!(
            header_listen(None, REMOTE_TRANSLATION, None, false),
            HeaderListen::Hidden
        );
    }

    #[test]
    fn the_bar_has_a_tick_per_verse_after_the_first() {
        assert_eq!(ticks(&starts(), 20.0), vec![20.0, 45.0, 75.0]);
        assert!(ticks(&starts(), 0.0).is_empty());
        assert_eq!(percent(5.0, 20.0), 25.0);
        assert_eq!(percent(30.0, 20.0), 100.0);
        assert_eq!(percent(1.0, 0.0), 0.0);
    }
}
