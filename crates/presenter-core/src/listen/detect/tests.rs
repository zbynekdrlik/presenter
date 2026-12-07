//! Verse detection (#852 C4): the corpus (`testdata/corpus.json`, every
//! §22.8 case), per-mic memory, numbering, translation names and the list.

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::Deserialize;

use super::suggestions::{mic_label, Added, SuggestionList, MAX_SUGGESTIONS};
use super::*;
use crate::bible::resolver::BookStructure;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BookDto {
    book: String,
    code: String,
    number: u16,
    chapters: Vec<ChapterDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    number: u16,
    verse_count: u16,
}

fn structure(json: &str) -> Versification {
    let books: Vec<BookDto> = serde_json::from_str(json).unwrap();
    Versification::new(
        books
            .into_iter()
            .map(|book| {
                let mut chapters = book.chapters;
                chapters.sort_by_key(|chapter| chapter.number);
                BookStructure {
                    code: book.code,
                    number: book.number,
                    name: book.book,
                    verse_counts: chapters.iter().map(|c| c.verse_count).collect(),
                }
            })
            .collect(),
    )
}

fn seb() -> Versification {
    structure(include_str!(
        "../../bible/resolver/testdata/structure-slk-seb.json"
    ))
}

fn kjv() -> Versification {
    structure(include_str!(
        "../../bible/resolver/testdata/structure-eng-kjv.json"
    ))
}

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 29, 10, 0, 0)
        .single()
        .unwrap()
        + Duration::seconds(seconds)
}

fn sentence(mic: &str, text: &str, language: Option<&str>, seconds: i64) -> HeardSentence {
    HeardSentence {
        mic_id: mic.to_string(),
        text: text.to_string(),
        language: language.map(str::to_string),
        at: at(seconds),
    }
}

/// `JHN 3:16`, `MAT 5`, `MAT 5:13-16`.
fn short(detection: &Detection) -> String {
    let code = &detection.book.code;
    let chapter = detection.chapter;
    match (detection.verse_start, detection.verse_end) {
        (Some(first), Some(last)) if last > first => format!("{code} {chapter}:{first}-{last}"),
        (Some(first), _) => format!("{code} {chapter}:{first}"),
        (None, _) => format!("{code} {chapter}"),
    }
}

#[derive(Deserialize)]
struct Case {
    note: String,
    lang: Option<String>,
    text: String,
    expect: Vec<String>,
}

