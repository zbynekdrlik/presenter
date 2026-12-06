//! #1039: the verses of a Bible slide text, written and read back.
//!
//! Owner's ROZHODNUTÉ (6.12.2026): the verses of one slide are never
//! separated by a newline — they continue in one text, separated by ONE space
//! (`38. text 39. text`). Slides stored before it have one verse per line
//! (`38. text\n39. text`); both are read back.
//!
//! A number with a dot can stand inside a verse ("v 12. mesiaci"), so a
//! running text is never split on a bare `\d+\. ` pattern. The markers are
//! searched in verse order (`KnownVerses`): a slide's main text by its
//! metadata verses (exact: a number not on the list is text, a verse struck
//! from a sermon is no verse), a translation by the main text's numbers (it
//! may lack one), else after verse N comes N + 1. Where the next verse's
//! number also stands inside the verse before it, an occurrence after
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

/// The verse numbers a caller knows a slide text holds, in order.
#[derive(Debug, Clone, Copy)]
pub(crate) enum KnownVerses<'a> {
    /// Nothing known: after verse N comes N + 1.
    Unknown,
    /// Exactly these, in this order: a slide's main text and its metadata
    /// (`metadata_verse_numbers`). A number not on the list is text, nothing
    /// after the last listed verse is a marker; when the next listed number
    /// is not in the text the list is stale and the rest is read as
    /// `Unknown`.
    Exact(&'a [u32]),
    /// Some of these, in this order: a translation (it may lack a verse the
    /// main text has). A missing verse is stepped over: the next listed
    /// number that is in the text, nearest in the list first.
    MaySkip(&'a [u32]),
}

impl<'a> KnownVerses<'a> {
    fn list(self) -> &'a [u32] {
        match self {
            Self::Unknown => &[],
            Self::Exact(list) | Self::MaySkip(list) => list,
        }
    }
}

/// The verses of `text`, or `None` when it does not start with a verse
/// marker (or, in the line format, a line does not).
pub(crate) fn read_verse_text(text: &str, known: KnownVerses) -> Option<Vec<VerseSegment>> {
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
    let mut known = if known.list().contains(&first.number) {
        known
    } else {
        KnownVerses::Unknown
    };
    let mut segments = vec![first];
    while let Some(current) = segments.last_mut() {
        let mut found = next_marker(&current.text, current.number, known);
        // A main text whose next listed verse is missing: the list is stale.
        // (After the LAST listed verse there is nothing more to read.)
        let listed_next = known.list().iter().any(|n| *n > current.number);
        if found.is_none() && listed_next && matches!(known, KnownVerses::Exact(_)) {
            known = KnownVerses::Unknown;
            found = next_marker(&current.text, current.number, known);
        }
        let Some((at, number, marker_len)) = found else {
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
/// marker's length. Which numbers are tried, in order, is `KnownVerses`'s
/// rule; the first one in the text wins.
fn next_marker(text: &str, previous: u32, known: KnownVerses) -> Option<(usize, u32, usize)> {
    let later = known.list().iter().copied().filter(|n| *n > previous);
    let candidates: Vec<u32> = match known {
        KnownVerses::Unknown => vec![previous.checked_add(1)?],
        KnownVerses::Exact(_) => later.take(1).collect(),
        KnownVerses::MaySkip(_) => later.collect(),
    };
    candidates.into_iter().find_map(|number| {
        let marker = format!("{VERSE_SEPARATOR}{number}. ");
        marker_position(text, &marker).map(|at| (at, number, marker.len()))
    })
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
    use super::KnownVerses::{Exact, MaySkip, Unknown};
    use super::*;

    fn read(text: &str, known: KnownVerses) -> Vec<(u32, String, String)> {
        read_verse_text(text, known)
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
        assert_eq!(read("38. Prvý. 39. Druhý.", Unknown), want);
        assert_eq!(read("38. Prvý.\n39. Druhý.", Unknown), want);
        assert_eq!(read("38. Prvý. 39. Druhý.", Exact(&[38, 39])), want);
    }

    #[test]
    fn a_number_that_is_not_the_next_verse_stays_in_the_text() {
        assert_eq!(
            read("11. V 5. deň. 12. Potom.", Unknown),
            vec![seg(11, "", "V 5. deň."), seg(12, "", "Potom.")]
        );
    }

    #[test]
    fn the_known_verses_bound_the_markers() {
        // The slide holds 11 only: "12. " inside it is text.
        assert_eq!(
            read("11. V 12. mesiaci.", Exact(&[11])),
            vec![seg(11, "", "V 12. mesiaci.")]
        );
        // Without knowing, it reads as the next verse.
        assert_eq!(
            read("11. V 12. mesiaci.", Unknown),
            vec![seg(11, "", "V"), seg(12, "", "mesiaci.")]
        );
    }

    #[test]
    fn a_later_verse_number_inside_a_verse_is_text() {
        // Review of f89e3c42: "13. " inside verse 11 must not end it before
        // the real verse 12, in the main text or the translation.
        let want = vec![
            seg(11, "", "In the 13. year he came."),
            seg(12, "", "b"),
            seg(13, "", "c"),
        ];
        let text = "11. In the 13. year he came. 12. b 13. c";
        assert_eq!(read(text, Exact(&[11, 12, 13])), want);
        assert_eq!(read(text, MaySkip(&[11, 12, 13])), want);
        // A verse ending without punctuation still goes on at the next one.
        assert_eq!(
            read("11. a 12. b. 13. c", Exact(&[11, 12, 13])),
            vec![seg(11, "", "a"), seg(12, "", "b."), seg(13, "", "c")]
        );
    }

    #[test]
    fn a_struck_or_missing_verse_is_stepped_over() {
        // Verse 2 is struck from the sermon: "2. " inside verse 1 is text.
        assert_eq!(
            read("1. In the 2. year 3. x", Exact(&[1, 3])),
            vec![seg(1, "", "In the 2. year"), seg(3, "", "x")]
        );
        // The translation lacks verse 2.
        assert_eq!(
            read("1. a 3. b", MaySkip(&[1, 2, 3])),
            vec![seg(1, "", "a"), seg(3, "", "b")]
        );
        // A main text never skips a listed verse: the list is stale, N + 1.
        assert_eq!(
            read("1. a 3. b", Exact(&[1, 2, 3])),
            vec![seg(1, "", "a 3. b")]
        );
    }

    #[test]
    fn a_marker_after_punctuation_wins_over_one_after_a_word() {
        assert_eq!(
            read(
                "11. V 12. mesiaci prišli. 12. Na 13. deň.",
                Exact(&[11, 12])
            ),
            vec![
                seg(11, "", "V 12. mesiaci prišli."),
                seg(12, "", "Na 13. deň.")
            ]
        );
        // Only after words: the earliest.
        assert_eq!(
            read("11. a 12. b 12. c", Exact(&[11, 12])),
            vec![seg(11, "", "a"), seg(12, "", "b 12. c")]
        );
    }

    #[test]
    fn a_stale_list_is_not_used() {
        assert_eq!(
            read("5. a 6. b 9. c", Exact(&[1, 9])),
            vec![seg(5, "", "a"), seg(6, "", "b 9. c")]
        );
    }

    #[test]
    fn a_part_is_read_whole_and_a_non_verse_is_none() {
        assert_eq!(
            read("16b. že dal 17. svojho", Unknown),
            vec![seg(16, "b", "že dal 17. svojho")]
        );
        assert!(read_verse_text("Poznámka", Unknown).is_none());
        assert!(read_verse_text("1. a\nPoznámka", Unknown).is_none());
        assert!(read_verse_text("", Unknown).is_none());
    }
}
