//! #1039: the verses of a Bible slide text, written and read back.
//!
//! Owner's ROZHODNUTÉ (6.12.2026): the verses of one slide are never
//! separated by a newline — they continue in one text, separated by ONE space
//! (`38. text 39. text`). Slides stored before it have one verse per line
//! (`38. text\n39. text`); both are read back.
//!
//! A number with a dot can stand inside a verse ("v 12. mesiaci"), so a
//! running text is never split on a bare `\d+\. ` pattern. The markers are
//! searched in verse order: after verse N comes N + 1, or — where the caller
//! knows the slide's verses (its metadata, the main text's numbers for the
//! translation) — the next of those, so a verse missing from a translation or
//! struck from a sermon is stepped over. When the caller knows the verses, no
//! marker past the last of them is read. A number that equals the next verse
//! number inside the text before it stays ambiguous: the earliest one is
//! taken. The words are the same either way; only where one verse ends moves.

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
    let known = expected.contains(&first.number);
    let last_known = expected.iter().copied().max().filter(|_| known);
    let mut segments = vec![first];
    loop {
        let Some(current) = segments.last_mut() else {
            break;
        };
        let Some((at, number, marker_len)) =
            next_marker(&current.text, current.number, expected, last_known)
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
/// marker's length. Tries `previous + 1` first, then the later expected
/// numbers in order; never a number past `last_known`.
fn next_marker(
    text: &str,
    previous: u32,
    expected: &[u32],
    last_known: Option<u32>,
) -> Option<(usize, u32, usize)> {
    let following = previous.checked_add(1)?;
    let gaps = expected.iter().copied().filter(|n| *n > following);
    std::iter::once(following)
        .chain(gaps)
        .filter(|n| last_known.is_none_or(|last| *n <= last))
        .find_map(|number| {
            let marker = format!("{VERSE_SEPARATOR}{number}. ");
            text.find(&marker).map(|at| (at, number, marker.len()))
        })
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
