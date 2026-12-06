//! #1039: host tests of the pure re-pack of a saved Bible presentation.

use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef};
use presenter_core::{BiblePresentationSlide, BibleSlideId, SlideText};

use super::repack::repack_bible_slides;

const REF: &str = "Ján 3:1-8 (SEB)";
const SEC_REF: &str = "John 3:1-8 (KJV)";

fn metadata(verses: &[u16]) -> BibleSlideMetadata {
    BibleSlideMetadata {
        translation_code: "slk-seb".to_string(),
        secondary_translation_code: Some("eng-kjv".to_string()),
        book: "Ján".to_string(),
        book_code: Some("JHN".to_string()),
        book_number: Some(43),
        chapter: 3,
        verses: verses
            .iter()
            .map(|v| BibleSlideVerseRef::new(*v, *v))
            .collect(),
        main_reference_label: Some(REF.to_string()),
        translation_reference_label: Some(SEC_REF.to_string()),
    }
}

fn slide(main: &str, secondary: &str, reference: &str) -> BiblePresentationSlide {
    BiblePresentationSlide {
        id: BibleSlideId::new(),
        order: 0,
        main: SlideText::new(main).unwrap(),
        main_reference: reference.to_string(),
        secondary: SlideText::new(secondary).unwrap(),
        secondary_reference: if secondary.is_empty() {
            String::new()
        } else {
            SEC_REF.to_string()
        },
        metadata: Some(metadata(&[1])),
    }
}

fn mains(slides: &[BiblePresentationSlide]) -> Vec<&str> {
    slides.iter().map(|s| s.main.value()).collect()
}

fn secondaries(slides: &[BiblePresentationSlide]) -> Vec<&str> {
    slides.iter().map(|s| s.secondary.value()).collect()
}

