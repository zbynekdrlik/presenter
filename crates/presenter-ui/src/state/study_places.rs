//! The study reader's Bible places (#1048), the pure half: where a verse's
//! text is cut around the place names the server found, and the sheet's
//! counted words. Host-tested with `cargo test --lib`.

use presenter_core::bible::places::{words, PlaceMention};

/// The verse chips shown before "+ N".
pub const FIRST_PLACE_VERSES: usize = 12;

/// `a0a52ec` → its number: `a` + six hex digits, the dataset's ids (the
/// place sheet's URL holds the number, so `StudySheet` stays `Copy`).
pub fn place_number(id: &str) -> Option<u32> {
    let hex = id.strip_prefix('a').filter(|hex| hex.len() == 6)?;
    u32::from_str_radix(hex, 16).ok()
}

pub fn place_id(number: u32) -> String {
    format!("a{number:06x}")
}

/// A piece of a verse's text: plain, or a place name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacePiece<'a> {
    Text(&'a str),
    Place { word: &'a str, id: &'a str },
}

/// `text` cut at every word a mention names. Without mentions it is one piece.
pub fn place_pieces<'a>(text: &'a str, places: &'a [PlaceMention]) -> Vec<PlacePiece<'a>> {
    let mut pieces = Vec::new();
    let mut last = 0;
    if !places.is_empty() {
        for word in words(text) {
            let Some(mention) = places.iter().find(|mention| mention.word == word) else {
                continue;
            };
            // `words` hands out slices of `text`: their offset is their place.
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            if start > last {
                pieces.push(PlacePiece::Text(&text[last..start]));
            }
            pieces.push(PlacePiece::Place {
                word,
                id: &mention.id,
            });
            last = start + word.len();
        }
    }
    if last < text.len() || pieces.is_empty() {
        pieces.push(PlacePiece::Text(&text[last..]));
    }
    pieces
}

/// "miesto · spomína sa raz", "mesto · spomína sa 3-krát".
pub fn place_subtitle(kind: &str, verses: usize) -> String {
    let count = match verses {
        0 => return kind.to_string(),
        1 => "raz".to_string(),
        n => format!("{n}-krát"),
    };
    format!("{kind} · spomína sa {count}")
}

/// How many verse chips hide behind "+ N".
pub fn hidden_place_verses(total: usize, shown: usize) -> usize {
    total.saturating_sub(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mention(id: &str, word: &str) -> PlaceMention {
        PlaceMention {
            id: id.to_string(),
            word: word.to_string(),
        }
    }

    #[test]
    fn the_name_is_cut_out_of_its_verse() {
        let places = [mention("a0a52ec", "Meteg-Ammu")];
        let pieces = place_pieces("a odobral im Meteg-Ammu.", &places);
        assert_eq!(
            pieces,
            vec![
                PlacePiece::Text("a odobral im "),
                PlacePiece::Place {
                    word: "Meteg-Ammu",
                    id: "a0a52ec"
                },
                PlacePiece::Text("."),
            ]
        );
    }

    #[test]
    fn every_occurrence_is_marked_and_part_of_a_word_never() {
        let places = [mention("a18873f", "Gát")];
        let pieces = place_pieces("Gát, Gáta a Gát", &places);
        let marked: Vec<_> = pieces
            .iter()
            .filter(|piece| matches!(piece, PlacePiece::Place { .. }))
            .collect();
        assert_eq!(marked.len(), 2, "{pieces:?}");
        assert_eq!(
            pieces.last(),
            Some(&PlacePiece::Place {
                word: "Gát",
                id: "a18873f"
            })
        );
    }

    #[test]
    fn a_verse_without_places_is_one_piece() {
        assert_eq!(
            place_pieces("Bez miesta.", &[]),
            vec![PlacePiece::Text("Bez miesta.")]
        );
        assert_eq!(place_pieces("", &[]), vec![PlacePiece::Text("")]);
    }

    #[test]
    fn the_subtitle_counts_the_verses_in_slovak() {
        assert_eq!(place_subtitle("mesto", 1), "mesto · spomína sa raz");
        assert_eq!(place_subtitle("územie", 22), "územie · spomína sa 22-krát");
        assert_eq!(place_subtitle("hora", 0), "hora");
        assert_eq!(hidden_place_verses(39, FIRST_PLACE_VERSES), 27);
        assert_eq!(hidden_place_verses(3, FIRST_PLACE_VERSES), 0);
    }
}
