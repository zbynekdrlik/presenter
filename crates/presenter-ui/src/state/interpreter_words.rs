//! Tap-a-word on the interpreter's EN column (#852, owner 07.12 + 08.12.2026):
//! the column stays English only; a tapped word shows, in the right column,
//! the Slovak translation of the SENTENCE it was said in — Soniox's one-way
//! translation that rides on the sentence (`translation`) or on the open
//! sentence (the tail's `translation` so far). The alignment is per sentence,
//! never per word: the card marks the tapped word only in the English
//! sentence, never a Slovak word. Pure, host-tested; the column and the card
//! (`components/interpreter/{transcript,words}.rs`) only wire it up.

use presenter_core::listen::ws::{TranscriptSentence, TranscriptTail};

/// Taps the card keeps (the newest large, the older ones below).
pub const MAX_TAPS: usize = 3;

/// One tap: the word, where it was said, and the English sentence then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TappedWord {
    /// Increasing per page: the `<For>` key.
    pub key: u64,
    /// The whole word (a tapped span may be a piece of it).
    pub word: String,
    /// Its byte offset in the English sentence, to mark it there.
    pub word_start: usize,
    pub mic_id: String,
    /// A closed sentence's id; `None` = a word of the open sentence.
    pub sentence_id: Option<u64>,
    /// The open sentence's start (session ms): the closed sentence keeps it.
    pub start_ms: Option<u64>,
    /// The English sentence when tapped (shown while nothing newer is known).
    pub english: String,
}

/// What the card shows for a tap now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapView {
    pub english: String,
    pub translation: Option<String>,
    /// The sentence is still open: more translation may come.
    pub open: bool,
}

/// Cut a transcript text into runs: `(run, true)` = a tappable word (starts
/// with a letter, then letters / digits and an apostrophe or hyphen between
/// two of them), `(run, false)` = everything between (spaces, punctuation,
/// numbers like "3:16"). The runs put together are the text again.
pub fn word_runs(text: &str) -> Vec<(&str, bool)> {
    let mut runs = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (len, is_word) = match rest.chars().next() {
            Some(c) if c.is_alphabetic() => (word_len(rest), true),
            _ => (gap_len(rest), false),
        };
        runs.push((&rest[..len], is_word));
        rest = &rest[len..];
    }
    runs
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\'' | '’' | '-')
}

