//! The guest's places (#1042): history, repeats, open sentences, the
//! translation named and the life of a place.

use chrono::{DateTime, Duration, TimeZone, Utc};

use super::*;
use crate::bible::resolver::BookRef;
use crate::listen::detect::Confidence;

const MAIN: &str = "slk-seb";

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 6, 10, 0, 0)
        .single()
        .unwrap()
        + Duration::seconds(seconds)
}

fn heard(
    mic: &str,
    (code, name, number): (&str, &str, u16),
    chapter: u16,
    verses: Option<(u16, u16)>,
    seconds: i64,
) -> Detection {
    Detection {
        mic_id: mic.to_string(),
        book: BookRef {
            code: code.to_string(),
            number,
            name: name.to_string(),
        },
        chapter,
        verse_start: verses.map(|v| v.0),
        verse_end: verses.map(|v| v.1),
        confidence: Confidence::Medium,
        heard: format!("heard at {seconds}"),
        said: format!("said at {seconds}"),
        language: Some("en".to_string()),
        numbering_may_differ: false,
        translation: None,
        at: at(seconds),
    }
}

const LUKE: (&str, &str, u16) = ("LUK", "Lukáš", 42);
const ROMANS: (&str, &str, u16) = ("ROM", "Rimanom", 45);
const JOHN: (&str, &str, u16) = ("JHN", "Ján", 43);
const ISAIAH: (&str, &str, u16) = ("ISA", "Izaiáš", 23);

fn labels(places: &GuestPlaces) -> Vec<String> {
    places.items().iter().map(|p| p.label.clone()).collect()
}

#[test]
fn the_history_keeps_every_place_newest_first() {
    let mut places = GuestPlaces::new();
    assert!(places.settle(
        "guest",
        &[heard("guest", ISAIAH, 40, Some((31, 31)), 0)],
        MAIN
    ));
    assert!(places.settle(
        "guest",
        &[heard("guest", JOHN, 3, Some((16, 17)), 300)],
        MAIN
    ));
    assert!(places.settle(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 540)],
        MAIN
    ));
    assert!(places.settle(
        "guest",
        &[heard("guest", LUKE, 24, Some((38, 49)), 660)],
        MAIN
    ));
    assert_eq!(
        labels(&places),
        [
            "Lukáš 24:38-49",
            "Rimanom 8:28",
            "Ján 3:16-17",
            "Izaiáš 40:31"
        ]
    );
    let newest = &places.items()[0];
    assert_eq!(newest.translation_code, MAIN);
    assert_eq!(newest.book_code, "LUK");
    assert!(!newest.open);
}

#[test]
fn a_place_said_again_moves_up_with_its_id_and_a_new_time() {
    let mut places = GuestPlaces::new();
    places.settle("guest", &[heard("guest", JOHN, 3, Some((16, 16)), 0)], MAIN);
    places.settle(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 60)],
        MAIN,
    );
    let john = places.items()[1].id;
    assert!(places.settle(
        "guest",
        &[heard("guest", JOHN, 3, Some((16, 18)), 120)],
        MAIN
    ));
    let items = places.items();
    assert_eq!(items.len(), 2, "never a second card for one place");
    assert_eq!(items[0].id, john);
    assert_eq!(
        items[0].label, "Ján 3:16-18",
        "the newest hearing names the passage"
    );
    assert_eq!(items[0].heard_at, at(120));
    // a whole chapter and a verse of it are the same place, refined
    places.settle("guest", &[heard("guest", LUKE, 24, None, 180)], MAIN);
    let luke = places.items()[0].id;
    places.settle(
        "guest",
        &[heard("guest", LUKE, 24, Some((38, 38)), 190)],
        MAIN,
    );
    assert_eq!(places.items()[0].id, luke);
    assert_eq!(places.items()[0].label, "Lukáš 24:38");
    assert_eq!(places.items().len(), 3);
    // another chapter is another place
    places.settle(
        "guest",
        &[heard("guest", LUKE, 23, Some((38, 38)), 200)],
        MAIN,
    );
    assert_eq!(places.items().len(), 4);
}