#[test]
fn every_corpus_sentence_detects_exactly_its_references() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("testdata/corpus.json")).unwrap();
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut failures = Vec::new();
    for case in &cases {
        let mut detector = Detector::new();
        let heard = sentence("dante-mic-1", &case.text, case.lang.as_deref(), 0);
        let got: Vec<String> = detector
            .detect(&heard, structures)
            .iter()
            .map(short)
            .collect();
        if got != case.expect {
            failures.push(format!(
                "{} — {:?}: got {got:?}, want {:?} (tokens {:?})",
                case.note,
                case.text,
                case.expect,
                debug_tokens(&case.text)
            ));
        }
    }
    assert!(cases.len() >= 30, "the corpus has {} cases", cases.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn spoken_numbers_become_numbers_in_both_languages() {
    assert_eq!(debug_tokens("three sixteen"), ["#3", "#16"]);
    assert_eq!(debug_tokens("one hundred nineteen"), ["#119"]);
    assert_eq!(debug_tokens("twenty three"), ["#23"]);
    assert_eq!(debug_tokens("first Corinthians"), ["#1.", "corinthians"]);
    assert_eq!(debug_tokens("šestnásty verš"), ["#16.", "vers"]);
    assert_eq!(
        debug_tokens("v trinástej kapitole"),
        ["v", "#13.", "kapitole"]
    );
    assert_eq!(debug_tokens("dvadsiaty prvý"), ["#21."]);
    assert_eq!(debug_tokens("stodevätnásty"), ["#119."]);
    assert_eq!(debug_tokens("dvadsať jeden"), ["#21"]);
    assert_eq!(debug_tokens("Ján 3,16"), ["jan", "#3", ",", "#16"]);
    assert_eq!(debug_tokens("16. verš"), ["#16.", "vers"]);
    assert_eq!(debug_tokens("13 až 16"), ["#13", "-", "#16"]);
    // `sté` would be "you are": never a number.
    assert_eq!(debug_tokens("ste"), ["ste"]);
}

#[test]
fn a_translation_name_is_one_barrier() {
    assert_eq!(
        debug_tokens("2 King James. 1:2."),
        ["#2", "<tr>", "|", "#1", ":", "#2", "|"]
    );
    assert_eq!(debug_tokens("the Amplified classic"), ["the", "<tr>"]);
    assert_eq!(debug_tokens("NKJV"), ["<tr>"]);
}

#[test]
fn verse_five_reads_the_mics_last_book_and_chapter_with_low_confidence() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let first = detector.detect(
        &sentence("guest", "Open to John 3:16.", Some("en"), 0),
        structures,
    );
    assert_eq!(first.iter().map(short).collect::<Vec<_>>(), ["JHN 3:16"]);
    assert_eq!(first[0].confidence, Confidence::Medium);
    let next = detector.detect(
        &sentence("guest", "Now look at verse five.", Some("en"), 60),
        structures,
    );
    assert_eq!(next.iter().map(short).collect::<Vec<_>>(), ["JHN 3:5"]);
    assert_eq!(next[0].confidence, Confidence::Low);
    // Another mic never borrows the guest's book.
    let other = detector.detect(
        &sentence("dante-mic-2", "Piaty verš.", Some("sk"), 61),
        structures,
    );
    assert!(other.is_empty(), "{other:?}");
    // Slovak ordinal on the same mic: "šiesty verš".
    let slovak = detector.detect(
        &sentence("guest", "A šiesty verš.", Some("sk"), 90),
        structures,
    );
    assert_eq!(slovak.iter().map(short).collect::<Vec<_>>(), ["JHN 3:6"]);
    // "chapter four" keeps the book.
    let chapter = detector.detect(
        &sentence("guest", "Chapter four.", Some("en"), 100),
        structures,
    );
    assert_eq!(chapter.iter().map(short).collect::<Vec<_>>(), ["JHN 4"]);
}

#[test]
fn the_memory_ends_after_two_minutes() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let first = detector.detect(&sentence("guest", "John 3:16.", Some("en"), 0), structures);
    assert_eq!(first.len(), 1);
    let late = detector.detect(
        &sentence("guest", "Verse five.", Some("en"), MEMORY_WINDOW_SECS + 1),
        structures,
    );
    assert!(late.is_empty(), "{late:?}");
}

#[test]
fn the_book_of_acts_alone_makes_no_card_but_its_chapter_later_does() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let book = detector.detect(
        &sentence("guest", "Turn to the book of Acts.", Some("en"), 0),
        structures,
    );
    assert!(book.is_empty(), "{book:?}");
    let chapter = detector.detect(
        &sentence("guest", "Chapter two, verse one.", Some("en"), 5),
        structures,
    );
    assert_eq!(chapter.iter().map(short).collect::<Vec<_>>(), ["ACT 2:1"]);
    assert_eq!(chapter[0].confidence, Confidence::Low);
}

#[test]
fn a_card_names_the_main_translations_book_and_quotes_what_was_heard() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let text = "Brothers and sisters, this morning I want you to turn with me to John three sixteen, the most famous verse of the whole Bible.";
    let found = detector.detect(&sentence("dante-mic-1", text, Some("en"), 0), structures);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].book.code, "JHN");
    assert_eq!(found[0].book.name, main.book("JHN").unwrap().name);
    assert!(
        found[0].heard.contains("John three sixteen"),
        "{}",
        found[0].heard
    );
    assert!(found[0].heard.starts_with('…'), "{}", found[0].heard);
    assert!(found[0].heard.chars().count() <= 100, "{}", found[0].heard);
    assert!(!found[0].numbering_may_differ);
}

