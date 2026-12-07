//! The interpreter's Bible places and his own reader (#1042, mockup v1
//! @47aeea92, ROZHODNUTÉ 6.12.2026): the pure half, host-tested. The places
//! come from the server (`LiveEvent::InterpreterPlaces`, only what the GUEST
//! said); what he reads is THIS device's state — the wall, the operator and
//! a new place never change it, only his own tap does.

use presenter_core::bible::sermon::translation_short_code;
use presenter_core::listen::places::PlaceDto;
use presenter_core::BibleTranslation;

/// Places always in view on the list; older ones are dimmed below them.
pub const PLACES_IN_VIEW: usize = 3;
/// A place heard this recently reads "teraz".
const NOW_MS: f64 = 15_000.0;

/// "teraz", "pred 40 s", "pred 2 min", "pred 1 h 05 min": how long ago a
/// place was heard (a clock ahead of the server reads "teraz").
pub fn heard_ago(heard_at_ms: f64, now_ms: f64) -> String {
    let age = now_ms - heard_at_ms;
    if age < NOW_MS {
        return "teraz".to_string();
    }
    let seconds = (age / 1_000.0).floor() as u64;
    if seconds < 60 {
        return format!("pred {seconds} s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("pred {minutes} min");
    }
    format!("pred {} h {:02} min", minutes / 60, minutes % 60)
}

/// The place's translation tag, or `None` = "preklad nepovedal".
pub fn named_translation(place: &PlaceDto) -> Option<String> {
    place.translation.clone().filter(|t| !t.trim().is_empty())
}

/// The cited verses (`None` for a whole chapter).
pub fn cited(place: &PlaceDto) -> Option<(u16, u16)> {
    place
        .verse_start
        .map(|first| (first, place.verse_end.unwrap_or(first).max(first)))
}

/// The reader's line under its title: "citované 38-49 · hosť čítal z NIV".
pub fn reader_subtitle(
    place_chapter: u16,
    chapter: u16,
    cited: Option<(u16, u16)>,
    translation: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    if chapter == place_chapter {
        match cited {
            Some((first, last)) if last > first => parts.push(format!("citované {first}-{last}")),
            Some((first, _)) => parts.push(format!("citované {first}")),
            None => parts.push("celá kapitola".to_string()),
        }
    } else {
        parts.push("iná kapitola ako citovaná".to_string());
    }
    if let Some(name) = translation {
        parts.push(format!("hosť čítal z {name}"));
    }
    parts.join(" · ")
}

/// The chip text of an installed translation ("slk-seb" → "SEB").
pub fn translation_chip(code: &str) -> String {
    translation_short_code(code)
}

/// What the interpreter reads: a chapter of a translation, opened from a
/// place. Kept after he goes back to the list, so "Späť" returns him to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub place_id: u64,
    /// The place's label and the chapter it cites.
    pub place_label: String,
    pub place_chapter: u16,
    pub cited: Option<(u16, u16)>,
    pub guest_translation: Option<String>,
    pub book_code: String,
    pub chapter: u16,
    /// The translation HE reads in (the main one until he switches).
    pub translation: String,
    /// The server's main translation (the place's label is named in it).
    pub main_translation: String,
    /// The verse to bring into view when the chapter is on screen.
    pub land_on: Option<u16>,
    /// The verse at the top when he left (for "Späť").
    pub left_at: Option<u16>,
}

impl Reading {
    /// Open a place: its chapter in the main translation, at its first verse.
    pub fn open(place: &PlaceDto) -> Self {
        let cited = cited(place);
        Self {
            place_id: place.id,
            place_label: place.label.clone(),
            place_chapter: place.chapter,
            cited,
            guest_translation: named_translation(place),
            book_code: place.book_code.clone(),
            chapter: place.chapter,
            translation: place.translation_code.clone(),
            main_translation: place.translation_code.clone(),
            land_on: cited.map(|(first, _)| first),
            left_at: None,
        }
    }

    /// Back to the place he was reading: where he left it.
    pub fn resume(&self) -> Self {
        Self {
            land_on: self.left_at.or(self.land_on),
            ..self.clone()
        }
    }

    /// Another chapter (◀ / ▶): from its top.
    pub fn at_chapter(&self, book_code: &str, chapter: u16) -> Self {
        Self {
            book_code: book_code.to_string(),
            chapter,
            land_on: None,
            left_at: None,
            ..self.clone()
        }
    }

    /// Another translation, same place: the verse in view stays.
    pub fn in_translation(&self, translation: &str, verse_in_view: Option<u16>) -> Self {
        Self {
            translation: translation.to_string(),
            land_on: verse_in_view.or(self.land_on),
            ..self.clone()
        }
    }

