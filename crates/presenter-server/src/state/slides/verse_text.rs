//! #1039: the verses of a Bible slide text, written and read back.
//!
//! Owner's ROZHODNUTÉ (6.12.2026): the verses of one slide are never
//! separated by a newline — they continue in one text, separated by ONE space
//! (`38. text 39. text`). Slides stored before it have one verse per line
//! (`38. text\n39. text`); both are read back.
//!
//! A number with a dot can stand inside a verse ("v 12. mesiaci"), so a
//! running text is never split on a bare `\d+\. ` pattern. The markers are
//! searched in verse order. Where the caller knows the slide's verses (its
//! metadata; the main text's numbers for the translation) and the text starts
//! with one of them, ONLY those are markers (whichever of the later ones
//! comes first) — a verse struck from a sermon or missing from a translation
//! is stepped over, and no number outside the list ever ends a verse.
//! Otherwise after verse N comes N + 1. A number that equals the next verse
//! number inside the text before it is ambiguous: an occurrence after
//! punctuation (`… prišli. 12. Na`) wins over one after a word
//! (`v 12. mesiaci`), else the earliest. The words are the same either way;
//! only where one verse ends can move.

use presenter_core::slide::BibleSlideMetadata;

/// The separator between two verses on one slide (#1039).
pub(crate) const VERSE_SEPARATOR: &str = " ";

/// One verse of a slide text: `16. text` → (16, "", "text"), `16a. text` →
/// (16, "a", "text") for a part of a split verse (#1026).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerseSegment {
    pub(crate) number: u32,
    pub(crate) letter: String,
    pub(crate) text: String,
}

/// The verses of `text`, or `None` when it does not start with a verse
/// marker (or, in the line format, a line does not). `expected` = the verse
/// numbers the slide is known to hold, in order (may be empty).
pub(crate) fn read_verse_text(text: &str, expected: &[u32]) -> Option<Vec<VerseSegment>> {
    if text.contains('\n') {
        // Stored before #1039: one verse per line (a blank line, the empty
        // translation of a split verse's part, carries none).
        return text
            .split('\n')
            .filter(|line| !line.trim().is_empty())
            .map(parse_marker)
            .collect();
    }
    let first = parse_marker(text)?;
    if !first.letter.is_empty() {
        // A part of a split verse is always alone on its slide.
        return Some(vec![first]);
    }
    // A list that does not name the first verse is stale: not used.
    let known: &[u32] = if expected.contains(&first.number) {
        expected
    } else {
        &[]
    };
    let mut segments = vec![first];
    while let Some(current) = segments.last_mut() {
        let Some((at, number, marker_len)) = next_marker(&current.text, current.number, known)
        else {
            break;
        };
        let rest = current.text[at + marker_len..].to_string();
        current.text.truncate(at);
        segments.push(VerseSegment {
            number,
            letter: String::new(),
            text: rest,
        });
    }
    Some(segments)
}

/// Where the next verse starts in `text` (the verse `previous`'s text and all
/// after it): the byte index of its ` N. ` marker, its number and the
/// marker's length. With a `known` list: whichever of its numbers after
/// `previous` comes first in the text (a translation without verse 2 goes
/// on at verse 3, even if verse 3 says "2. "); without: `previous + 1`.
fn next_marker(text: &str, previous: u32, known: &[u32]) -> Option<(usize, u32, usize)> {
    let candidates: Vec<u32> = if known.is_empty() {
        vec![previous.checked_add(1)?]
    } else {
        known.iter().copied().filter(|n| *n > previous).collect()
    };
    candidates
        .into_iter()
        .filter_map(|number| {
            let marker = format!("{VERSE_SEPARATOR}{number}. ");
            marker_position(text, &marker).map(|at| (at, number, marker.len()))
        })
        .min_by_key(|(at, _, _)| *at)
}

/// The occurrence of `marker` that most likely starts a verse: the first one
/// right after punctuation (a verse usually ends with it, `… prišli. 12. `),
/// else the first one at all (`v 12. mesiaci` reads as text only when a
/// better one follows).
fn marker_position(text: &str, marker: &str) -> Option<usize> {
    let mut first = None;
    for (at, _) in text.match_indices(marker) {
        let after_punctuation = text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_alphanumeric());
        if after_punctuation {
            return Some(at);
        }
        first.get_or_insert(at);
    }
    first
}

/// The verse numbers a slide's metadata names, in order (`14-16` → 14, 15,
/// 16): the `expected` list of `read_verse_text`.
pub(crate) fn metadata_verse_numbers(metadata: &BibleSlideMetadata) -> Vec<u32> {
    metadata
        .verses
        .iter()
        .flat_map(|verse| u32::from(verse.start)..=u32::from(verse.end.max(verse.start)))
        .collect()
}