#[test]
fn a_kjv_numbered_chapter_that_differs_in_the_main_translation_is_flagged() {
    let (main, english) = (seb(), kjv());
    let differing = english
        .books()
        .iter()
        .find_map(|book| {
            let main_book = main.book(&book.code)?;
            (1..=book.chapter_count()).find_map(|chapter| {
                let theirs = book.verse_count(chapter)?;
                let ours = main_book.verse_count(chapter)?;
                (theirs > ours).then(|| (book.code.clone(), book.name.clone(), chapter, theirs))
            })
        })
        .unwrap();
    let (code, name, chapter, last) = differing;
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let text = format!("{name} {chapter}:{last}.");
    let found = detector.detect(&sentence("guest", &text, Some("en"), 0), structures);
    assert_eq!(found.len(), 1, "{text}: {found:?}");
    assert_eq!(found[0].book.code, code);
    assert!(found[0].numbering_may_differ);
    // The same words in Slovak speech resolve against the main translation:
    // that verse does not exist there, so nothing.
    let slovak = Detector::new().detect(&sentence("dante-mic-1", &text, Some("sk"), 0), structures);
    assert!(slovak.is_empty(), "{slovak:?}");
}

fn detection(
    mic: &str,
    code: &str,
    chapter: u16,
    verses: Option<(u16, u16)>,
    seconds: i64,
) -> Detection {
    Detection {
        mic_id: mic.to_string(),
        book: BookRef {
            code: code.to_string(),
            number: 43,
            name: "Ján".to_string(),
        },
        chapter,
        verse_start: verses.map(|v| v.0),
        verse_end: verses.map(|v| v.1),
        confidence: Confidence::Medium,
        heard: format!("heard at {seconds}"),
        said: String::new(),
        language: Some("en".to_string()),
        numbering_may_differ: false,
        translation: None,
        at: at(seconds),
    }
}

#[test]
fn the_list_refreshes_a_passage_fuses_two_mics_and_expires_after_its_lifetime() {
    let mut list = SuggestionList::new();
    assert_eq!(
        list.add(
            &detection("dante-mic-1", "JHN", 3, Some((16, 16)), 0),
            "slk-seb",
            String::new(),
            false
        ),
        Added::New
    );
    assert_eq!(list.items()[0].label, "Ján 3:16");
    assert_eq!(list.items()[0].mic_label, "mic 1");
    assert_eq!(list.items()[0].translation_code, "slk-seb");
    // Same passage from another mic within 20 s: ONE card, high confidence.
    assert_eq!(
        list.add(
            &detection("dante-mic-2", "JHN", 3, Some((16, 17)), 10),
            "slk-seb",
            String::new(),
            false
        ),
        Added::Refreshed
    );
    let items = list.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].confidence, Confidence::High);
    assert_eq!(items[0].mic_label, "mic 2 + mic 1");
    assert_eq!(items[0].heard, "heard at 10");
    // A new passage goes first.
    list.add(
        &detection("dante-mic-1", "JHN", 4, None, 20),
        "slk-seb",
        String::new(),
        false,
    );
    assert_eq!(list.items()[0].label, "Ján 4");
    assert_eq!(list.items()[0].id, 2);
    // A service's history: 3 h after the last hearing a card goes (#1043).
    assert_eq!(SUGGESTION_TTL_SECS_FOR_TEST, 3 * 3600);
    assert!(!list.expire(at(10 + SUGGESTION_TTL_SECS_FOR_TEST - 1)));
    assert!(list.expire(at(10 + SUGGESTION_TTL_SECS_FOR_TEST)));
    assert_eq!(list.items().len(), 1);
    assert!(list.expire(at(20 + SUGGESTION_TTL_SECS_FOR_TEST)));
    assert!(list.is_empty());
}

const SUGGESTION_TTL_SECS_FOR_TEST: i64 = suggestions::SUGGESTION_TTL_SECS;

#[test]
fn a_late_second_mic_is_no_fusion() {
    let mut list = SuggestionList::new();
    list.add(
        &detection("dante-mic-1", "JHN", 3, Some((16, 16)), 0),
        "slk-seb",
        String::new(),
        false,
    );
    list.add(
        &detection("dante-mic-2", "JHN", 3, Some((16, 16)), 21),
        "slk-seb",
        String::new(),
        false,
    );
    assert_eq!(list.items()[0].confidence, Confidence::Medium);
}

