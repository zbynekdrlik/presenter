//! The study reader's people (#1102), the pure half: the id a URL holds, the
//! folded line of forefathers, the verses by book and the Slovak words.
//! Host-tested with `cargo test --lib`.

use presenter_core::bible::people::{PersonRef, PersonYears, Sex, YearsKind};
use presenter_core::bible::places::PlaceVerse;

/// The longest id of the people's table fits (`test_gen_study_people.py` checks it).
const ID_BYTES: usize = 40;

/// The id of a person (`david-rut-4-17`) or a thing (`date-palm`, #1129) held in
/// place, so `StudySheet` stays `Copy`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TableId {
    bytes: [u8; ID_BYTES],
    len: u8,
}

impl TableId {
    pub fn parse(id: &str) -> Option<Self> {
        let fits = !id.is_empty()
            && id.len() <= ID_BYTES
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        fits.then(|| {
            let mut bytes = [0; ID_BYTES];
            bytes[..id.len()].copy_from_slice(id.as_bytes());
            Self {
                bytes,
                len: id.len() as u8,
            }
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl std::fmt::Debug for TableId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TableId({})", self.as_str())
    }
}

/// "Žil okolo …" / "Vládla okolo …": the words before the years.
pub fn years_words(years: &PersonYears, sex: Sex) -> &'static str {
    match (years.kind, sex) {
        (YearsKind::Lived, Sex::Male) => "Žil",
        (YearsKind::Lived, Sex::Female) => "Žila",
        (YearsKind::Reigned, Sex::Male) => "Vládol",
        (YearsKind::Reigned, Sex::Female) => "Vládla",
        (YearsKind::Appears, _) => "V Biblii vystupuje",
    }
}

/// 1 / 2-4 / more.
fn counted(count: usize, forms: [&'static str; 3]) -> String {
    let word = match count {
        1 => forms[0],
        2..=4 => forms[1],
        _ => forms[2],
    };
    format!("{count} {word}")
}

/// "3 bratia: Eliáb, Abinadáb, Šamma", at most `NAMES` of them.
pub fn siblings_line(siblings: &[PersonRef]) -> Option<String> {
    let all = |sex| siblings.iter().all(|one| one.sex == sex);
    let forms = if siblings.is_empty() {
        return None;
    } else if all(Sex::Male) {
        ["brat", "bratia", "bratov"]
    } else if all(Sex::Female) {
        ["sestra", "sestry", "sestier"]
    } else {
        ["súrodenec", "súrodenci", "súrodencov"]
    };
    let names = named(siblings.iter(), siblings.len());
    Some(format!("{}: {names}", counted(siblings.len(), forms)))
}

/// So many names stand for a longer list.
const NAMES: usize = 3;

fn named<'a>(people: impl Iterator<Item = &'a PersonRef>, total: usize) -> String {
    let names: Vec<&str> = people.take(NAMES).map(|p| p.name.as_str()).collect();
    let more = if total > names.len() { " \u{2026}" } else { "" };
    format!("{}{more}", names.join(", "))
}

/// The nearest forefathers always shown.
const NEAREST: usize = 3;

/// The forefathers as the tree shows them: the first, the folded middle and
/// the nearest. A middle of one is shown, a fold would be as long.
pub fn folded(ancestors: &[PersonRef]) -> (&[PersonRef], &[PersonRef], &[PersonRef]) {
    if ancestors.len() <= NEAREST + 2 {
        return (&[], &[], ancestors);
    }
    let (first, rest) = ancestors.split_at(1);
    let (middle, nearest) = rest.split_at(rest.len() - NEAREST);
    (first, middle, nearest)
}

/// "+ 28 generácií: Abrahám, Izák, Jákob …": those with a known year first,
/// they are the ones a reader knows.
pub fn fold_line(middle: &[PersonRef]) -> String {
    let dated: Vec<&PersonRef> = middle.iter().filter(|p| p.year.is_some()).collect();
    let names = if dated.len() < NAMES {
        named(middle.iter(), middle.len())
    } else {
        named(dated.into_iter(), middle.len())
    };
    let forms = ["generácia", "generácie", "generácií"];
    format!("+ {}: {names}", counted(middle.len(), forms))
}

/// The label over the partners who have no child in the table.
pub fn partners_label(of: Sex, count: usize) -> &'static str {
    match (of, count) {
        (Sex::Male, 1) => "Žena",
        (Sex::Male, _) => "Ženy",
        (Sex::Female, 1) => "Muž",
        (Sex::Female, _) => "Muži",
    }
}

