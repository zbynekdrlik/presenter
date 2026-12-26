//! The study reader's Bible places (#1048), the pure half: where a verse's
//! text is cut around the place names the server found, and the sheet's
//! counted words. Host-tested with `cargo test --lib`.

use presenter_core::bible::people::PersonMention;
use presenter_core::bible::places::{words, PlaceMention, PlaceVerse};
use presenter_core::bible::things::ThingMention;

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

/// A piece of a verse's text: plain, a place name, a person's (#1102), or a thing (#1129).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacePiece<'a> {
    Text(&'a str),
    Place { word: &'a str, id: &'a str },
    Person { word: &'a str, id: &'a str },
    Thing { word: &'a str, id: &'a str },
}

/// `text` cut at every word a mention names. Without mentions it is one piece.
pub fn place_pieces<'a>(
    text: &'a str,
    places: &'a [PlaceMention],
    people: &'a [PersonMention],
    things: &'a [ThingMention],
) -> Vec<PlacePiece<'a>> {
    let mut pieces = Vec::new();
    let mut last = 0;
    if !places.is_empty() || !people.is_empty() || !things.is_empty() {
        for word in words(text) {
            let place = places.iter().find(|mention| mention.word == word);
            let person = people.iter().find(|mention| mention.word == word);
            let thing = things.iter().find(|mention| mention.word == word);
            let piece = match (place, person, thing) {
                (Some(place), _, _) => PlacePiece::Place {
                    word,
                    id: &place.id,
                },
                (None, Some(person), _) => PlacePiece::Person {
                    word,
                    id: &person.id,
                },
                (None, None, Some(thing)) => PlacePiece::Thing {
                    word,
                    id: &thing.id,
                },
                (None, None, None) => continue,
            };
            // `words` hands out slices of `text`: their offset is their place.
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            if start > last {
                pieces.push(PlacePiece::Text(&text[last..start]));
            }
            pieces.push(piece);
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

/// A verse chip's place: (chapter, first verse, last verse).
pub type Spot = (u16, u16, u16);

/// A place's verse as its chip opens it: one verse, or a psalm's title with
/// its first verse (#1052, `verseEnd`). A range ending before it starts is one
/// verse.
pub fn place_verse_spot(verse: &PlaceVerse) -> Spot {
    let last = verse.verse_end.unwrap_or(verse.verse).max(verse.verse);
    (verse.chapter, verse.verse, last)
}

/// "60:8", "60:1-3".
pub fn spot_label((chapter, first, last): Spot) -> String {
    if last > first {
        format!("{chapter}:{first}-{last}")
    } else {
        format!("{chapter}:{first}")
    }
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
        let pieces = place_pieces("a odobral im Meteg-Ammu.", &places, &[], &[]);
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
        let pieces = place_pieces("Gát, Gáta a Gát", &places, &[], &[]);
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
    fn a_person_and_a_place_are_marked_apart() {
        let places = [mention("a85151a", "Hebrone")];
        let people = [PersonMention {
            id: "david-rut-4-17".to_string(),
            word: "Dávid".to_string(),
            own: true,
        }];
        assert_eq!(
            place_pieces("Dávid v Hebrone", &places, &people, &[]),
            vec![
                PlacePiece::Person {
                    word: "Dávid",
                    id: "david-rut-4-17"
                },
                PlacePiece::Text(" v "),
                PlacePiece::Place {
                    word: "Hebrone",
                    id: "a85151a"
                },
            ]
        );
    }

    #[test]
    fn a_verse_without_places_is_one_piece() {
        assert_eq!(
            place_pieces("Bez miesta.", &[], &[], &[]),
            vec![PlacePiece::Text("Bez miesta.")]
        );
        let things = [ThingMention {
            id: "bronze".into(),
            word: "bronzom".into(),
        }];
        assert_eq!(
            place_pieces("s bronzom", &[], &[], &things),
            vec![
                PlacePiece::Text("s "),
                PlacePiece::Thing {
                    word: "bronzom",
                    id: "bronze"
                }
            ]
        );
        assert_eq!(place_pieces("", &[], &[], &[]), vec![PlacePiece::Text("")]);
    }

    #[test]
    fn the_subtitle_counts_the_verses_in_slovak() {
        assert_eq!(place_subtitle("mesto", 1), "mesto · spomína sa raz");
        assert_eq!(place_subtitle("územie", 22), "územie · spomína sa 22-krát");
        assert_eq!(place_subtitle("hora", 0), "hora");
        assert_eq!(hidden_place_verses(39, FIRST_PLACE_VERSES), 27);
        assert_eq!(hidden_place_verses(3, FIRST_PLACE_VERSES), 0);
    }

    fn place_verse(chapter: u16, verse: u16, verse_end: Option<u16>) -> PlaceVerse {
        PlaceVerse {
            book_code: "PSA".to_string(),
            chapter,
            verse,
            verse_end,
        }
    }

    #[test]
    fn a_chip_opens_one_verse_or_a_title_with_its_first_verse() {
        let one = place_verse_spot(&place_verse(60, 10, None));
        assert_eq!(one, (60, 10, 10));
        assert_eq!(spot_label(one), "60:10");
        let title = place_verse_spot(&place_verse(60, 1, Some(3)));
        assert_eq!(title, (60, 1, 3));
        assert_eq!(spot_label(title), "60:1-3");
        assert_eq!(place_verse_spot(&place_verse(4, 8, Some(2))), (4, 8, 8));
    }
}