#[test]
fn a_passage_on_the_wall_is_marked_not_repeated() {
    let mut list = SuggestionList::new();
    list.add(
        &detection("guest", "JHN", 3, Some((16, 16)), 0),
        "slk-seb",
        String::new(),
        false,
    );
    assert!(list.mark_shown("JHN", 3, 15, 17));
    assert!(!list.mark_shown("JHN", 3, 15, 17));
    assert!(list.items()[0].already_shown);
    // Heard again after it was shown: still the one card, still marked.
    list.add(
        &detection("guest", "JHN", 3, Some((16, 16)), 30),
        "slk-seb",
        String::new(),
        false,
    );
    assert_eq!(list.items().len(), 1);
    assert!(list.items()[0].already_shown);
    // A new passage that is already on the wall arrives marked.
    list.add(
        &detection("guest", "JHN", 5, Some((1, 1)), 40),
        "slk-seb",
        String::new(),
        true,
    );
    assert!(list.items()[0].already_shown);
}

#[test]
fn the_list_keeps_the_newest_cards_only() {
    let mut list = SuggestionList::new();
    let last = u16::try_from(MAX_SUGGESTIONS).unwrap() + 2;
    assert_eq!(MAX_SUGGESTIONS, 30, "a service's history (#1043)");
    for chapter in 1..=last {
        list.add(
            &detection("guest", "JHN", chapter, None, i64::from(chapter)),
            "slk-seb",
            String::new(),
            false,
        );
    }
    let items = list.items();
    assert_eq!(items.len(), MAX_SUGGESTIONS);
    assert_eq!(items[0].chapter, last);
    assert_eq!(items[MAX_SUGGESTIONS - 1].chapter, 3, "the two oldest went");
}

#[test]
fn the_newest_card_takes_a_known_speaker_and_keeps_it_when_unknown() {
    use crate::listen::ai_tips::Speaker;
    let mut list = SuggestionList::new();
    list.set_newest_speaker(Some(Speaker::Guest));
    assert!(list.is_empty(), "no card, nothing to name");
    list.add(
        &detection("dante-mic-1", "JHN", 3, Some((16, 16)), 0),
        "slk-seb",
        String::new(),
        false,
    );
    assert_eq!(list.items()[0].speaker, None);
    list.set_newest_speaker(Some(Speaker::Guest));
    list.add(
        &detection("dante-mic-2", "ROM", 8, Some((28, 28)), 5),
        "slk-seb",
        String::new(),
        false,
    );
    list.set_newest_speaker(Some(Speaker::Interpreter));
    assert_eq!(list.items()[0].speaker, Some(Speaker::Interpreter));
    assert_eq!(list.items()[1].speaker, Some(Speaker::Guest));
    // John 3:16 heard again by an unknown speaker: refreshed, still the guest's.
    list.add(
        &detection("dante-mic-3", "JHN", 3, Some((16, 16)), 60),
        "slk-seb",
        String::new(),
        false,
    );
    list.set_newest_speaker(None);
    assert_eq!(list.items()[0].label, "Ján 3:16");
    assert_eq!(list.items()[0].speaker, Some(Speaker::Guest));
    let value = serde_json::to_value(&list.items()[0]).unwrap();
    assert_eq!(value["speaker"], "guest");
}

#[test]
fn mic_labels_name_the_handheld() {
    assert_eq!(mic_label("dante-mic-3"), "mic 3");
    assert_eq!(mic_label("guest"), "guest");
}

#[test]
fn a_suggestion_has_the_shared_camel_case_shape() {
    let mut list = SuggestionList::new();
    list.add(
        &detection("dante-mic-1", "JHN", 3, Some((16, 16)), 0),
        "slk-seb",
        String::new(),
        false,
    );
    let value = serde_json::to_value(&list.items()[0]).unwrap();
    assert_eq!(value["bookCode"], "JHN");
    assert_eq!(value["verseStart"], 16);
    assert_eq!(value["micLabel"], "mic 1");
    assert_eq!(value["confidence"], "medium");
    assert_eq!(value["numberingMayDiffer"], false);
    assert_eq!(value["alreadyShown"], false);
    assert_eq!(value["translationCode"], "slk-seb");
    assert!(value["expiresAt"].is_string());
}

#[test]
fn a_remembered_book_without_a_chapter_takes_no_relative_verse() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let book = detector.detect(
        &sentence("guest", "Turn to the book of Acts.", Some("en"), 0),
        structures,
    );
    assert!(book.is_empty(), "{book:?}");
    let song = detector.detect(
        &sentence(
            "guest",
            "Let's sing the second verse again.",
            Some("en"),
            10,
        ),
        structures,
    );
    assert!(song.is_empty(), "{song:?}");
}