#[test]
fn an_open_sentence_shows_at_once_and_settles_into_the_same_place() {
    let mut places = GuestPlaces::new();
    places.settle(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 0)],
        MAIN,
    );
    // the tail grows: "Turn to Luke chapter 2" → "… chapter 24, verse 38"
    assert!(places.set_open("guest", &[heard("guest", LUKE, 2, None, 10)], MAIN));
    assert_eq!(labels(&places), ["Lukáš 2", "Rimanom 8:28"]);
    assert!(places.items()[0].open);
    assert!(places.set_open(
        "guest",
        &[heard("guest", LUKE, 24, Some((38, 38)), 11)],
        MAIN
    ));
    assert_eq!(
        labels(&places),
        ["Lukáš 24:38", "Rimanom 8:28"],
        "the tail's guess is replaced"
    );
    let open = places.items()[0].clone();
    // the same words in a later tail change nothing (no publish), and keep
    // its time
    let again = Detection {
        at: at(12),
        ..heard("guest", LUKE, 24, Some((38, 38)), 11)
    };
    assert!(!places.set_open("guest", &[again], MAIN));
    assert_eq!(places.items()[0].heard_at, open.heard_at);
    // the sentence closes: the same place, settled, same id
    assert!(places.settle(
        "guest",
        &[heard("guest", LUKE, 24, Some((38, 38)), 13)],
        MAIN
    ));
    let settled = &places.items()[0];
    assert_eq!(settled.id, open.id);
    assert!(!settled.open);
    assert_eq!(labels(&places), ["Lukáš 24:38", "Rimanom 8:28"]);
    // an open sentence that ends with nothing leaves nothing behind
    places.set_open("guest", &[heard("guest", ISAIAH, 4, None, 20)], MAIN);
    assert!(places.settle("guest", &[], MAIN));
    assert_eq!(labels(&places), ["Lukáš 24:38", "Rimanom 8:28"]);
}

#[test]
fn an_open_repeat_of_an_older_place_shows_it_on_top_without_a_second_card() {
    let mut places = GuestPlaces::new();
    places.settle(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 0)],
        MAIN,
    );
    places.settle(
        "guest",
        &[heard("guest", JOHN, 3, Some((16, 16)), 60)],
        MAIN,
    );
    let romans = places.items()[1].id;
    places.set_open(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 120)],
        MAIN,
    );
    let items = places.items();
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].id, items[0].open), (romans, true));
}

#[test]
fn the_translation_is_kept_and_a_late_name_fills_the_newest_place() {
    let mut places = GuestPlaces::new();
    let mut john = heard("guest", JOHN, 3, Some((16, 16)), 0);
    john.translation = Some("KJV".to_string());
    places.settle("guest", &[john], MAIN);
    // said again without a name: still KJV
    places.settle(
        "guest",
        &[heard("guest", JOHN, 3, Some((16, 16)), 30)],
        MAIN,
    );
    assert_eq!(places.items()[0].translation.as_deref(), Some("KJV"));
    // "Luke 24:38." then "I'm reading from the NIV." 4 s later
    places.settle(
        "guest",
        &[heard("guest", LUKE, 24, Some((38, 38)), 60)],
        MAIN,
    );
    assert!(places.name_translation("guest", "NIV", at(64)));
    assert_eq!(places.items()[0].translation.as_deref(), Some("NIV"));
    // never over a named one, never another mic's, never late
    assert!(!places.name_translation("guest", "ESV", at(65)));
    places.settle(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 100)],
        MAIN,
    );
    assert!(!places.name_translation("other", "ESV", at(101)));
    assert!(!places.name_translation("guest", "ESV", at(100 + LATE_TRANSLATION_SECS + 1)));
    assert_eq!(places.items()[0].translation, None);
}

#[test]
fn the_list_is_capped_and_old_places_expire() {
    let mut places = GuestPlaces::new();
    for chapter in 1..=25u16 {
        places.settle(
            "guest",
            &[heard("guest", JOHN, chapter, None, i64::from(chapter))],
            MAIN,
        );
    }
    assert_eq!(places.items().len(), MAX_PLACES);
    assert_eq!(places.items()[0].label, "Ján 25");
    assert!(
        !places.expire(at(25 + PLACE_LIFE_SECS - 30)),
        "nothing is old yet"
    );
    assert!(places.expire(at(25 + PLACE_LIFE_SECS)));
    assert_eq!(places.items().len(), 1);
    assert!(places.expire(at(30 + PLACE_LIFE_SECS * 2)));
    assert!(places.items().is_empty());
}

#[test]
fn a_place_serialises_in_camel_case() {
    let mut places = GuestPlaces::new();
    let mut luke = heard("guest", LUKE, 24, Some((38, 49)), 0);
    luke.translation = Some("NIV".to_string());
    places.settle("guest", &[luke], MAIN);
    let value = serde_json::to_value(&places.items()[0]).unwrap();
    assert_eq!(value["label"], "Lukáš 24:38-49");
    assert_eq!(value["bookCode"], "LUK");
    assert_eq!(value["verseStart"], 38);
    assert_eq!(value["verseEnd"], 49);
    assert_eq!(value["translation"], "NIV");
    assert_eq!(value["translationCode"], MAIN);
    assert_eq!(value["micId"], "guest");
    assert_eq!(value["open"], false);
    assert_eq!(value["heardAt"], "2026-12-06T10:00:00Z");
    let back: PlaceDto = serde_json::from_value(value).unwrap();
    assert_eq!(back, places.items()[0]);
}

fn ids(places: &GuestPlaces) -> Vec<u64> {
    places.items().iter().map(|p| p.id).collect()
}

fn unique(ids: &[u64]) -> bool {
    let mut seen = ids.to_vec();
    seen.sort_unstable();
    seen.dedup();
    seen.len() == ids.len()
}

