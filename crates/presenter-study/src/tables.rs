//! The places (#1048), the people (#1102) and the things (#1129) of the Bible,
//! embedded at build time from `data/{places,people,things}/*.json` and parsed
//! once on first use. `scripts/dev/gen_study_*.py` make the files; the places
//! come from OpenBible.info, the people from STEPBible.org (both CC BY 4.0).

use std::fmt::Display;
use std::sync::LazyLock;

use presenter_core::bible::people::{PeopleIndex, PersonMention, PersonRecord};
use presenter_core::bible::places::{PlaceIndex, PlaceLanguage, PlaceMention, PlaceRecord};
use presenter_core::bible::things::{ThingIndex, ThingMention, ThingRecord};
use presenter_kit::Refusal;


const LOG_TARGET: &str = "presenter::study::tables";

static PLACES: LazyLock<PlaceIndex> = LazyLock::new(|| {
    let table = include_str!("../../../data/places/places.json");
    or_empty("places", PlaceIndex::parse(table), PlaceIndex::len)
});
static PEOPLE: LazyLock<PeopleIndex> = LazyLock::new(|| {
    let table = include_str!("../../../data/people/people.json");
    or_empty("people", PeopleIndex::parse(table), PeopleIndex::len)
});
static THINGS: LazyLock<ThingIndex> = LazyLock::new(|| {
    let table = include_str!("../../../data/things/things.json");
    or_empty("things", ThingIndex::parse(table), ThingIndex::len)
});

/// A table that cannot be read marks nothing; the reader still works.
fn or_empty<T: Default>(
    table: &str,
    parsed: Result<T, impl Display>,
    entries: fn(&T) -> usize,
) -> T {
    match parsed {
        Ok(index) => {
            tracing::info!(target: LOG_TARGET, table, entries = entries(&index), "study table loaded");
            index
        }
        Err(err) => {
            tracing::error!(target: LOG_TARGET, table, error = %err, "study table unreadable: nothing of it is marked");
            T::default()
        }
    }
}

pub(crate) fn places() -> &'static PlaceIndex {
    &PLACES
}

pub(crate) fn people() -> &'static PeopleIndex {
    &PEOPLE
}

pub(crate) fn place(id: &str) -> Result<&'static PlaceRecord, Refusal> {
    let place = PLACES.place(id);
    place.ok_or_else(|| Refusal::not_there("Miesto neexistuje"))
}

pub(crate) fn person(id: &str) -> Result<&'static PersonRecord, Refusal> {
    let person = PEOPLE.person(id);
    person.ok_or_else(|| Refusal::not_there("Osoba neexistuje"))
}

pub(crate) fn thing(id: &str) -> Result<&'static ThingRecord, Refusal> {
    let thing = THINGS.thing(id);
    thing.ok_or_else(|| Refusal::not_there("Heslo neexistuje"))
}

/// What can be tapped in a verse.
#[derive(Debug, Default)]
pub(crate) struct VerseMarks {
    pub(crate) places: Vec<PlaceMention>,
    pub(crate) people: Vec<PersonMention>,
    pub(crate) things: Vec<ThingMention>,
}

/// The places, the people and the things a verse names, each word marked once.
/// A word that is both (Judah, Shechem) is the place where the place dataset
/// lists the verse, else the person named in that very verse, else the place.
/// A thing is only what is no name. A translation whose language the tables
/// have no forms of gets no marks.
pub(crate) fn verse_marks(translation: &str, at: (&str, u16, u16), text: &str) -> VerseMarks {
    let Some(language) = PlaceLanguage::of_translation(translation) else {
        return VerseMarks::default();
    };
    let (book, chapter, verse) = at;
    let here = format!("{book}.{chapter}.{verse}");
    let mut places = PLACES.mentions(language, at, text);
    let mut people = PEOPLE.mentions(language, at, text);
    places.retain(|mention| {
        let place = PLACES.place(&mention.id);
        let listed = place.is_some_and(|place| place.verses.contains(&here));
        listed || !people.iter().any(|p| p.own && p.word == mention.word)
    });
    people.retain(|person| !places.iter().any(|place| place.word == person.word));
    let mut things = THINGS.mentions(language, at, text);
    things.retain(|thing| {
        !places.iter().any(|place| place.word == thing.word)
            && !people.iter().any(|person| person.word == thing.word)
    });
    VerseMarks {
        places,
        people,
        things,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(marks: &VerseMarks) -> (Vec<&str>, Vec<&str>) {
        (
            marks.places.iter().map(|m| m.word.as_str()).collect(),
            marks.people.iter().map(|m| m.word.as_str()).collect(),
        )
    }

    #[test]
    fn the_embedded_tables_load() {
        assert!(places().len() > 900);
        assert_eq!(place("a0a52ec").unwrap().name, "Meteg-Amma");
        assert!(people().len() > 100);
        assert!(thing("cedar").is_ok());
        assert_eq!(
            place("a000000").unwrap_err().to_string(),
            "Miesto neexistuje"
        );
    }

    #[test]
    fn a_broken_table_marks_nothing_and_does_not_panic() {
        let broken = "{not json";
        assert!(or_empty("places", PlaceIndex::parse(broken), PlaceIndex::len).is_empty());
        assert!(or_empty("people", PeopleIndex::parse(broken), PeopleIndex::len).is_empty());
        assert!(or_empty("things", ThingIndex::parse(broken), ThingIndex::len).is_empty());
    }

    #[test]
    fn a_verse_marks_its_people_and_its_places() {
        let marks = verse_marks("slk-seb", ("RUT", 4, 17), "Obéda, otca Izaja, otca Dávida");
        assert_eq!(words(&marks), (vec![], vec!["Obéda", "Izaja", "Dávida"]));
        let marks = verse_marks("slk-seb", ("RUT", 1, 2), "Elímelech z Betlehema");
        assert_eq!(words(&marks), (vec!["Betlehema"], vec!["Elímelech"]));
        let marks = verse_marks("slk-seb", ("2SA", 8, 1), "a odobral im Meteg-Ammu.");
        assert_eq!(marks.places[0].id, "a0a52ec");
    }

    #[test]
    fn a_word_that_is_a_place_and_a_person_is_marked_once() {
        // Shechem the man took Dinah; Shechem the town is where Joseph went.
        let man = verse_marks("slk-seb", ("GEN", 34, 2), "Keď ju uvidel Šekem");
        assert_eq!(words(&man), (vec![], vec!["Šekem"]));
        let town = verse_marks("slk-roh", ("GEN", 37, 14), "a prišiel do Sichema");
        assert_eq!(words(&town), (vec!["Sichema"], vec![]));
    }

    #[test]
    fn a_thing_is_marked_only_where_the_word_is_no_name() {
        let things = |at, text| {
            let marks = verse_marks("slk-seb", at, text);
            marks.things.into_iter().map(|m| m.word).collect::<Vec<_>>()
        };
        assert_eq!(
            things(("1KI", 7, 14), "Bol to Chíram, pracoval s bronzom"),
            ["bronzom"]
        );
        // The Mount of Olives is a place.
        assert!(things(("ZEC", 14, 4), "na Olivovej hore").is_empty());
    }

    #[test]
    fn a_language_without_forms_gets_no_marks() {
        let marks = verse_marks("ces-csp", ("RUT", 4, 17), "Obeda, otce Jišaje, otce Davida");
        assert_eq!(words(&marks), (vec![], vec![]));
        assert!(marks.things.is_empty());
        let marks = verse_marks("ces-csp", ("2SA", 8, 1), "a odobral im Meteg-Ammu.");
        assert!(marks.places.is_empty());
    }
}