/// The verses of one book, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookVerses {
    pub book: String,
    pub verses: Vec<PlaceVerse>,
}

pub fn by_book(verses: &[PlaceVerse]) -> Vec<BookVerses> {
    let mut books: Vec<BookVerses> = Vec::new();
    for verse in verses {
        match books.last_mut().filter(|held| held.book == verse.book_code) {
            Some(held) => held.verses.push(verse.clone()),
            None => books.push(BookVerses {
                book: verse.book_code.clone(),
                verses: vec![verse.clone()],
            }),
        }
    }
    books
}

/// A person with few verses shows them all at once.
const FEW: usize = 12;
const FIRST_OF_BOOK: usize = 3;

/// How many of a book's verses show before "+ N". A "+ 1" is never offered.
pub fn shown_of_book(of_book: usize, total: usize) -> usize {
    if total <= FEW || of_book <= FIRST_OF_BOOK + 1 {
        of_book
    } else {
        FIRST_OF_BOOK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, sex: Sex, year: Option<&str>) -> PersonRef {
        PersonRef {
            id: name.to_lowercase(),
            name: name.to_string(),
            sex,
            year: year.map(str::to_string),
        }
    }

    fn men(names: &[&str]) -> Vec<PersonRef> {
        names.iter().map(|n| person(n, Sex::Male, None)).collect()
    }

    #[test]
    fn an_id_round_trips_and_nothing_else_does() {
        let id = TableId::parse("david-rut-4-17").expect("id");
        assert_eq!(id.as_str(), "david-rut-4-17");
        for bad in ["", "David", "a/b", "a&b=1", &"x".repeat(41)] {
            assert_eq!(TableId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_long_line_folds_and_names_the_known_ones() {
        let mut line = men(&["Adam", "Šét", "Enóš", "Kénan"]);
        for name in ["Abrahám", "Izák", "Jákob"] {
            line.push(person(name, Sex::Male, Some("2000 pred Kr.")));
        }
        line.extend(men(&["Bóaz", "Obéd", "Izaj"]));
        let (first, middle, nearest) = folded(&line);
        assert_eq!((first.len(), middle.len(), nearest.len()), (1, 6, 3));
        assert_eq!(
            fold_line(middle),
            "+ 6 generácií: Abrahám, Izák, Jákob \u{2026}"
        );
        assert_eq!(fold_line(&middle[..2]), "+ 2 generácie: Šét, Enóš");
        let short = men(&["a", "b", "c", "d", "e"]);
        assert_eq!(folded(&short).2.len(), 5, "nothing to fold");
    }

    #[test]
    fn the_siblings_are_counted_in_slovak() {
        assert_eq!(siblings_line(&[]), None);
        assert_eq!(
            siblings_line(&men(&["Mojžiš"])),
            Some("1 brat: Mojžiš".to_string())
        );
        let mut mixed = men(&["Eliáb", "Abinadáb", "Šamma", "Ócem"]);
        mixed.push(person("Cerúja", Sex::Female, None));
        assert_eq!(
            siblings_line(&mixed),
            Some("5 súrodencov: Eliáb, Abinadáb, Šamma \u{2026}".to_string())
        );
    }

    #[test]
    fn the_verses_are_grouped_and_shortened_by_book() {
        let verse = |book: &str, verse| PlaceVerse {
            book_code: book.to_string(),
            chapter: 1,
            verse,
            verse_end: None,
        };
        let books = by_book(&[verse("RUT", 1), verse("RUT", 2), verse("1SA", 1)]);
        let held: Vec<_> = books
            .iter()
            .map(|b| (b.book.as_str(), b.verses.len()))
            .collect();
        assert_eq!(held, [("RUT", 2), ("1SA", 1)]);
        assert_eq!(shown_of_book(10, 12), 10, "few in all: shown");
        assert_eq!(shown_of_book(10, 80), 3);
        assert_eq!(shown_of_book(4, 80), 4, "no + 1");
    }

    #[test]
    fn the_years_have_their_verb() {
        let years = |kind| PersonYears {
            kind,
            label: String::new(),
            from: -1,
        };
        assert_eq!(years_words(&years(YearsKind::Lived), Sex::Female), "Žila");
        assert_eq!(years_words(&years(YearsKind::Reigned), Sex::Male), "Vládol");
        assert_eq!(partners_label(Sex::Female, 2), "Muži");
    }
}
