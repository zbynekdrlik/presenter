//! The running text of a saved Bible passage (#1110): the preacher edits it as
//! plain text, all of it at once, and these are its only marks.
//!
//! - `#text#`, one hashtag on each side = capitals. A `#` with no partner on
//!   its line stays as it is.
//! - An empty line starts a new block: the verses after it stand apart.
//! - In a passage of several verses a line starts with its verse number,
//!   `3 text`. A number outside the passage is text ("40 dní …").
//!
//! One place for the page and the server, so both always show the same text.

use serde::{Deserialize, Serialize};

/// One line as it is shown: the capitals made, the verse number apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLine {
    pub number: Option<u16>,
    pub text: String,
}

/// A piece of a line, `marked` when it stands between hashtags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece<'a> {
    /// The byte of the line it starts at.
    pub at: usize,
    pub text: &'a str,
    pub marked: bool,
}

/// The line without its hashtags, in pieces.
#[must_use]
pub fn pieces(line: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut plain = 0;
    let mut from = 0;
    while let Some(open) = line[from..].find('#').map(|at| from + at) {
        let start = open + 1;
        match line[start..].find('#').map(|at| start + at) {
            Some(close) if close > start => {
                pieces.push((plain, open, false));
                pieces.push((start, close, true));
                (plain, from) = (close + 1, close + 1);
            }
            // No partner, or nothing between: a hashtag like any letter.
            _ => from = start,
        }
    }
    pieces.push((plain, line.len(), false));
    pieces
        .into_iter()
        .filter(|(from, to, _)| to > from)
        .map(|(from, to, marked)| Piece {
            at: from,
            text: &line[from..to],
            marked,
        })
        .collect()
}

/// `#text#` in capitals, the hashtags gone.
#[must_use]
pub fn capitals(line: &str) -> String {
    pieces(line)
        .into_iter()
        .map(|piece| match piece.marked {
            true => piece.text.to_uppercase(),
            false => piece.text.to_string(),
        })
        .collect()
}

/// The verse number a line starts with and the text after it, when the passage
/// `verses` (first, last) has several verses and the number is one of them.
fn verse_line(line: &str, (first, last): (u16, u16)) -> (Option<u16>, &str) {
    if first == last {
        return (None, line);
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, text) = line.split_at(digits);
    match number.parse::<u16>() {
        Ok(number)
            if (first..=last).contains(&number)
                && (text.is_empty() || text.starts_with(char::is_whitespace)) =>
        {
            (Some(number), text.trim_start())
        }
        _ => (None, line),
    }
}

/// The bytes of the verse number `line` starts with; 0 = it is text.
#[must_use]
pub fn number_length(line: &str, verses: (u16, u16)) -> usize {
    match verse_line(line, verses) {
        (Some(_), _) => line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len(),
        (None, _) => 0,
    }
}

/// `text` whose first line has a number: one without it (a single verse has
/// none) is the first verse's, or it would continue what comes before it.
#[must_use]
pub fn numbered(text: &str, verses: (u16, u16)) -> String {
    let text = text.trim();
    let first = text.lines().next().unwrap_or_default();
    if text.is_empty() || number_length(first, verses) > 0 {
        return text.to_string();
    }
    format!("{} {text}", verses.0)
}

/// The text in its blocks (parted by empty lines), each of its lines.
#[must_use]
pub fn blocks(text: &str, verses: (u16, u16)) -> Vec<Vec<TextLine>> {
    let mut blocks = Vec::new();
    let mut block = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            if !block.is_empty() {
                blocks.push(std::mem::take(&mut block));
            }
            continue;
        }
        let (number, text) = verse_line(line, verses);
        block.push(TextLine {
            number,
            text: capitals(text),
        });
    }
    if !block.is_empty() {
        blocks.push(block);
    }
    blocks
}

/// The Bible's own text of a passage: one verse is its text, several are one
/// line each, `3 text`.
#[must_use]
pub fn passage_text(verses: (u16, u16), lines: &[(u16, String)]) -> String {
    if verses.0 == verses.1 {
        let texts: Vec<&str> = lines.iter().map(|(_, text)| text.trim()).collect();
        return texts.join(" ");
    }
    let lines: Vec<String> = lines
        .iter()
        .map(|(number, text)| format!("{number} {}", text.trim()))
        .collect();
    lines.join("\n")
}

/// Which side of a passage gets one more verse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Before,
    After,
}