    /// A verse of the open chapter is one the guest cited.
    pub fn is_cited(&self, verse: u16) -> bool {
        self.chapter == self.place_chapter
            && self
                .cited
                .is_some_and(|(first, last)| (first..=last).contains(&verse))
    }

    /// What makes the reader read or land again: the chapter and the verse
    /// to land on (`left_at` alone — "‹ Miesta" — moves nothing).
    pub fn target(&self) -> (String, Option<u16>) {
        (self.key(), self.land_on)
    }

    /// The chapter key the settle marker carries: `slk-seb:LUK.24`.
    pub fn key(&self) -> String {
        format!("{}:{}.{}", self.translation, self.book_code, self.chapter)
    }
}

/// The installed translations for his chips: the main one first, the rest
/// in the server's order.
pub fn main_first(mut translations: Vec<BibleTranslation>, main: &str) -> Vec<BibleTranslation> {
    if let Some(at) = translations.iter().position(|t| t.code == main) {
        let first = translations.remove(at);
        translations.insert(0, first);
    }
    translations
}

/// The newest place, while he reads something else, when it is new since he
/// opened the reader (`seen` = the newest place then: id + time heard).
pub fn new_place_banner<'a>(
    items: &'a [PlaceDto],
    reading_place: u64,
    seen: Option<(u64, i64)>,
) -> Option<&'a PlaceDto> {
    let newest = items.first()?;
    let key = (newest.id, newest.heard_at.timestamp_millis());
    (newest.id != reading_place && Some(key) != seen && !newest.open).then_some(newest)
}

/// The newest place's key (id + time heard), what the reader "saw".
pub fn newest_key(items: &[PlaceDto]) -> Option<(u64, i64)> {
    items
        .first()
        .map(|place| (place.id, place.heard_at.timestamp_millis()))
}

/// The verse whose top is the first at or below `scroll_top` (+ 2 px) among
/// `(verse, offset_top)` in order: the verse at the top of the reader.
pub fn verse_at_top(verses: &[(u16, f64)], scroll_top: f64) -> Option<u16> {
    verses
        .iter()
        .find(|(_, top)| *top + 2.0 >= scroll_top)
        .or(verses.last())
        .map(|(verse, _)| *verse)
}

/// One place's words in the transcript: (mic id, the words as transcribed).
pub type PlaceWords = (String, String);

/// The words every place was said with, per mic, once each — what the
/// transcript underlines (mockup v1 screen 1). A list without the words (an
/// older server) underlines nothing.
pub fn place_words(items: &[PlaceDto]) -> Vec<PlaceWords> {
    let mut words: Vec<PlaceWords> = Vec::new();
    for place in items {
        for said in place.said.iter().map(|said| said.trim()) {
            if said.is_empty() || words.iter().any(|(m, s)| *m == place.mic_id && s == said) {
                continue;
            }
            words.push((place.mic_id.clone(), said.to_string()));
        }
    }
    words
}

/// `text` of `mic` cut into runs, `true` = the words of a place said on
/// that mic (every occurrence, overlaps merged); one unmarked run without any.
pub fn mark_runs(text: &str, mic: &str, words: &[PlaceWords]) -> Vec<(String, bool)> {
    let mut spans: Vec<(usize, usize)> = words
        .iter()
        .filter(|(m, said)| m == mic && !said.is_empty())
        .flat_map(|(_, said)| {
            text.match_indices(said.as_str())
                .map(|(at, found)| (at, at + found.len()))
        })
        .collect();
    spans.sort_unstable();
    let mut runs = Vec::new();
    let mut done = 0;
    let mut open: Option<(usize, usize)> = None;
    for (start, end) in spans {
        match open {
            Some((_, last)) if start <= last => {
                open = open.map(|(first, _)| (first, end.max(last)))
            }
            _ => {
                if let Some((first, last)) = open.take() {
                    push_runs(&mut runs, text, &mut done, first, last);
                }
                open = Some((start, end));
            }
        }
    }
    if let Some((first, last)) = open {
        push_runs(&mut runs, text, &mut done, first, last);
    }
    if done < text.len() || runs.is_empty() {
        runs.push((text[done..].to_string(), false));
    }
    runs
}