#[test]
fn a_refreshed_card_takes_the_newest_verses() {
    let mut list = SuggestionList::new();
    list.add(
        &detection("guest", "JHN", 3, Some((16, 16)), 0),
        "slk-seb",
        String::new(),
        false,
    );
    list.add(
        &detection("guest", "JHN", 3, Some((16, 18)), 5),
        "slk-seb",
        String::new(),
        false,
    );
    let items = list.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].label, "Ján 3:16-18");
    assert_eq!(items[0].verse_end, Some(18));
}

#[test]
fn a_sentence_cut_after_a_number_dot_is_read_with_the_next_one() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    // The assembler closes at "2." — the book comes in the next sentence.
    let first = detector.detect(
        &sentence("dante-mic-1", "Čítame 2.", Some("sk"), 0),
        structures,
    );
    assert!(first.is_empty(), "{first:?}");
    let next = detector.detect(
        &sentence("dante-mic-1", "Korinťanom 5, 17.", Some("sk"), 2),
        structures,
    );
    assert_eq!(next.iter().map(short).collect::<Vec<_>>(), ["2CO 5:17"]);
    // "28." then "verš.": the card comes at once, and again with its keyword.
    let verse = detector.detect(
        &sentence("dante-mic-1", "Rimanom 8, 28.", Some("sk"), 10),
        structures,
    );
    assert_eq!(verse.iter().map(short).collect::<Vec<_>>(), ["ROM 8:28"]);
    let keyword = detector.detect(
        &sentence("dante-mic-1", "verš.", Some("sk"), 11),
        structures,
    );
    assert_eq!(keyword.iter().map(short).collect::<Vec<_>>(), ["ROM 8:28"]);
    // Another mic, or too late, is never joined.
    let other = detector.detect(
        &sentence("dante-mic-2", "Čítame 1.", Some("sk"), 20),
        structures,
    );
    assert!(other.is_empty());
    let late = detector.detect(
        &sentence(
            "dante-mic-2",
            "Korinťanom 5, 17.",
            Some("sk"),
            20 + CARRY_WINDOW_SECS + 1,
        ),
        structures,
    );
    // Too late: read alone, exactly as a fresh detector reads it — never as
    // the carried "1." would make it.
    let alone = Detector::new().detect(
        &sentence("x", "Korinťanom 5, 17.", Some("sk"), 0),
        structures,
    );
    assert_eq!(
        late.iter().map(short).collect::<Vec<_>>(),
        alone.iter().map(short).collect::<Vec<_>>()
    );
    assert_ne!(late.iter().map(short).collect::<Vec<_>>(), ["1CO 5:17"]);
}

#[test]
fn a_chapter_then_a_capital_verse_sentence_keeps_both() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let mut detector = Detector::new();
    let chapter = detector.detect(
        &sentence("guest", "Turn to John 3.", Some("en"), 0),
        structures,
    );
    assert_eq!(chapter.iter().map(short).collect::<Vec<_>>(), ["JHN 3"]);
    let verse = detector.detect(
        &sentence("guest", "Verse 16 says it.", Some("en"), 2),
        structures,
    );
    // Joined with the carried "…John 3." the verse reads as JHN 3 again and
    // the relative "Verse 16" of the same mic.
    let got: Vec<String> = verse.iter().map(short).collect();
    assert!(got.contains(&"JHN 3:16".to_string()), "{got:?}");
}

#[test]
fn a_low_hearing_inside_a_range_keeps_the_range() {
    let mut list = SuggestionList::new();
    list.add(
        &detection("guest", "JHN", 3, Some((16, 18)), 0),
        "slk-seb",
        String::new(),
        false,
    );
    let mut low = detection("guest", "JHN", 3, Some((17, 17)), 5);
    low.confidence = Confidence::Low;
    list.add(&low, "slk-seb", String::new(), false);
    assert_eq!(list.items()[0].label, "Ján 3:16-18");
}

fn english_detect(detector: &mut Detector, text: &str) -> Vec<Detection> {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    detector.detect(&sentence("guest", text, Some("en"), 0), structures)
}

#[test]
fn the_translation_named_after_a_reference_rides_on_it() {
    let found = english_detect(
        &mut Detector::new(),
        "Turn with me to Luke chapter 24, from verse 38, I'm reading from the NIV.",
    );
    assert_eq!(found.iter().map(short).collect::<Vec<_>>(), ["LUK 24:38"]);
    assert_eq!(found[0].translation.as_deref(), Some("NIV"));
}

