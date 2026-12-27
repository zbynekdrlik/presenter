//! The line of a sermon's text that names a place: `Žalm 103:2-5 (SEB)`.

use super::label::translation_short_code;
use crate::bible::canonical_book_by_code;
use crate::bible::resolver::{resolve_book_name, MatchKind};
use crate::bible::BibleReference;

/// A passage of one chapter, as its line names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub book: String,
    pub book_code: &'static str,
    pub book_number: u16,
    pub chapter: u16,
    /// The first and the last verse.
    pub verses: (u16, u16),
    /// `SEB`; None = the line names no translation.
    pub translation: Option<String>,
}

impl Place {
    /// Its verses, for a read of a translation.
    #[must_use]
    pub fn reference(&self) -> BibleReference {
        BibleReference {
            book: self.book.clone(),
            book_code: Some(self.book_code.to_string()),
            book_number: Some(self.book_number),
            chapter: self.chapter,
            verse_start: self.verses.0,
            verse_end: self.verses.1,
        }
    }

    /// The place a line names. Only a whole reference with a book's own name
    /// or short form is one: a verse that ends in `3:16` stays text.
    #[must_use]
    pub fn read(line: &str) -> Option<Self> {
        let line = line.trim();
        let (reference, translation) = match line
            .strip_suffix(')')
            .and_then(|line| line.rsplit_once(" ("))
        {
            Some((reference, code)) if is_code(code) => (reference, Some(code.to_uppercase())),
            Some(_) => return None,
            None => (line, None),
        };
        let (book, numbers) = reference.trim_end().rsplit_once(' ')?;
        let (chapter, verses) = numbers.split_once([':', ','])?;
        let (first, last) = verses.split_once(['-', '–']).unwrap_or((verses, verses));
        let number = |text: &str| text.parse::<u16>().ok().filter(|number| *number > 0);
        let (chapter, first, last) = (number(chapter)?, number(first)?, number(last)?);
        if last < first {
            return None;
        }
        let book = book.trim();
        let known = resolve_book_name(book)
            .filter(|found| found.kind == MatchKind::Exact && found.penalty == 0)?;
        let canon = canonical_book_by_code(&known.code)?;
        Some(Self {
            book: book.to_string(),
            book_code: canon.code,
            book_number: canon.number,
            chapter,
            verses: (first, last),
            translation,
        })
    }

    /// A place of the translation `code` (`slk-seb`), its book named as that
    /// translation names it. None = no such book.
    #[must_use]
    pub fn new(
        book: &str,
        book_code: &str,
        chapter: u16,
        verses: (u16, u16),
        code: &str,
    ) -> Option<Self> {
        let canon = canonical_book_by_code(book_code)?;
        let named = Self {
            book: book.trim().to_string(),
            book_code: canon.code,
            book_number: canon.number,
            chapter,
            verses,
            translation: Some(translation_short_code(code)),
        };
        // The line is all that is stored: a name that would not be read back
        // as this book gives way to one that is.
        let holds = |place: &Self| {
            Self::read(&place.line()).is_some_and(|read| read.book_code == place.book_code)
        };
        if holds(&named) {
            return Some(named);
        }
        let plain = Self {
            book: canon.english_name.to_string(),
            ..named
        };
        holds(&plain).then_some(plain)
    }

    #[must_use]
    pub fn line(&self) -> String {
        let (first, last) = self.verses;
        let mut line = format!("{} {}:{first}", self.book, self.chapter);
        if last > first {
            line.push_str(&format!("-{last}"));
        }
        if let Some(code) = &self.translation {
            line.push_str(&format!(" ({code})"));
        }
        line
    }
}

fn is_code(text: &str) -> bool {
    (2..=8).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_reference_is_a_place() {
        let place = Place::read("  1 Korinťanom 1:25-30 (seb) ").expect("a place");
        assert_eq!((place.book_code, place.book_number), ("1CO", 46));
        assert_eq!((place.chapter, place.verses), (1, (25, 30)));
        assert_eq!(place.translation.as_deref(), Some("SEB"));
        assert_eq!(place.line(), "1 Korinťanom 1:25-30 (SEB)");
        for (line, read) in [
            ("Ján 3:16", "Ján 3:16"),
            ("Jn 3,16", "Jn 3:16"),
            ("Žalm 103:2–5 (ROH)", "Žalm 103:2-5 (ROH)"),
            ("Pieseň 2:1 (SEB)", "Pieseň 2:1 (SEB)"),
        ] {
            let place = Place::read(line).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(place.line(), read);
        }
    }

    #[test]
    fn everything_else_is_text() {
        for line in [
            "",
            "Žalm 103",
            "Žalm",
            "Vizia 4:2",
            "3 a Boh povedal",
            "3 ako píše Ján 3:16",
            "Ján 3:16 a ďalej",
            "Ján 3:16-14 (SEB)",
            "Ján 0:1",
            "Ján 3:16 (nie je kód)",
            "o 10:30",
            "Téma 1:",
        ] {
            assert_eq!(Place::read(line), None, "{line}");
        }
    }

    #[test]
    fn a_name_the_line_could_not_give_back_is_replaced() {
        let known = Place::new("Hebrejom", "HEB", 11, (1, 2), "slk-seb").expect("a book");
        assert_eq!(known.line(), "Hebrejom 11:1-2 (SEB)");
        let odd = Place::new("Neznámy názov", "HEB", 11, (1, 1), "slk-seb").expect("a book");
        assert_eq!(odd.line(), "Hebrews 11:1 (SEB)");
        assert_eq!(Place::new("Hebrejom", "XXX", 1, (1, 1), "slk-seb"), None);
    }
}
