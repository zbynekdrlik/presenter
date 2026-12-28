//! What the voice says before the verses (#1171): their place, the way a person
//! reads it out. Written `Ján 1:1-5, 9-14`, said "Ján, kapitola 1, verše 1 až 5
//! a 9 až 14": the voice leaves the word "verše" out of the written form, and
//! "1 Korinťanom" is a number to it.

use std::time::Duration;

use presenter_api::study::audio::{PlaceAsk, VerseSpan};
use presenter_api::study::reading::Chapter;
use presenter_core::bible::BookScope;
use presenter_kit::Refusal;

/// A silence after the place, before the first verse.
pub(super) const SILENCE_AFTER: Duration = Duration::from_millis(500);
/// More ranges than any passage has: nobody has a long sentence made up.
const MOST_SPANS: usize = 20;
const PSALMS: &str = "PSA";

/// A language's words.
struct Words {
    chapter: &'static str,
    psalm: &'static str,
    verse: &'static str,
    verses: &'static str,
    to: &'static str,
    and: &'static str,
    /// First, second …: of a book (`Prvá Kráľov`) and of a letter (`Prvý Korinťanom`).
    books: [&'static str; 5],
    letters: [&'static str; 3],
    /// What the two books are called after their number.
    samuel: &'static str,
}

const SLOVAK: Words = Words {
    chapter: "kapitola",
    psalm: "Žalm",
    verse: "verš",
    verses: "verše",
    to: "až",
    and: "a",
    books: ["Prvá", "Druhá", "Tretia", "Štvrtá", "Piata"],
    letters: ["Prvý", "Druhý", "Tretí"],
    samuel: "Samuelova",
};
const CZECH: Words = Words {
    books: ["První", "Druhá", "Třetí", "Čtvrtá", "Pátá"],
    letters: ["První", "Druhá", "Třetí"],
    ..SLOVAK
};
const ENGLISH: Words = Words {
    chapter: "chapter",
    psalm: "Psalm",
    verse: "verse",
    verses: "verses",
    to: "to",
    and: "and",
    books: ["First", "Second", "Third", "Fourth", "Fifth"],
    letters: ["First", "Second", "Third"],
    samuel: "Samuel",
};

/// The sentence for the asked verses of `chapter`; `None` = the language has no
/// words here. Verses the chapter does not have are refused.
pub(super) fn said(
    language: &str,
    chapter: &Chapter,
    ask: &PlaceAsk,
) -> Result<Option<String>, Refusal> {
    let spans = &ask.verses;
    let in_chapter =
        |span: &VerseSpan| (1..=span.to).contains(&span.from) && span.to <= chapter.verse_count;
    if spans.is_empty() || spans.len() > MOST_SPANS || !spans.iter().all(in_chapter) {
        return Err(Refusal::unfit("Také verše kapitola nemá"));
    }
    let words = match language {
        "sk" => &SLOVAK,
        "cs" => &CZECH,
        "en" => &ENGLISH,
        _ => return Ok(None),
    };
    let mut parts = head(words, chapter, ask.goes_on);
    let whole = matches!(spans[..], [VerseSpan { from: 1, to }] if to == chapter.verse_count);
    if !whole {
        parts.push(verses(words, spans));
    }
    Ok(Some(format!("{}.", parts.join(", "))))
}

/// "Lukáš", "kapitola 7"; a passage that goes on: "Kapitola 8".
fn head(words: &Words, chapter: &Chapter, goes_on: bool) -> Vec<String> {
    let number = chapter.chapter;
    if chapter.book_code == PSALMS {
        return vec![format!("{} {number}", words.psalm)];
    }
    let place = format!("{} {number}", words.chapter);
    if goes_on {
        return vec![capital(&place)];
    }
    let mut parts = vec![book(words, chapter)];
    if !is_only_chapter(chapter) {
        parts.push(place);
    }
    parts
}

/// The book's name without a second name (`Pieseň piesní; Veľpieseň`,
/// `Zjavenie apoštola Jána (Apokalypsa)`), its number as a word. The SEVP writes
/// `Prvýlist` and `1 Samuel`.
fn book(words: &Words, chapter: &Chapter) -> String {
    let name = chapter.book.split([';', '(']).next().unwrap_or_default();
    let name = name.trim();
    let name = name.replace("ýlist", "ý list").replace("ílist", "í list");
    let number = name.chars().next().and_then(|first| first.to_digit(10));
    let (_, last_old) = BookScope::OldTestament.book_numbers();
    let ordinals: &[&str] = if chapter.book_number <= last_old {
        &words.books
    } else {
        &words.letters
    };
    let ordinal = number
        .and_then(|number| usize::try_from(number).ok()?.checked_sub(1))
        .and_then(|index| ordinals.get(index));
    let Some(ordinal) = ordinal else {
        return name;
    };
    match name[1..].trim_start_matches(['.', ' ']) {
        "Samuel" => format!("{ordinal} {}", words.samuel),
        rest => format!("{ordinal} {rest}"),
    }
}

/// Jude or Philemon: nobody says "kapitola 1" there.
fn is_only_chapter(chapter: &Chapter) -> bool {
    let next_to_it = [&chapter.prev, &chapter.next];
    let mut others = next_to_it.into_iter().flatten();
    chapter.chapter == 1 && others.all(|place| place.book_code != chapter.book_code)
}

fn verses(words: &Words, spans: &[VerseSpan]) -> String {
    if let [VerseSpan { from, to }] = spans {
        if from == to {
            return format!("{} {from}", words.verse);
        }
    }
    let mut said: Vec<String> = spans
        .iter()
        .map(|span| match span {
            VerseSpan { from, to } if from == to => from.to_string(),
            VerseSpan { from, to } => format!("{from} {} {to}", words.to),
        })
        .collect();
    let last = said.pop().unwrap_or_default();
    let list = if said.is_empty() {
        last
    } else {
        format!("{} {} {last}", said.join(", "), words.and)
    };
    format!("{} {list}", words.verses)
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use presenter_api::study::reading::ChapterPlace;
    use presenter_core::bible::{canonical_book_by_number, BibleBookCanonical};

    use super::*;

    fn at(code: &str, number: u16, book: &str, chapter: u16) -> Chapter {
        let beside = |chapter| {
            Some(ChapterPlace {
                book_code: code.to_string(),
                chapter,
            })
        };
        Chapter {
            book_code: code.to_string(),
            book_number: number,
            book: book.to_string(),
            chapter,
            verse_count: 50,
            next: beside(chapter + 1),
            ..Chapter::default()
        }
    }

    fn spans(spans: &[(u16, u16)]) -> PlaceAsk {
        PlaceAsk {
            verses: spans
                .iter()
                .map(|&(from, to)| VerseSpan { from, to })
                .collect(),
            goes_on: false,
        }
    }

    fn slovak(chapter: &Chapter, verses: &[(u16, u16)]) -> String {
        said("sk", chapter, &spans(verses)).unwrap().unwrap()
    }

    #[test]
    fn a_place_is_the_book_the_chapter_and_the_verses() {
        let luke = at("LUK", 42, "Lukáš", 7);
        assert_eq!(
            slovak(&luke, &[(36, 49)]),
            "Lukáš, kapitola 7, verše 36 až 49."
        );
        assert_eq!(slovak(&luke, &[(3, 3)]), "Lukáš, kapitola 7, verš 3.");
        assert_eq!(slovak(&luke, &[(1, 50)]), "Lukáš, kapitola 7.");
        let john = at("JHN", 43, "Ján", 1);
        assert_eq!(
            slovak(&john, &[(1, 5), (9, 14), (16, 18)]),
            "Ján, kapitola 1, verše 1 až 5, 9 až 14 a 16 až 18."
        );
        assert_eq!(
            slovak(&john, &[(1, 5), (9, 9)]),
            "Ján, kapitola 1, verše 1 až 5 a 9."
        );
    }

    #[test]
    fn a_passage_that_goes_on_says_only_its_next_chapter() {
        let mut ask = spans(&[(1, 42)]);
        ask.goes_on = true;
        let john = at("JHN", 43, "Ján", 4);
        assert_eq!(
            said("sk", &john, &ask).unwrap().unwrap(),
            "Kapitola 4, verše 1 až 42."
        );
        ask.verses = spans(&[(1, 50)]).verses;
        assert_eq!(said("en", &john, &ask).unwrap().unwrap(), "Chapter 4.");
    }

    #[test]
    fn a_numbered_book_is_said_with_a_word_however_it_is_written() {
        for (written, number, heard) in [
            ("1 Korinťanom", 46, "Prvý Korinťanom"),
            ("2. Korinťanom", 47, "Druhý Korinťanom"),
            ("3. Jánov", 64, "Tretí Jánov"),
            ("1 Kráľov", 11, "Prvá Kráľov"),
            ("5. Mojžišova", 5, "Piata Mojžišova"),
            ("1. list Korinťanom", 46, "Prvý list Korinťanom"),
            ("Pieseň piesní; Veľpieseň", 22, "Pieseň piesní"),
            (
                "Zjavenie apoštola Jána (Apokalypsa)",
                66,
                "Zjavenie apoštola Jána",
            ),
        ] {
            let chapter = at("XXX", number, written, 2);
            assert_eq!(
                slovak(&chapter, &[(1, 50)]),
                format!("{heard}, kapitola 2.")
            );
        }
    }

    /// The names as the translations here have them.
    #[test]
    fn every_stored_name_is_words_only_with_the_right_ending() {
        let stored = include_str!("../../../../data/bible-book-names/presenter-stored.json");
        let stored: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(stored).unwrap();
        let heard = |translation: &str, language: &str| -> HashMap<&str, String> {
            let names = &stored[translation];
            let books = (1..=66).filter_map(canonical_book_by_number);
            let named = books.filter_map(|book| Some((book, names.get(book.code)?)));
            let book_heard = |(book, name): (BibleBookCanonical, &String)| {
                let chapter = at(book.code, book.number, name, 2);
                let words = said(language, &chapter, &spans(&[(1, 50)]));
                let sentence = words.unwrap().unwrap();
                let heard = sentence.split(',').next().unwrap_or_default();
                (book.code, heard.to_string())
            };
            named.map(book_heard).collect()
        };
        for (translation, language) in [
            ("slk-seb", "sk"),
            ("slk-roh", "sk"),
            ("slk-sevp", "sk"),
            ("slk-mil", "sk"),
            ("eng-kjv", "en"),
        ] {
            for (code, book) in heard(translation, language) {
                let is_words = |c: char| c.is_alphabetic() || c == ' ';
                let is_psalm = code == PSALMS;
                assert!(
                    is_psalm || book.chars().all(is_words),
                    "{translation}: {book}"
                );
                assert!(!book.contains("ýlist") && !book.contains("ílist"), "{book}");
            }
        }
        let sevp = heard("slk-sevp", "sk");
        assert_eq!(sevp["1SA"], "Prvá Samuelova");
        assert_eq!(sevp["2SA"], "Druhá Samuelova");
        assert_eq!(sevp["1CO"], "Prvý list apoštola Pavla Korintským");
        assert_eq!(sevp["3JN"], "Tretí list Jánov");
        assert_eq!(heard("eng-kjv", "en")["1SA"], "First Samuel");
    }

    #[test]
    fn a_psalm_and_a_book_of_one_chapter_have_no_chapter() {
        let psalm = at("PSA", 19, "Žalmy", 103);
        assert_eq!(slovak(&psalm, &[(1, 5)]), "Žalm 103, verše 1 až 5.");
        let mut jude = at("JUD", 65, "Júdov", 1);
        jude.next = Some(ChapterPlace {
            book_code: "REV".to_string(),
            chapter: 1,
        });
        assert_eq!(slovak(&jude, &[(3, 5)]), "Júdov, verše 3 až 5.");
    }

    #[test]
    fn a_place_is_said_in_the_language_of_the_translation() {
        let ask = spans(&[(36, 49)]);
        let english = at("1CO", 46, "1 Corinthians", 15);
        assert_eq!(
            said("en", &english, &ask).unwrap().unwrap(),
            "First Corinthians, chapter 15, verses 36 to 49."
        );
        for (code, number, written, heard) in [
            ("2SA", 10, "2. Samuelova", "Druhá Samuelova"),
            ("2PE", 61, "2. Petrova", "Druhá Petrova"),
        ] {
            assert_eq!(
                said("cs", &at(code, number, written, 7), &ask)
                    .unwrap()
                    .unwrap(),
                format!("{heard}, kapitola 7, verše 36 až 49.")
            );
        }
        assert_eq!(said("de", &english, &ask).unwrap(), None);
    }

    #[test]
    fn verses_the_chapter_does_not_have_are_refused() {
        let luke = at("LUK", 42, "Lukáš", 7);
        let many = vec![(1, 1); MOST_SPANS + 1];
        for wrong in [&[][..], &[(0, 3)], &[(5, 4)], &[(49, 51)], &many] {
            assert!(said("sk", &luke, &spans(wrong)).is_err(), "{wrong:?}");
        }
    }
}