/// Every word of `texts` without the `16. ` / `16a. ` line labels.
fn words<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<String> {
    texts
        .flat_map(|text| text.split('\n'))
        .flat_map(|line| {
            let mut tokens = line.split_whitespace();
            let first = tokens.clone().next();
            let is_label = first.is_some_and(|t| {
                t.ends_with('.')
                    && t.chars().next().is_some_and(|c| c.is_ascii_digit())
                    && t.trim_end_matches('.')
                        .chars()
                        .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
            });
            if is_label {
                tokens.next();
            }
            tokens.map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn verses_of_one_passage_are_joined_up_to_the_limit() {
    let slides = vec![
        slide("1. Na počiatku bolo Slovo,", "", REF),
        slide("2. Ono bolo na počiatku u Boha.", "", REF),
        slide("3. Všetko povstalo skrze neho.", "", REF),
    ];
    let first_id = slides[0].id;

    let repacked = repack_bible_slides(&slides, 200);

    assert!(repacked.changed);
    assert_eq!(
        mains(&repacked.slides),
        vec![
            "1. Na počiatku bolo Slovo,\n2. Ono bolo na počiatku u Boha.\n3. Všetko povstalo skrze neho."
        ]
    );
    assert_eq!(
        repacked.slides[0].id, first_id,
        "the first slide keeps its id"
    );
    assert_eq!(repacked.slides[0].main_reference, REF);
    let verses = &repacked.slides[0].metadata.as_ref().unwrap().verses;
    assert_eq!(
        verses,
        &vec![
            BibleSlideVerseRef::new(1, 1),
            BibleSlideVerseRef::new(2, 2),
            BibleSlideVerseRef::new(3, 3)
        ]
    );
}

#[test]
fn a_smaller_limit_splits_the_slides_with_the_composer_rule() {
    // 25 + 1 + 31 = 57 characters together: at 40 they no longer fit.
    let slides = vec![slide(
        "1. Na počiatku bolo Slovo,\n2. Ono bolo na počiatku u Boha.",
        "",
        REF,
    )];

    let repacked = repack_bible_slides(&slides, 40);

    assert!(repacked.changed);
    assert_eq!(
        mains(&repacked.slides),
        vec![
            "1. Na počiatku bolo Slovo,",
            "2. Ono bolo na počiatku u Boha."
        ]
    );
    assert_ne!(repacked.slides[0].id, repacked.slides[1].id);
    for s in &repacked.slides {
        assert!(s.main.value().chars().count() <= 40);
    }
}

#[test]
fn the_parts_of_a_split_verse_are_joined_back_into_one_verse() {
    let slides = vec![
        slide(
            "4a. Nikodém mu povedal:",
            "4a. Nicodemus saith unto him,",
            REF,
        ),
        slide(
            "4b. Ako sa môže človek narodiť?",
            "4b. How can a man be born?",
            REF,
        ),
        slide("5. Ježiš odpovedal.", "5. Jesus answered.", REF),
    ];

    let repacked = repack_bible_slides(&slides, 200);

    assert_eq!(
        mains(&repacked.slides),
        vec!["4. Nikodém mu povedal: Ako sa môže človek narodiť?\n5. Ježiš odpovedal."]
    );
    assert_eq!(
        secondaries(&repacked.slides),
        vec!["4. Nicodemus saith unto him, How can a man be born?\n5. Jesus answered."]
    );
}

#[test]
fn a_verse_longer_than_the_limit_is_split_main_and_translation_alike() {
    let main = "16. Lebo Boh tak miloval svet, že svojho jednorodeného Syna dal, aby nik, kto v neho verí, nezahynul, ale mal večný život.";
    let secondary = "16. For God so loved the world, that he gave his only begotten Son, that whosoever believeth in him should not perish, but have everlasting life.";
    let slides = vec![slide(main, secondary, REF)];

    let repacked = repack_bible_slides(&slides, 60);

    assert!(repacked.changed);
    let n = repacked.slides.len();
    assert!(n >= 2, "split into parts, got {n}");
    for (index, s) in repacked.slides.iter().enumerate() {
        let letter = char::from(b'a' + index as u8);
        assert!(s.main.value().starts_with(&format!("16{letter}. ")));
        assert!(s.secondary.value().starts_with(&format!("16{letter}. ")));
        assert!(s.main.value().chars().count() <= 60);
        assert!(s.secondary.value().chars().count() <= 60);
        assert_eq!(
            s.metadata.as_ref().unwrap().verses,
            vec![BibleSlideVerseRef::new(16, 16)]
        );
    }
    assert_eq!(
        words(mains(&repacked.slides).into_iter()),
        words(std::iter::once(main))
    );
    assert_eq!(
        words(secondaries(&repacked.slides).into_iter()),
        words(std::iter::once(secondary))
    );
}

#[test]
fn translation_lines_must_fit_too() {
    // The main lines fit 60 together, the translation lines do not.
    let slides = vec![
        slide(
            "1. Krátko.",
            "1. A much longer English translation line here.",
            REF,
        ),
        slide(
            "2. Tiež.",
            "2. Another rather long English line of text.",
            REF,
        ),
    ];

    let repacked = repack_bible_slides(&slides, 60);

    assert!(!repacked.changed, "already packed for 60");
    assert_eq!(repacked.slides, slides);

    let joined = repack_bible_slides(&slides, 200);
    assert_eq!(mains(&joined.slides), vec!["1. Krátko.\n2. Tiež."]);
    assert_eq!(
        secondaries(&joined.slides),
        vec![
            "1. A much longer English translation line here.\n2. Another rather long English line of text."
        ]
    );
}

#[test]
fn free_text_slides_stay_and_end_a_passage() {
    let emphasis = slide("Boh je láska", "", "");
    let slides = vec![
        slide("1. Prvý.", "", REF),
        emphasis.clone(),
        slide("2. Druhý.", "", REF),
        slide("3. Tretí.", "", "Iný 1:3 (SEB)"),
        slide("Poznámka bez čísla\n4. Štvrtý.", "", REF),
    ];

    let repacked = repack_bible_slides(&slides, 500);

    assert!(
        !repacked.changed,
        "no two slides of one passage are adjacent"
    );
    assert_eq!(repacked.slides, slides);
    assert_eq!(repacked.slides[1], emphasis);
}

#[test]
fn an_unchanged_passage_keeps_its_slides_exactly() {
    let slides = vec![
        slide("1. Prvý.\n2. Druhý.", "", REF),
        slide("Boh je láska", "", ""),
    ];

    let repacked = repack_bible_slides(&slides, 200);

    assert!(!repacked.changed);
    assert_eq!(repacked.slides, slides);
}

#[test]
fn the_words_never_change_at_any_limit() {
    let slides = vec![
        slide(
            "1. Na počiatku bolo Slovo, a to Slovo bolo u Boha, a to Slovo bol Boh.",
            "1. In the beginning was the Word, and the Word was with God.",
            REF,
        ),
        slide(
            "2. Ono bolo na počiatku u Boha.",
            "2. The same was in the beginning with God.",
            REF,
        ),
        slide("Zvýraznenie", "", ""),
        slide(
            "3a. Všetko povstalo skrze neho,",
            "3a. All things were made by him;",
            REF,
        ),
        slide(
            "3b. a bez neho nepovstalo nič z toho, čo povstalo.",
            "3b. and without him was not any thing made that was made.",
            REF,
        ),
        slide("4. V ňom bol život a život bol svetlom ľudí.", "", REF),
    ];
    let before_main = words(mains(&slides).into_iter());
    let before_secondary = words(secondaries(&slides).into_iter());

    for limit in [30, 45, 60, 80, 120, 200, 400] {
        let repacked = repack_bible_slides(&slides, limit);
        assert_eq!(
            words(mains(&repacked.slides).into_iter()),
            before_main,
            "main words at {limit}"
        );
        assert_eq!(
            words(secondaries(&repacked.slides).into_iter()),
            before_secondary,
            "translation words at {limit}"
        );
        for s in &repacked.slides {
            assert!(
                s.main.value().chars().count() <= limit as usize,
                "{limit}: {s:?}"
            );
            assert!(
                s.secondary.value().chars().count() <= limit as usize,
                "{limit}: {s:?}"
            );
        }
        // Re-packing to another limit and back gives the same slides.
        let there = repack_bible_slides(&repacked.slides, 1000);
        let back = repack_bible_slides(&there.slides, limit);
        assert_eq!(
            mains(&back.slides),
            mains(&repacked.slides),
            "round trip at {limit}"
        );
        assert_eq!(
            secondaries(&back.slides),
            secondaries(&repacked.slides),
            "translation round trip at {limit}"
        );
    }
}

#[test]
fn a_label_twice_on_one_slide_keeps_the_slide_as_it_is() {
    let pasted = slide("1. Prvý.", "1. First.\n1. Again first.", REF);
    let doubled = slide("2. Druhý.\n2. Ešte raz.", "", REF);
    let slides = vec![slide("3. Tretí.", "", REF), pasted.clone(), doubled.clone()];

    let repacked = repack_bible_slides(&slides, 500);

    assert!(!repacked.changed, "{:?}", mains(&repacked.slides));
    assert_eq!(repacked.slides[1], pasted);
    assert_eq!(repacked.slides[2], doubled);
}

#[test]
fn a_per_slide_label_names_each_new_slides_own_verses() {
    // A whole chapter saved from the console: every slide labels its own
    // verses (#1028). Splitting 14-15 must not label both parts "4:14-15".
    let mut first = slide(
        "14. Štrnásty verš.\n15. Pätnásty verš.",
        "",
        "Neh 4:14-15 (ROH)",
    );
    first.metadata = Some(BibleSlideMetadata {
        main_reference_label: Some("Neh 4:14-15 (ROH)".to_string()),
        translation_reference_label: None,
        ..metadata(&[14, 15])
    });
    let mut next = slide("16. Šestnásty.", "", "Neh 4:16 (ROH)");
    next.metadata = Some(metadata(&[16]));
    let slides = vec![first, next.clone()];

    let repacked = repack_bible_slides(&slides, 20);

    assert!(repacked.changed);
    let references: Vec<&str> = repacked
        .slides
        .iter()
        .map(|s| s.main_reference.as_str())
        .collect();
    assert_eq!(
        references,
        ["Neh 4:14 (ROH)", "Neh 4:15 (ROH)", "Neh 4:16 (ROH)"]
    );
    assert_eq!(
        repacked.slides[1]
            .metadata
            .as_ref()
            .unwrap()
            .main_reference_label
            .as_deref(),
        Some("Neh 4:15 (ROH)")
    );
    assert_eq!(repacked.slides[2], next);
}

#[test]
fn a_split_part_of_a_per_slide_passage_names_its_letter() {
    let long = "16. Lebo Boh tak miloval svet, že svojho jednorodeného Syna dal.";
    let mut lone = slide(long, "", "Ján 3:16 (SEB)");
    lone.metadata = Some(metadata(&[16]));
    let mut next = slide("17. Boh neposlal Syna.", "", "Ján 3:17 (SEB)");
    next.metadata = Some(metadata(&[17]));

    let repacked = repack_bible_slides(&[lone, next], 40);

    let references: Vec<&str> = repacked
        .slides
        .iter()
        .map(|s| s.main_reference.as_str())
        .collect();
    assert_eq!(
        references,
        ["Ján 3:16a (SEB)", "Ján 3:16b (SEB)", "Ján 3:17 (SEB)"]
    );
}

#[test]
fn a_passage_wide_label_stays_on_every_new_slide() {
    // One explicit range (#292): every slide shows the whole passage.
    let slides = vec![slide("1. Prvý verš.\n2. Druhý verš.", "", REF)];

    let repacked = repack_bible_slides(&slides, 15);

    assert_eq!(repacked.slides.len(), 2);
    assert!(repacked.slides.iter().all(|s| s.main_reference == REF));
}

#[test]
fn a_passage_label_over_several_slides_stays_next_to_a_same_chapter_passage() {
    // Ján 3:1-3 over two slides, next to Ján 3:5 of the same chapter: a
    // passage label (#292), every new slide keeps it.
    let reference = "Ján 3:1-3 (SEB)";
    let slides = vec![
        slide("1. Prvý verš.\n2. Druhý verš.", "", reference),
        slide("3. Tretí verš.", "", reference),
        slide("5. Piaty verš.", "", "Ján 3:5 (SEB)"),
    ];

    let repacked = repack_bible_slides(&slides, 15);

    assert!(repacked.changed);
    let references: Vec<&str> = repacked
        .slides
        .iter()
        .map(|s| s.main_reference.as_str())
        .collect();
    assert_eq!(
        references,
        [reference, reference, reference, "Ján 3:5 (SEB)"]
    );
}

#[test]
fn a_per_slide_split_verse_is_stable_at_the_same_limit() {
    let long = "16. Lebo Boh tak miloval svet, že svojho jednorodeného Syna dal.";
    let mut lone = slide(long, "", "Ján 3:16 (SEB)");
    lone.metadata = Some(metadata(&[16]));
    let mut next = slide("17. Boh neposlal Syna.", "", "Ján 3:17 (SEB)");
    next.metadata = Some(metadata(&[17]));
    let split = repack_bible_slides(&[lone, next], 40);
    assert_eq!(split.slides.len(), 3);

    let again = repack_bible_slides(&split.slides, 40);
    assert!(!again.changed, "{:?}", mains(&again.slides));
    assert_eq!(again.slides, split.slides);

    // A bigger limit joins the parts back under the verse's own label.
    let joined = repack_bible_slides(&split.slides, 200);
    assert_eq!(joined.slides[0].main.value(), long);
    assert_eq!(joined.slides[0].main_reference, "Ján 3:16 (SEB)");
}