/// Review of the lane (🔴): "Luke 24" on the list, then one sentence names
/// verse 38 AND verse 44 — both are kept, each with its own id.
#[test]
fn two_verses_of_a_known_chapter_in_one_sentence_are_two_places() {
    let mut places = GuestPlaces::new();
    places.settle("guest", &[heard("guest", LUKE, 24, None, 0)], MAIN);
    let chapter = places.items()[0].id;
    let both = [
        heard("guest", LUKE, 24, Some((38, 38)), 10),
        heard("guest", LUKE, 24, Some((44, 44)), 10),
    ];
    // the open sentence: two rows, never one id twice
    assert!(places.set_open("guest", &both, MAIN));
    assert_eq!(labels(&places), ["Lukáš 24:44", "Lukáš 24:38"]);
    assert!(unique(&ids(&places)), "{:?}", ids(&places));
    // closed: both settle, the chapter refined into 24:38 (its id)
    assert!(places.settle("guest", &both, MAIN));
    assert_eq!(labels(&places), ["Lukáš 24:44", "Lukáš 24:38"]);
    assert!(unique(&ids(&places)));
    assert_eq!(places.items()[1].id, chapter);
    // a settled range named again verse by verse: two places too
    let mut range = GuestPlaces::new();
    range.settle("guest", &[heard("guest", JOHN, 3, Some((16, 18)), 0)], MAIN);
    range.settle(
        "guest",
        &[
            heard("guest", JOHN, 3, Some((16, 16)), 5),
            heard("guest", JOHN, 3, Some((18, 18)), 5),
        ],
        MAIN,
    );
    assert_eq!(labels(&range), ["Ján 3:18", "Ján 3:16"]);
    assert!(unique(&ids(&range)));
}

#[test]
fn a_growing_tail_is_no_change_and_two_mics_show_one_place_once() {
    let mut places = GuestPlaces::new();
    places.settle(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 0)],
        MAIN,
    );
    let first = heard("guest", JOHN, 3, Some((16, 16)), 10);
    assert!(places.set_open("guest", std::slice::from_ref(&first), MAIN));
    let longer = Detection {
        heard: "…John 3:16 for God so loved…".to_string(),
        said: "John 3:16".to_string(),
        at: at(11),
        ..first
    };
    assert!(
        !places.set_open("guest", &[longer], MAIN),
        "only the heard words grew: no event"
    );
    // two foreign mics repeat Romans 8:28 at once: one row
    places.set_open(
        "guest",
        &[heard("guest", ROMANS, 8, Some((28, 28)), 12)],
        MAIN,
    );
    places.set_open(
        "other",
        &[heard("other", ROMANS, 8, Some((28, 28)), 13)],
        MAIN,
    );
    assert!(unique(&ids(&places)), "{:?}", ids(&places));
    assert_eq!(labels(&places), ["Rimanom 8:28"]);
}

#[test]
fn a_place_keeps_every_closed_wording_and_an_open_sentence_adds_none() {
    let mut places = GuestPlaces::new();
    let chapter = Detection {
        said: "Luke chapter 24".to_string(),
        ..heard("guest", LUKE, 24, None, 0)
    };
    places.settle("guest", &[chapter], MAIN);
    assert_eq!(places.items()[0].said, ["Luke chapter 24"]);
    // the tail of the next sentence: no new words while it may still change
    let open = Detection {
        said: "verse thirty".to_string(),
        ..heard("guest", LUKE, 24, Some((30, 30)), 4)
    };
    places.set_open("guest", &[open], MAIN);
    assert_eq!(places.items()[0].said, ["Luke chapter 24"]);
    // it closes: the refinement keeps the first words and adds its own
    let verse = Detection {
        said: "verse 38".to_string(),
        ..heard("guest", LUKE, 24, Some((38, 38)), 5)
    };
    assert!(places.settle("guest", std::slice::from_ref(&verse), MAIN));
    let items = places.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].said, ["Luke chapter 24", "verse 38"]);
    // the same words again stay once and move last; at most MAX_SAID kept
    places.settle("guest", std::slice::from_ref(&verse), MAIN);
    for (n, words) in ["Luke 24:38", "Luke 24, 38", "verse 38", "Luke twenty-four"]
        .into_iter()
        .enumerate()
    {
        let again = Detection {
            said: words.to_string(),
            ..heard("guest", LUKE, 24, Some((38, 38)), 10 + n as i64)
        };
        places.settle("guest", &[again], MAIN);
    }
    assert_eq!(
        places.items()[0].said,
        ["Luke 24:38", "Luke 24, 38", "verse 38", "Luke twenty-four"]
    );
    assert_eq!(places.items()[0].said.len(), MAX_SAID);
    // an older server's list without the field still reads
    let mut json = serde_json::to_value(&places.items()[0]).unwrap();
    json.as_object_mut().unwrap().remove("said");
    let old: PlaceDto = serde_json::from_value(json).unwrap();
    assert!(old.said.is_empty());
}