fn push_runs(
    runs: &mut Vec<(String, bool)>,
    text: &str,
    done: &mut usize,
    start: usize,
    end: usize,
) {
    if start > *done {
        runs.push((text[*done..start].to_string(), false));
    }
    runs.push((text[start..end].to_string(), true));
    *done = end;
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn marked(runs: &[(String, bool)]) -> Vec<&str> {
        runs.iter()
            .filter(|(_, mark)| *mark)
            .map(|(text, _)| text.as_str())
            .collect()
    }

    #[test]
    fn the_transcript_underlines_the_words_of_every_place_said_on_that_mic() {
        let luke = PlaceDto {
            said: vec!["Luke chapter 24".to_string(), "from verse 38".to_string()],
            ..place(1, "Lukáš 24:38", Some((38, 38)), 0)
        };
        let romans = PlaceDto {
            said: vec!["Romans 8:28".to_string(), " ".to_string()],
            ..place(2, "Rimanom 8:28", Some((28, 28)), 0)
        };
        let other_mic = PlaceDto {
            said: vec!["John 3:16".to_string()],
            mic_id: "interp".to_string(),
            ..place(3, "Ján 3:16", Some((16, 16)), 0)
        };
        let no_words = place(4, "Izaiáš 40:31", Some((31, 31)), 0);
        let words = place_words(&[luke.clone(), romans, other_mic, no_words, luke]);
        assert_eq!(words.len(), 4, "every wording once per mic, none blank");
        let text = "Turn with me to Luke chapter 24, from verse 38, I'm reading from the NIV.";
        let runs = mark_runs(text, "guest", &words);
        assert_eq!(marked(&runs), ["Luke chapter 24", "from verse 38"]);
        assert_eq!(
            runs.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            text
        );
        // every occurrence, and only the place's own mic
        let twice = "Romans 8:28 and again Romans 8:28 and John 3:16";
        assert_eq!(
            marked(&mark_runs(twice, "guest", &words)),
            ["Romans 8:28", "Romans 8:28"]
        );
        assert!(marked(&mark_runs(twice, "pastor", &words)).is_empty());
        let plain = mark_runs("nothing here", "guest", &words);
        assert_eq!(plain, [("nothing here".to_string(), false)]);
        assert_eq!(mark_runs("", "guest", &words), [(String::new(), false)]);
        let blank = vec![("guest".to_string(), String::new())];
        assert_eq!(
            mark_runs("abc", "guest", &blank),
            [("abc".to_string(), false)],
            "blank words mark nothing"
        );
    }

    #[test]
    fn overlapping_words_make_one_mark() {
        let words = vec![
            ("guest".to_string(), "Luke chapter 24".to_string()),
            ("guest".to_string(), "chapter 24, from verse 38".to_string()),
            ("guest".to_string(), "verse 44".to_string()),
        ];
        let text = "Luke chapter 24, from verse 38 to verse 44 — ľúto, že…";
        let runs = mark_runs(text, "guest", &words);
        assert_eq!(
            marked(&runs),
            ["Luke chapter 24, from verse 38", "verse 44"]
        );
        assert_eq!(
            runs.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            text
        );
    }

    fn place(id: u64, label: &str, verses: Option<(u16, u16)>, seconds: i64) -> PlaceDto {
        PlaceDto {
            id,
            book_code: "LUK".to_string(),
            book_number: 42,
            book: "Lukáš".to_string(),
            chapter: 24,
            verse_start: verses.map(|v| v.0),
            verse_end: verses.map(|v| v.1),
            label: label.to_string(),
            translation_code: "slk-seb".to_string(),
            translation: Some("NIV".to_string()),
            heard: "Luke chapter 24".to_string(),
            said: Vec::new(),
            mic_id: "guest".to_string(),
            numbering_may_differ: false,
            heard_at: Utc.with_ymd_and_hms(2026, 12, 6, 10, 0, 0).unwrap()
                + chrono::Duration::seconds(seconds),
            open: false,
        }
    }

    #[test]
    fn how_long_ago_a_place_was_heard_reads_in_slovak() {
        assert_eq!(heard_ago(0.0, 3_000.0), "teraz");
        assert_eq!(
            heard_ago(10_000.0, 0.0),
            "teraz",
            "a clock behind the server"
        );
        assert_eq!(heard_ago(0.0, 40_500.0), "pred 40 s");
        assert_eq!(heard_ago(0.0, 125_000.0), "pred 2 min");
        assert_eq!(heard_ago(0.0, 3_900_000.0), "pred 1 h 05 min");
    }

    #[test]
    fn opening_a_place_reads_its_chapter_at_the_first_cited_verse() {
        let reading = Reading::open(&place(7, "Lukáš 24:38-49", Some((38, 49)), 0));
        assert_eq!(reading.key(), "slk-seb:LUK.24");
        assert_eq!(reading.land_on, Some(38));
        assert!(reading.is_cited(38) && reading.is_cited(49));
        assert!(!reading.is_cited(37) && !reading.is_cited(50));
        assert_eq!(reading.guest_translation.as_deref(), Some("NIV"));
        // a whole chapter: from its top, nothing highlighted
        let chapter = Reading::open(&place(8, "Lukáš 24", None, 0));
        assert_eq!(chapter.land_on, None);
        assert!(!chapter.is_cited(1));
    }

    #[test]
    fn chapters_translations_and_back_keep_his_place() {
        let reading = Reading::open(&place(7, "Lukáš 24:38-49", Some((38, 49)), 0));
        let next = reading.at_chapter("JHN", 1);
        assert_eq!(
            (next.book_code.as_str(), next.chapter, next.land_on),
            ("JHN", 1, None)
        );
        assert!(!next.is_cited(38), "the citation is Luke 24's");
        let other = reading.in_translation("slk-roh", Some(41));
        assert_eq!(
            (other.translation.as_str(), other.land_on),
            ("slk-roh", Some(41))
        );
        let left = Reading {
            left_at: Some(40),
            ..reading.clone()
        };
        assert_eq!(
            left.resume().land_on,
            Some(40),
            "Späť returns to the verse he left"
        );
        assert_eq!(
            reading.resume().land_on,
            Some(38),
            "never left: the cited verse"
        );
    }

    #[test]
    fn a_new_place_while_reading_shows_a_banner_never_a_jump() {
        let reading_luke = place(7, "Lukáš 24:38", Some((38, 38)), 0);
        let items = vec![reading_luke.clone()];
        let seen = newest_key(&items);
        assert!(new_place_banner(&items, 7, seen).is_none());
        let romans = PlaceDto {
            book_code: "ROM".to_string(),
            label: "Rimanom 5:8".to_string(),
            ..place(9, "", Some((8, 8)), 60)
        };
        let later = vec![romans.clone(), reading_luke.clone()];
        assert_eq!(new_place_banner(&later, 7, seen).map(|p| p.id), Some(9));
        // a guess from the open sentence waits until it settles
        let open = vec![
            PlaceDto {
                open: true,
                ..romans.clone()
            },
            reading_luke,
        ];
        assert!(new_place_banner(&open, 7, seen).is_none());
        // the reading place itself said again is no news
        let again = vec![place(7, "Lukáš 24:38", Some((38, 38)), 90)];
        assert!(new_place_banner(&again, 7, seen).is_none());
        assert!(new_place_banner(&[], 7, seen).is_none());
    }

    #[test]
    fn the_subtitle_names_the_citation_and_the_guests_translation() {
        assert_eq!(
            reader_subtitle(24, 24, Some((38, 49)), Some("NIV")),
            "citované 38-49 · hosť čítal z NIV"
        );
        assert_eq!(reader_subtitle(24, 24, Some((5, 5)), None), "citované 5");
        assert_eq!(reader_subtitle(24, 24, None, None), "celá kapitola");
        assert_eq!(
            reader_subtitle(24, 23, Some((38, 49)), None),
            "iná kapitola ako citovaná"
        );
        assert_eq!(translation_chip("slk-seb"), "SEB");
    }

    #[test]
    fn the_main_translation_comes_first_and_left_at_alone_moves_nothing() {
        let codes =
            |list: Vec<BibleTranslation>| list.into_iter().map(|t| t.code).collect::<Vec<_>>();
        let list = vec![
            BibleTranslation::new("eng-kjv", "KJV", "en"),
            BibleTranslation::new("slk-seb", "SEB", "sk"),
            BibleTranslation::new("slk-roh", "ROH", "sk"),
        ];
        assert_eq!(
            codes(main_first(list.clone(), "slk-seb")),
            ["slk-seb", "eng-kjv", "slk-roh"]
        );
        assert_eq!(
            codes(main_first(list, "xxx")),
            ["eng-kjv", "slk-seb", "slk-roh"]
        );
        let reading = Reading::open(&place(7, "Lukáš 24:38", Some((38, 38)), 0));
        assert_eq!(reading.main_translation, "slk-seb");
        let left = Reading {
            left_at: Some(44),
            ..reading.clone()
        };
        assert_eq!(
            left.target(),
            reading.target(),
            "going back to the list reads nothing"
        );
        assert_ne!(reading.at_chapter("LUK", 23).target(), reading.target());
    }

    #[test]
    fn the_verse_at_the_top_is_read_from_the_offsets() {
        let verses = [(36, 0.0), (37, 60.0), (38, 120.0), (39, 200.0)];
        assert_eq!(verse_at_top(&verses, 0.0), Some(36));
        assert_eq!(verse_at_top(&verses, 118.5), Some(38), "2 px of slack");
        assert_eq!(verse_at_top(&verses, 150.0), Some(39));
        assert_eq!(
            verse_at_top(&verses, 999.0),
            Some(39),
            "past the end: the last"
        );
        assert_eq!(verse_at_top(&[], 0.0), None);
    }
}