#[test]
fn each_reference_takes_the_translation_next_to_it_never_past_another() {
    let found = english_detect(
        &mut Detector::new(),
        "In the King James, John 3:16 says it, and Romans 8:28 in the NIV, then Psalm 23:1.",
    );
    let got: Vec<(String, Option<String>)> = found
        .iter()
        .map(|d| (short(d), d.translation.clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("JHN 3:16".to_string(), Some("KJV".to_string())),
            ("ROM 8:28".to_string(), Some("NIV".to_string())),
            ("PSA 23:1".to_string(), None),
        ]
    );
    let plain = english_detect(
        &mut Detector::new(),
        "Paul writes in Romans 8:28 that all things work.",
    );
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].translation, None, "no translation was named");
}

#[test]
fn a_sentence_naming_only_a_translation_is_read_on_its_own() {
    assert_eq!(
        named_translation("I'm reading from the New King James."),
        Some("NKJV")
    );
    assert_eq!(
        named_translation("This is the Message translation."),
        Some("MSG")
    );
    assert_eq!(
        named_translation("He said to them, peace be with you."),
        None
    );
}

#[test]
fn a_probe_on_a_copy_leaves_the_real_memory_alone() {
    let mut detector = Detector::new();
    let mut probe = detector.clone();
    assert_eq!(english_detect(&mut probe, "Open John 3").len(), 1);
    assert!(
        english_detect(&mut detector, "verse sixteen").is_empty(),
        "only the probe heard John 3"
    );
    let relative = english_detect(&mut probe, "verse sixteen");
    assert_eq!(relative.iter().map(short).collect::<Vec<_>>(), ["JHN 3:16"]);
}

/// Review of #1042: "the message", "amplified" and "amp" are everyday words;
/// they name a translation only with "in / from the …" or "… translation".
#[test]
fn an_everyday_word_names_no_translation() {
    let plain = english_detect(&mut Detector::new(), "The message of John 3:16 is love.");
    assert_eq!(plain.iter().map(short).collect::<Vec<_>>(), ["JHN 3:16"]);
    assert_eq!(plain[0].translation, None);
    assert_eq!(named_translation("He said: the message is clear."), None);
    assert_eq!(named_translation("Turn up the amp a little."), None);
    let named = english_detect(
        &mut Detector::new(),
        "In the Message, John 3:16 reads like this.",
    );
    assert_eq!(named[0].translation.as_deref(), Some("MSG"));
    assert_eq!(
        named_translation("I'm reading from the Amplified."),
        Some("AMP")
    );
    assert_eq!(
        named_translation("The Amplified Bible says it."),
        Some("AMP")
    );
}

#[test]
fn said_is_the_references_own_words_and_only_this_sentences_part_of_a_carried_one() {
    let (main, english) = (seb(), kjv());
    let structures = Structures {
        main: &main,
        english: &english,
    };
    let found = Detector::new().detect(
        &sentence(
            "guest",
            "Turn with me to Luke chapter 24, from verse 38, I'm reading from the NIV.",
            Some("en"),
            0,
        ),
        structures,
    );
    assert_eq!(
        found.iter().map(|d| d.said.as_str()).collect::<Vec<_>>(),
        ["Luke chapter 24, from verse 38"]
    );
    let two = Detector::new().detect(
        &sentence(
            "guest",
            "Paul writes in Romans 8:28 and John 3:16.",
            Some("en"),
            0,
        ),
        structures,
    );
    assert_eq!(
        two.iter().map(|d| d.said.as_str()).collect::<Vec<_>>(),
        ["Romans 8:28", "John 3:16"]
    );
    // "Čítame 2." + "Korinťanom 5, 17.": the second sentence underlines its own words.
    let mut detector = Detector::new();
    assert!(detector
        .detect(&sentence("guest", "Čítame 2.", Some("sk"), 0), structures)
        .is_empty());
    let carried = detector.detect(
        &sentence("guest", "Korinťanom 5, 17.", Some("sk"), 2),
        structures,
    );
    assert_eq!(
        carried.iter().map(|d| d.said.as_str()).collect::<Vec<_>>(),
        ["Korinťanom 5, 17"]
    );
}
