//! The lengths of the chapter on screen in metres (#1129): what a verse shows
//! for each piece of its text. `presenter_core::bible::measures` finds them.

use presenter_core::bible::measures::{long_cubit, measures, Measure};
use presenter_core::bible::places::PlaceLanguage;

/// `1KI.7`: the chapter whose lengths are in metres, the same in every
/// translation.
pub fn chapter_place(key: &str) -> &str {
    key.split_once(':').map_or(key, |(_, place)| place)
}

/// The lengths of a verse's whole text in the chapter `key` (`slk-seb:1KI.7`).
pub fn verse_measures(key: &str, text: &str) -> Vec<Measure> {
    let language = key
        .split_once(':')
        .and_then(|(translation, _)| PlaceLanguage::of_translation(translation));
    let chapter = chapter_place(key)
        .split_once('.')
        .and_then(|(book, chapter)| Some((book, chapter.parse().ok()?)));
    match (language, chapter) {
        (Some(language), Some((book, chapter))) => {
            measures(text, language, long_cubit(book, chapter))
        }
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinePiece<'a> {
    Text(&'a str),
    /// The verse's own words, and what to read in metres: nothing in the later
    /// segments of a length the markup cuts (the KJV tags word by word).
    Length {
        own: &'a str,
        metric: &'a str,
    },
}

/// `text`, which begins at byte `from` of its verse, cut at the lengths.
pub fn line_pieces<'a>(text: &'a str, from: usize, found: &'a [Measure]) -> Vec<LinePiece<'a>> {
    let mut pieces = Vec::new();
    let mut last = 0;
    for measure in found {
        if measure.end <= from || measure.start >= from + text.len() {
            continue;
        }
        let start = measure.start.saturating_sub(from);
        let end = (measure.end - from).min(text.len());
        if start > last {
            pieces.push(LinePiece::Text(&text[last..start]));
        }
        let begins = measure.start >= from;
        pieces.push(LinePiece::Length {
            own: &text[start..end],
            metric: if begins { &measure.metric } else { "" },
        });
        last = end;
    }
    if last < text.len() || pieces.is_empty() {
        pieces.push(LinePiece::Text(&text[last..]));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_one_piece_of_the_line() {
        let text = "dlhý sto lakťov.";
        let found = verse_measures("slk-seb:1KI.7", text);
        assert_eq!(
            line_pieces(text, 0, &found),
            [
                LinePiece::Text("dlhý "),
                LinePiece::Length {
                    own: "sto lakťov",
                    metric: "45 m"
                },
                LinePiece::Text("."),
            ]
        );
        assert_eq!(line_pieces("", 0, &[]), [LinePiece::Text("")]);
    }

    /// The KJV: "an |hundred| |cubits", one length over four segments.
    #[test]
    fn a_length_cut_by_the_markup_is_read_once() {
        let segments = ["was an ", "hundred", " ", "cubits", ", and"];
        let found = verse_measures("eng-kjv:1KI.7", &segments.concat());
        let mut from = 0;
        let mut read = String::new();
        for text in segments {
            for piece in line_pieces(text, from, &found) {
                read.push_str(match piece {
                    LinePiece::Text(text) => text,
                    LinePiece::Length { metric, .. } => metric,
                });
            }
            from += text.len();
        }
        assert_eq!(read, "was 45 m, and");
    }

    #[test]
    fn the_chapter_says_the_language_and_the_cubit() {
        let temple = verse_measures("slk-seb:EZK.40", "sto lakťov");
        assert_eq!(temple[0].metric, "52,5 m");
        assert!(verse_measures("ces-csp:1KI.7", "sto lakťov").is_empty());
        assert!(verse_measures("", "sto lakťov").is_empty());
        assert_eq!(chapter_place("slk-seb:1KI.7"), "1KI.7");
    }
}