/// The byte length of the word `text` starts with.
fn word_len(text: &str) -> usize {
    let mut end = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next_is_part = chars.peek().is_some_and(|(_, n)| n.is_alphanumeric());
        if c.is_alphanumeric() || (is_joiner(c) && end > 0 && next_is_part) {
            end = at + c.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// The byte length of the non-word run `text` starts with: up to the next
/// letter that starts a word.
fn gap_len(text: &str) -> usize {
    let mut prev_alnum = false;
    for (at, c) in text.char_indices() {
        if at > 0 && c.is_alphabetic() && !prev_alnum {
            return at;
        }
        prev_alnum = c.is_alphanumeric();
    }
    text.len()
}

/// The word of `text` around byte `at`: its start and its text; `None`
/// when `at` is not inside a word.
pub fn word_at(text: &str, at: usize) -> Option<(usize, &str)> {
    let mut start = 0;
    for (run, is_word) in word_runs(text) {
        let end = start + run.len();
        if is_word && (start..end).contains(&at) {
            return Some((start, run));
        }
        start = end;
    }
    None
}

/// `text` cut into runs with the tapped word marked (`true`) — only the word
/// that starts at `start` AND is still `word`; nothing else is ever marked.
pub fn mark_tapped<'a>(text: &'a str, start: usize, word: &str) -> Vec<(&'a str, bool)> {
    let mut at = 0;
    word_runs(text)
        .into_iter()
        .map(|(run, is_word)| {
            let marked = is_word && at == start && run == word;
            at += run.len();
            (run, marked)
        })
        .collect()
}

/// The tap now: its closed sentence (by id), else the open sentence it was
/// in (the mic's tail with the same start), else that open sentence closed
/// since (the mic's sentence with the same start), else what was tapped.
pub fn resolve(
    tap: &TappedWord,
    sentences: &[TranscriptSentence],
    tails: &[TranscriptTail],
) -> TapView {
    let closed = |s: &TranscriptSentence| TapView {
        english: s.text.clone(),
        translation: s.translation.clone(),
        open: false,
    };
    if let Some(id) = tap.sentence_id {
        if let Some(sentence) = sentences.iter().find(|s| s.id == id) {
            return closed(sentence);
        }
    } else if let Some(start) = tap.start_ms {
        let tail = tails.iter().find(|t| {
            t.mic_id == tap.mic_id
                && t.start_ms == Some(start)
                && !(t.final_text.is_empty() && t.partial_text.is_empty())
        });
        if let Some(tail) = tail {
            return TapView {
                english: format!("{}{}", tail.final_text, tail.partial_text),
                translation: tail.translation.clone(),
                open: true,
            };
        }
        let sentence = sentences
            .iter()
            .rev()
            .find(|s| s.mic_id == tap.mic_id && s.start_ms == start);
        if let Some(sentence) = sentence {
            return closed(sentence);
        }
    }
    // A tail tap whose sentence the server still holds for its translation
    // (#852: ≤ 3 s) is not "without translation" yet.
    TapView {
        english: tap.english.clone(),
        translation: None,
        open: tap.sentence_id.is_none(),
    }
}

/// Add a tap, newest first, at most [`MAX_TAPS`]; the same word of the same
/// sentence tapped again moves up instead of showing twice.
pub fn remember(taps: &mut Vec<TappedWord>, tap: TappedWord) {
    taps.retain(|t| {
        !(t.word_start == tap.word_start
            && t.mic_id == tap.mic_id
            && t.sentence_id == tap.sentence_id
            && t.start_ms == tap.start_ms
            && t.word.eq_ignore_ascii_case(&tap.word))
    });
    taps.insert(0, tap);
    taps.truncate(MAX_TAPS);
}

/// The Slovak line where the translation would be.
pub fn missing_translation_text(open: bool) -> &'static str {
    if open {
        "Prekladá sa…"
    } else {
        "Táto veta nemá preklad."
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn words(text: &str) -> Vec<&str> {
        word_runs(text)
            .into_iter()
            .filter_map(|(run, word)| word.then_some(run))
            .collect()
    }

    fn sentence(
        id: u64,
        start_ms: u64,
        text: &str,
        translation: Option<&str>,
    ) -> TranscriptSentence {
        TranscriptSentence {
            id,
            mic_id: "guest".into(),
            text: text.into(),
            start_ms,
            end_ms: start_ms + 900,
            closed_at: Utc.with_ymd_and_hms(2026, 12, 8, 9, 0, 0).unwrap(),
            language: Some("en".into()),
            translation: translation.map(str::to_owned),
        }
    }

    fn tail(start_ms: u64, final_text: &str, translation: Option<&str>) -> TranscriptTail {
        TranscriptTail {
            mic_id: "guest".into(),
            final_text: final_text.into(),
            partial_text: " and".into(),
            updated_at: Utc.with_ymd_and_hms(2026, 12, 8, 9, 0, 1).unwrap(),
            language: Some("en".into()),
            start_ms: Some(start_ms),
            translation: translation.map(str::to_owned),
            slovak_at: None,
        }
    }

    fn tap(key: u64, word: &str, sentence_id: Option<u64>, start_ms: Option<u64>) -> TappedWord {
        TappedWord {
            key,
            word: word.into(),
            word_start: 3,
            mic_id: "guest".into(),
            sentence_id,
            start_ms,
            english: "tapped text".into(),
        }
    }

    #[test]
    fn a_text_is_cut_into_words_and_the_runs_rebuild_it() {
        let text = "Turn with me to John 3:16 — God’s grace, don't fear; Spirit-filled!";
        let runs = word_runs(text);
        assert_eq!(runs.iter().map(|(run, _)| *run).collect::<String>(), text);
        assert_eq!(
            words(text),
            vec![
                "Turn",
                "with",
                "me",
                "to",
                "John",
                "God’s",
                "grace",
                "don't",
                "fear",
                "Spirit-filled"
            ]
        );
        assert!(runs.contains(&(" 3:16 — ", false)));
    }

    #[test]
    fn numbers_and_edge_joiners_are_never_words() {
        assert_eq!(words("in 24 hours"), vec!["in", "hours"]);
        assert_eq!(words("'tis the end-"), vec!["tis", "the", "end"]);
        assert_eq!(words("2nd time"), vec!["time"]);
        assert!(word_runs("").is_empty());
        assert_eq!(word_runs("..."), vec![("...", false)]);
    }

    #[test]
    fn the_tapped_word_is_the_whole_word_and_only_it_is_marked() {
        let text = "the lampstand and the lamp";
        assert_eq!(word_at(text, 4), Some((4, "lampstand")));
        assert_eq!(
            word_at(text, 8),
            Some((4, "lampstand")),
            "a piece of the word"
        );
        assert_eq!(word_at(text, 3), None, "a space");
        assert_eq!(word_at(text, 99), None);
        // The second "the" (start 18), never the first.
        let marked: Vec<(&str, bool)> = mark_tapped(text, 18, "the")
            .into_iter()
            .filter(|(_, m)| *m)
            .collect();
        assert_eq!(marked, vec![("the", true)]);
        let runs = mark_tapped(text, 18, "the");
        let at: usize = runs
            .iter()
            .take_while(|(_, m)| !m)
            .map(|(r, _)| r.len())
            .sum();
        assert_eq!(at, 18);
        assert!(
            mark_tapped(text, 18, "lamp").iter().all(|(_, m)| !m),
            "the word at that place changed: nothing is marked"
        );
    }

    #[test]
    fn a_closed_sentence_tap_shows_its_translation() {
        let sentences = [sentence(
            7,
            1_000,
            "He removed the lampstand.",
            Some("Odstránil svietnik."),
        )];
        let view = resolve(&tap(1, "lampstand", Some(7), None), &sentences, &[]);
        assert_eq!(
            view,
            TapView {
                english: "He removed the lampstand.".into(),
                translation: Some("Odstránil svietnik.".into()),
                open: false
            }
        );
        let gone = resolve(&tap(2, "lampstand", Some(99), None), &sentences, &[]);
        assert_eq!(
            gone.english, "tapped text",
            "a sentence no longer kept: what was tapped"
        );
        assert_eq!(gone.translation, None);
        assert!(!gone.open);
        // A tail tap whose sentence is not there yet (held for its translation).
        let held = resolve(&tap(3, "loved", None, Some(7_000)), &sentences, &[]);
        assert_eq!(held.translation, None);
        assert!(held.open, "\"Prekladá sa…\", not \"no translation\"");
    }

    #[test]
    fn an_open_sentence_tap_follows_it_until_it_closes() {
        let tails = [tail(
            5_000,
            "For God so loved",
            Some("Lebo Boh tak miloval"),
        )];
        let open = resolve(&tap(1, "loved", None, Some(5_000)), &[], &tails);
        assert_eq!(open.english, "For God so loved and");
        assert_eq!(open.translation.as_deref(), Some("Lebo Boh tak miloval"));
        assert!(open.open);
        // It closed: the tail is another sentence now, the sentence keeps the start.
        let sentences = [sentence(
            8,
            5_000,
            "For God so loved the world.",
            Some("Lebo Boh tak miloval svet."),
        )];
        let tails = [tail(9_000, "Amen", None)];
        let closed = resolve(&tap(1, "loved", None, Some(5_000)), &sentences, &tails);
        assert_eq!(closed.english, "For God so loved the world.");
        assert_eq!(
            closed.translation.as_deref(),
            Some("Lebo Boh tak miloval svet.")
        );
        assert!(!closed.open);
        let other_mic = TappedWord {
            mic_id: "dante-mic-2".into(),
            ..tap(1, "loved", None, Some(5_000))
        };
        assert_eq!(resolve(&other_mic, &sentences, &tails).translation, None);
    }

    #[test]
    fn taps_keep_the_newest_three_and_a_repeat_moves_up() {
        let mut taps = Vec::new();
        for (key, word) in [
            (1, "grace"),
            (2, "lampstand"),
            (3, "viper"),
            (4, "harmless"),
        ] {
            remember(&mut taps, tap(key, word, Some(key), None));
        }
        let keys: Vec<u64> = taps.iter().map(|t| t.key).collect();
        assert_eq!(keys, vec![4, 3, 2]);
        remember(&mut taps, tap(5, "Lampstand", Some(2), None));
        let keys: Vec<u64> = taps.iter().map(|t| t.key).collect();
        assert_eq!(
            keys,
            vec![5, 4, 3],
            "the same word of the same sentence moved up"
        );
        assert_eq!(missing_translation_text(true), "Prekladá sa…");
        assert_eq!(missing_translation_text(false), "Táto veta nemá preklad.");
    }
}