/// `16. text` / `16a. text` at the start of `text`; `None` otherwise.
fn parse_marker(text: &str) -> Option<VerseSegment> {
    let digits_end = text
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(text.len(), |(i, _)| i);
    if digits_end == 0 {
        return None;
    }
    let number: u32 = text[..digits_end].parse().ok()?;
    let rest = &text[digits_end..];
    let letters_end = rest
        .char_indices()
        .find(|(_, c)| !c.is_ascii_lowercase())
        .map_or(rest.len(), |(i, _)| i);
    let body = rest[letters_end..].strip_prefix(". ")?;
    Some(VerseSegment {
        number,
        letter: rest[..letters_end].to_string(),
        text: body.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, expected: &[u32]) -> Vec<(u32, String, String)> {
        read_verse_text(text, expected)
            .unwrap_or_default()
            .into_iter()
            .map(|s| (s.number, s.letter, s.text))
            .collect()
    }

    fn seg(number: u32, letter: &str, text: &str) -> (u32, String, String) {
        (number, letter.to_string(), text.to_string())
    }

    #[test]
    fn running_and_line_texts_read_the_same() {
        let want = vec![seg(38, "", "Prvý."), seg(39, "", "Druhý.")];
        assert_eq!(read("38. Prvý. 39. Druhý.", &[]), want);
        assert_eq!(read("38. Prvý.\n39. Druhý.", &[]), want);
    }

    #[test]
    fn a_number_that_is_not_the_next_verse_stays_in_the_text() {
        assert_eq!(
            read("11. V 5. deň. 12. Potom.", &[]),
            vec![seg(11, "", "V 5. deň."), seg(12, "", "Potom.")]
        );
    }

    #[test]
    fn the_known_verses_bound_the_markers() {
        // The slide holds 11 only: "12. " inside it is text.
        assert_eq!(
            read("11. V 12. mesiaci.", &[11]),
            vec![seg(11, "", "V 12. mesiaci.")]
        );
        // Without knowing, it reads as the next verse.
        assert_eq!(
            read("11. V 12. mesiaci.", &[]),
            vec![seg(11, "", "V"), seg(12, "", "mesiaci.")]
        );
    }

    #[test]
    fn a_number_outside_the_known_verses_is_text() {
        // Verse 2 is struck from the sermon: "2. " inside verse 1 is text.
        assert_eq!(
            read("1. In the 2. year 3. x", &[1, 3]),
            vec![seg(1, "", "In the 2. year"), seg(3, "", "x")]
        );
        // The translation lacks verse 2: verse 3's "2. " is text too.
        assert_eq!(
            read("1. a 3. b 2. c 4. d", &[1, 2, 3, 4]),
            vec![seg(1, "", "a"), seg(3, "", "b 2. c"), seg(4, "", "d")]
        );
    }

    #[test]
    fn a_marker_after_punctuation_wins_over_one_after_a_word() {
        assert_eq!(
            read("11. V 12. mesiaci prišli. 12. Na 13. deň.", &[11, 12]),
            vec![
                seg(11, "", "V 12. mesiaci prišli."),
                seg(12, "", "Na 13. deň.")
            ]
        );
        // Only after words: the earliest.
        assert_eq!(
            read("11. a 12. b 12. c", &[11, 12]),
            vec![seg(11, "", "a"), seg(12, "", "b 12. c")]
        );
    }

    #[test]
    fn a_stale_list_is_not_used() {
        assert_eq!(
            read("5. a 6. b 9. c", &[1, 9]),
            vec![seg(5, "", "a"), seg(6, "", "b 9. c")]
        );
    }

    #[test]
    fn a_known_gap_is_stepped_over() {
        assert_eq!(
            read("1. Viera. 3. Vierou.", &[1, 3]),
            vec![seg(1, "", "Viera."), seg(3, "", "Vierou.")]
        );
        assert_eq!(
            read("1. Viera. 3. Vierou.", &[]),
            vec![seg(1, "", "Viera. 3. Vierou.")]
        );
    }

    #[test]
    fn a_part_is_read_whole_and_a_non_verse_is_none() {
        assert_eq!(
            read("16b. že dal 17. svojho", &[]),
            vec![seg(16, "b", "že dal 17. svojho")]
        );
        assert!(read_verse_text("Poznámka", &[]).is_none());
        assert!(read_verse_text("1. a\nPoznámka", &[]).is_none());
        assert!(read_verse_text("", &[]).is_none());
    }
}