/// The edited text of the passage `verses` with one more verse on a side.
#[must_use]
pub fn with_verse(text: &str, verses: (u16, u16), side: Side, added: (u16, &str)) -> String {
    let text = text.trim();
    let line = format!("{} {}", added.0, added.1.trim());
    if text.is_empty() {
        return line;
    }
    let held = numbered(text, verses);
    match side {
        Side::Before => format!("{line}\n{held}"),
        Side::After => format!("{held}\n{line}"),
    }
}

/// The longest text a person may write in place of the Bible's: far over the
/// longest passage, a bound for a broken client only.
pub const MAX_OWN_TEXT_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Text môže mať najviac {MAX_OWN_TEXT_CHARS} znakov")]
pub struct OwnTextTooLong;

/// A person's own text of a place as it is stored: Unix line ends; a blank one
/// is `None` (the Bible's text again).
pub fn own_text(text: Option<&str>) -> Result<Option<String>, OwnTextTooLong> {
    let Some(text) = text else {
        return Ok(None);
    };
    if text.chars().count() > MAX_OWN_TEXT_CHARS {
        return Err(OwnTextTooLong);
    }
    let text = text.replace("\r\n", "\n");
    Ok((!text.trim().is_empty()).then_some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(number: Option<u16>, text: &str) -> TextLine {
        TextLine {
            number,
            text: text.to_string(),
        }
    }

    #[test]
    fn one_hashtag_on_each_side_makes_capitals() {
        assert_eq!(
            capitals("on #uzdravuje všetky# choroby"),
            "on UZDRAVUJE VŠETKY choroby"
        );
        assert_eq!(capitals("#a# b #č#"), "A b Č");
        // No partner, or nothing between: as typed.
        assert_eq!(capitals("číslo # jeden"), "číslo # jeden");
        assert_eq!(capitals("## x"), "## x");
        assert_eq!(capitals("bez značky"), "bez značky");
    }

    #[test]
    fn an_empty_line_parts_the_blocks_and_numbers_stand_apart() {
        let text = "2 prvý\n3 druhý #slovo#\n\n \n4 tretí\npokračuje\n";
        assert_eq!(
            blocks(text, (2, 4)),
            vec![
                vec![line(Some(2), "prvý"), line(Some(3), "druhý SLOVO")],
                vec![line(Some(4), "tretí"), line(None, "pokračuje")],
            ]
        );
        assert!(blocks(" \n\n", (2, 4)).is_empty());
    }

    #[test]
    fn a_number_that_is_no_verse_of_the_passage_is_text() {
        assert_eq!(
            blocks("40 dní pršalo", (4, 6)),
            vec![vec![line(None, "40 dní pršalo")]]
        );
        assert_eq!(blocks("5tisíc", (4, 6)), vec![vec![line(None, "5tisíc")]]);
        // One verse has no number of its own.
        assert_eq!(blocks("7 dní", (7, 7)), vec![vec![line(None, "7 dní")]]);
    }

    #[test]
    fn a_passage_is_a_line_per_verse_and_one_verse_its_bare_text() {
        let verses = [(4, " štyri ".to_string()), (5, "päť".to_string())];
        assert_eq!(passage_text((4, 5), &verses), "4 štyri\n5 päť");
        assert_eq!(passage_text((4, 4), &verses[..1]), "štyri");
    }

    #[test]
    fn one_more_verse_numbers_a_single_one_and_keeps_the_edits() {
        assert_eq!(
            with_verse("môj text", (4, 4), Side::After, (5, "päť")),
            "4 môj text\n5 päť"
        );
        assert_eq!(
            with_verse("4 štyri\n\n5 päť\n", (4, 5), Side::Before, (3, "tri")),
            "3 tri\n4 štyri\n\n5 päť"
        );
        // A first line that lost its number is the first verse's.
        assert_eq!(
            with_verse("štyri\n5 päť", (4, 5), Side::Before, (3, "tri")),
            "3 tri\n4 štyri\n5 päť"
        );
        assert_eq!(with_verse("  ", (4, 4), Side::After, (5, "päť")), "5 päť");
    }

    #[test]
    fn an_own_text_has_unix_line_ends_and_a_blank_one_is_none() {
        let kept = own_text(Some("môj\r\n\r\n#verš#")).unwrap();
        assert_eq!(kept.as_deref(), Some("môj\n\n#verš#"));
        assert_eq!(own_text(Some(" \n ")), Ok(None));
        assert_eq!(own_text(None), Ok(None));
        let refused = own_text(Some(&"á".repeat(MAX_OWN_TEXT_CHARS + 1)));
        let said = refused.unwrap_err().to_string();
        assert_eq!(said, "Text môže mať najviac 20000 znakov");
        assert!(own_text(Some(&"á".repeat(MAX_OWN_TEXT_CHARS))).is_ok());
    }
}
