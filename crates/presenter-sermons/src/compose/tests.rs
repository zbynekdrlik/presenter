use super::{
    compose_bible_items_into_slides, compose_passage, BibleItem, ComposedBibleSlide, Labels, Named,
    Verses,
};
use presenter_core::slide::SlideValidationError;
use presenter_core::{BiblePassage, BiblePresentationSlide, BibleReference, BibleTranslation};
use std::collections::HashMap;

/// A passage from its first to its last verse, as the console asks for it.
pub(super) fn compose_bible_slides(
    translation: &BibleTranslation,
    second: Option<&BibleTranslation>,
    verses: &[BiblePassage],
    second_verses: &HashMap<u16, BiblePassage>,
    character_limit: u32,
    first: u16,
    last: u16,
) -> Result<Vec<BiblePresentationSlide>, SlideValidationError> {
    let of = Verses {
        translation,
        verses,
        second,
        second_verses,
    };
    compose_passage(&of, Named::Passage(first, last), character_limit)
}

fn test_translation(code: &str) -> BibleTranslation {
    BibleTranslation {
        code: code.to_string(),
        name: code.to_uppercase(),
        language: "test".to_string(),
        show_in_dashboard: true,
        source: None,
    }
}

fn test_passage(book: &str, chapter: u16, verse: u16, text: &str) -> BiblePassage {
    BiblePassage::new(
        BibleReference::new(book, chapter, verse, verse).unwrap(),
        test_translation("slk-seb"),
        text.to_string(),
    )
}

#[test]
fn compose_bible_slides_names_the_verse_with_its_translation() {
    let translation = test_translation("slk-seb");
    let passages = vec![test_passage(
        "Jób",
        2,
        7,
        "Potom satan odišiel spred Hospodina.",
    )];

    let slides =
        compose_bible_slides(&translation, None, &passages, &HashMap::new(), 320, 7, 7).unwrap();

    assert_eq!(slides.len(), 1);
    let slide = &slides[0];

    // main = verse text (with verse number prefix)
    assert!(
        slide.main.value().contains("Potom satan"),
        "main should contain verse text, got: {}",
        slide.main.value()
    );

    assert_eq!(
        slide.main_reference, "Jób 2:7 (SEB)",
        "the reference with the translation's code"
    );

    // main must NOT contain the reference
    assert!(
        !slide.main.value().contains("Jób 2:7"),
        "main must not contain the reference"
    );
}

#[test]
fn compose_bible_slides_multi_verse_range_reference() {
    let translation = test_translation("slk-seb");
    let passages = vec![
        test_passage("Marek", 3, 14, "Vtedy ustanovil Dvanástich."),
        test_passage("Marek", 3, 15, "A aby mali moc vyháňať zlých duchov."),
    ];

    let slides =
        compose_bible_slides(&translation, None, &passages, &HashMap::new(), 320, 14, 15).unwrap();

    assert!(!slides.is_empty());
    let slide = &slides[0];

    // Reference should show verse range
    assert_eq!(
        slide.main_reference, "Marek 3:14-15 (SEB)",
        "the range of the verses"
    );
}

#[test]
fn compose_bible_slides_with_secondary_translation() {
    let main_translation = test_translation("slk-seb");
    let secondary_translation = test_translation("eng-kjv");
    let passages = vec![test_passage("John", 3, 16, "Lebo Boh tak miloval svet.")];
    let mut secondary = HashMap::new();
    secondary.insert(
        16,
        BiblePassage::new(
            BibleReference::new("John", 3, 16, 16).unwrap(),
            secondary_translation.clone(),
            "For God so loved the world.".to_string(),
        ),
    );

    let slides = compose_bible_slides(
        &main_translation,
        Some(&secondary_translation),
        &passages,
        &secondary,
        320,
        16,
        16,
    )
    .unwrap();

    assert_eq!(slides.len(), 1);
    let slide = &slides[0];

    // main = verse text
    assert!(slide.main.value().contains("Boh tak miloval"));

    // translation = secondary verse text
    assert!(
        slide.secondary.value().contains("God so loved"),
        "translation should contain secondary text, got: {}",
        slide.secondary.value()
    );

    // The main reference, not the second one.
    assert_eq!(slide.main_reference, "John 3:16 (SEB)");
}

/// #824 (PP, 2026-10-09): SEB main + KJV secondary showed "1 Ján 1:1-10 (KJV)".
/// The secondary label must name the book the way the SECONDARY translation
/// does ("1 John"), while the main label keeps the main translation's name.
#[test]
fn compose_bible_slides_secondary_label_uses_the_secondary_book_name() {
    let main_translation = test_translation("slk-seb");
    let secondary_translation = test_translation("eng-kjv");
    let passages = vec![
        test_passage("1 Ján", 1, 1, "Čo bolo od počiatku."),
        test_passage("1 Ján", 1, 2, "Lebo život sa zjavil."),
    ];
    let mut secondary = HashMap::new();
    for (verse, text) in [
        (1, "That which was from the beginning."),
        (2, "For the life was manifested."),
    ] {
        secondary.insert(
            verse,
            BiblePassage::new(
                BibleReference::new("1 John", 1, verse, verse).unwrap(),
                secondary_translation.clone(),
                text.to_string(),
            ),
        );
    }

    let slides = compose_bible_slides(
        &main_translation,
        Some(&secondary_translation),
        &passages,
        &secondary,
        320,
        1,
        2,
    )
    .unwrap();

    assert_eq!(slides.len(), 1);
    let bible = slides[0].metadata.as_ref().expect("bible metadata");
    assert_eq!(
        bible.main_reference_label.as_deref(),
        Some("1 Ján 1:1-2 (SEB)")
    );
    assert_eq!(
        bible.translation_reference_label.as_deref(),
        Some("1 John 1:1-2 (KJV)"),
        "the translation reference must use the secondary translation's book name"
    );
}

/// Without any secondary passage (KJV has no Tobit; a versification miss) there
/// is no secondary text and no secondary book name. A translation reference
/// would then name the MAIN book under the secondary code ("Tobiáš 1:1 (KJV)")
/// next to an empty translation, so no translation reference is emitted (#824).
#[test]
fn compose_bible_slides_without_secondary_passages_emits_no_translation_label() {
    let main_translation = test_translation("slk-seb");
    let secondary_translation = test_translation("eng-kjv");
    let passages = vec![test_passage("1 Ján", 1, 1, "Čo bolo od počiatku.")];

    let slides = compose_bible_slides(
        &main_translation,
        Some(&secondary_translation),
        &passages,
        &HashMap::new(),
        320,
        1,
        1,
    )
    .unwrap();

    let bible = slides[0].metadata.as_ref().expect("bible metadata");
    assert_eq!(bible.translation_reference_label, None);
    assert_eq!(
        bible.main_reference_label.as_deref(),
        Some("1 Ján 1:1 (SEB)")
    );
}

// --- #828: the character limit counts the LONGER text, in characters ---

/// Secondary (English) passages keyed by verse number, as `generate_bible_slides`
/// builds them.
fn english(lines: &[(u16, &str)]) -> HashMap<u16, BiblePassage> {
    let translation = test_translation("eng-kjv");
    lines
        .iter()
        .map(|(verse, text)| {
            (
                *verse,
                BiblePassage::new(
                    BibleReference::new("1 John", 1, *verse, *verse).unwrap(),
                    translation.clone(),
                    (*text).to_string(),
                ),
            )
        })
        .collect()
}

fn slide_texts(slides: &[BiblePresentationSlide]) -> Vec<(String, String)> {
    slides
        .iter()
        .map(|slide| {
            (
                slide.main.value().to_string(),
                slide.secondary.value().to_string(),
            )
        })
        .collect()
}

/// #828: the two short Slovak lines fit the limit together (17 + 1 + 17 = 35
/// characters <= 40), but their English lines do not (32 + 1 + 32 = 65). The
/// longer translation decides, so each verse gets its own slide.
#[test]
fn compose_bible_slides_splits_when_the_translation_would_exceed_the_limit() {
    let passages = vec![
        test_passage("1 Ján", 1, 1, "Krátky verš A."),
        test_passage("1 Ján", 1, 2, "Krátky verš B."),
    ];
    let secondary = english(&[
        (1, "A much longer English line A."),
        (2, "A much longer English line B."),
    ]);

    let slides = compose_bible_slides(
        &test_translation("slk-seb"),
        Some(&test_translation("eng-kjv")),
        &passages,
        &secondary,
        40,
        1,
        2,
    )
    .unwrap();

    assert_eq!(
        slide_texts(&slides),
        vec![
            (
                "1. Krátky verš A.".to_string(),
                "1. A much longer English line A.".to_string()
            ),
            (
                "2. Krátky verš B.".to_string(),
                "2. A much longer English line B.".to_string()
            ),
        ]
    );
    for (_, translation) in slide_texts(&slides) {
        assert!(translation.chars().count() <= 40, "{translation}");
    }
}

/// #828: the limit counts CHARACTERS. Both lines together are 29 characters
/// (14 + 1 + 14) — within 30 — but 51 UTF-8 bytes, because every Slovak
/// diacritic is two bytes. They stay on one slide.
#[test]
fn compose_bible_slides_counts_diacritics_as_one_character() {
    let passages = vec![
        test_passage("1 Ján", 1, 1, "čšžťďňľôäáé"),
        test_passage("1 Ján", 1, 2, "ČŠŽŤĎŇĽÔÄÁÉ"),
    ];
    let joined = format!("1. {} 2. {}", passages[0].text, passages[1].text);
    assert_eq!(joined.chars().count(), 29);
    assert!(joined.len() > 30, "the bytes must exceed the limit");

    let slides = compose_bible_slides(
        &test_translation("slk-seb"),
        None,
        &passages,
        &HashMap::new(),
        30,
        1,
        2,
    )
    .unwrap();

    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].main.value(), joined);
}

/// #1026 (reverses #434): a verse longer than the limit on its own is split
/// into parts that each fit (the translation into the same number), and the
/// next verse starts a new slide.
#[test]
fn compose_bible_slides_splits_a_lone_oversized_verse() {
    let long_verse = "Toto je veľmi dlhý verš, ktorý sám prekročí limit.";
    let passages = vec![
        test_passage("1 Ján", 1, 1, long_verse),
        test_passage("1 Ján", 1, 2, "Krátky."),
    ];
    let secondary = english(&[(1, "Short."), (2, "Also short.")]);

    let slides = compose_bible_slides(
        &test_translation("slk-seb"),
        Some(&test_translation("eng-kjv")),
        &passages,
        &secondary,
        20,
        1,
        2,
    )
    .unwrap();

    let texts = slide_texts(&slides);
    let last = texts.last().cloned().unwrap();
    assert_eq!(
        last,
        ("2. Krátky.".to_string(), "2. Also short.".to_string())
    );
    let parts = &texts[..texts.len() - 1];
    assert_eq!(parts.len(), 4, "{texts:?}");
    for (main, translation) in parts {
        assert!(main.chars().count() <= 20, "{main}");
        assert!(translation.chars().count() <= 20, "{translation}");
    }
    let mains: Vec<String> = parts.iter().map(|(main, _)| main.clone()).collect();
    assert_eq!(part_letters(&mains), vec!["1a", "1b", "1c", "1d"]);
    assert_eq!(part_bodies(&mains), long_verse);
}

// --- compose_bible_items_into_slides tests ---

fn verse(number: u32, text: &str) -> BibleItem {
    BibleItem::Verse {
        number,
        text: text.to_string(),
        book: "Ján".to_string(),
        chapter: 1,
        translation: "SEB".to_string(),
    }
}

fn emphasis(text: &str) -> BibleItem {
    BibleItem::Emphasis {
        text: text.to_string(),
    }
}

#[test]
fn compose_items_single_short_verse_emits_one_slide() {
    let items = vec![verse(1, "Na počiatku bolo Slovo.")];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].main, "1. Na počiatku bolo Slovo.");
    assert_eq!(slides[0].main_reference, "Ján 1:1 (SEB)");
}

#[test]
fn compose_items_two_verses_that_fit_emit_one_slide_with_range() {
    let items = vec![
        verse(1, "Na počiatku bolo Slovo."),
        verse(2, "Ono bolo na počiatku u Boha."),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 1);
    assert!(slides[0].main.contains("1. Na počiatku"));
    assert!(slides[0].main.contains("2. Ono bolo"));
    assert_eq!(slides[0].main_reference, "Ján 1:1-2 (SEB)");
}

#[test]
fn compose_items_two_verses_that_overflow_emit_two_slides() {
    // limit = 30; each verse line exceeds ~24 chars; together they exceed 30.
    let items = vec![
        verse(1, "Na počiatku bolo Slovo."), // "1. Na počiatku bolo Slovo."
        verse(2, "Ono bolo na počiatku."),   // "2. Ono bolo na počiatku."
    ];
    let slides = compose_bible_items_into_slides(&items, 30);
    assert_eq!(slides.len(), 2);
    // Both slides show the FULL group reference (verses 1–2) even though
    // they are split across two slides — that is the point of pass 1.
    assert_eq!(slides[0].main_reference, "Ján 1:1-2 (SEB)");
    assert_eq!(slides[1].main_reference, "Ján 1:1-2 (SEB)");
}

#[test]
fn compose_items_second_verse_exactly_at_limit_stays_on_one_slide() {
    // Pins the overflow boundary at `prospective > limit` (ASCII = 1 byte/char).
    // verse 1 = "1. " + 6 a = 9 bytes; verse 2 = "2. " + 7 b = 10 bytes.
    // prospective = 9 (existing) + 1 (lines.len()) + 10 (new line) = 20 == limit
    // → does NOT overflow → both verses share ONE slide. This kills the
    // `> -> >=` and the `+ -> -`/`+ -> *` mutants on would_overflow's arithmetic.
    let items = vec![verse(1, "aaaaaa"), verse(2, "bbbbbbb")];
    let slides = compose_bible_items_into_slides(&items, 20);
    assert_eq!(slides.len(), 1, "prospective == limit must NOT overflow");
    assert_eq!(slides[0].main, "1. aaaaaa 2. bbbbbbb");
}

#[test]
fn compose_items_second_verse_one_over_limit_splits_to_two_slides() {
    // One byte more than the at-limit case above: verse 2 = "2. " + 8 b = 11
    // bytes → prospective = 9 + 1 + 11 = 21 > 20 → overflow → two slides.
    // Together with the at-limit test this pins the exact boundary.
    let items = vec![verse(1, "aaaaaa"), verse(2, "bbbbbbbb")];
    let slides = compose_bible_items_into_slides(&items, 20);
    assert_eq!(slides.len(), 2, "prospective == limit+1 must overflow");
    assert_eq!(slides[0].main, "1. aaaaaa");
    assert_eq!(slides[1].main, "2. bbbbbbbb");
}

/// #828: the AI composer counts CHARACTERS like the live composer: two
/// verses of 29 characters (51 UTF-8 bytes) stay on one slide at limit 30.
#[test]
fn compose_items_counts_diacritics_as_one_character() {
    let items = vec![verse(1, "čšžťďňľôäáé"), verse(2, "ČŠŽŤĎŇĽÔÄÁÉ")];
    let slides = compose_bible_items_into_slides(&items, 30);
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].main, "1. čšžťďňľôäáé 2. ČŠŽŤĎŇĽÔÄÁÉ");
}

#[test]
fn compose_items_emphasis_between_verses_breaks_slide() {
    let items = vec![
        verse(1, "Na počiatku."),
        emphasis("NOVÁ ZMLUVA"),
        verse(2, "Ono bolo."),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 3);
    assert_eq!(slides[0].main, "1. Na počiatku.");
    // Both verse slides share (Ján, 1, SEB) group → full-range reference on each.
    assert_eq!(slides[0].main_reference, "Ján 1:1-2 (SEB)");
    assert_eq!(slides[1].main, "NOVÁ ZMLUVA");
    assert_eq!(slides[1].main_reference, "");
    assert_eq!(slides[2].main, "2. Ono bolo.");
    assert_eq!(slides[2].main_reference, "Ján 1:1-2 (SEB)");
}

#[test]
fn compose_items_translation_change_forces_break() {
    let items = vec![
        BibleItem::Verse {
            number: 1,
            text: "Na počiatku bolo Slovo.".to_string(),
            book: "Ján".to_string(),
            chapter: 1,
            translation: "SEB".to_string(),
        },
        BibleItem::Verse {
            number: 2,
            text: "Ono bolo na počiatku.".to_string(),
            book: "Ján".to_string(),
            chapter: 1,
            translation: "MIL".to_string(),
        },
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].main_reference, "Ján 1:1 (SEB)");
    assert_eq!(slides[1].main_reference, "Ján 1:2 (MIL)");
}

#[test]
fn compose_items_chapter_change_forces_break() {
    let items = vec![
        BibleItem::Verse {
            number: 14,
            text: "last verse ch1".to_string(),
            book: "Ján".to_string(),
            chapter: 1,
            translation: "SEB".to_string(),
        },
        BibleItem::Verse {
            number: 1,
            text: "first verse ch2".to_string(),
            book: "Ján".to_string(),
            chapter: 2,
            translation: "SEB".to_string(),
        },
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].main_reference, "Ján 1:14 (SEB)");
    assert_eq!(slides[1].main_reference, "Ján 2:1 (SEB)");
}

#[test]
fn compose_items_book_change_forces_break() {
    let items = vec![
        BibleItem::Verse {
            number: 1,
            text: "first".to_string(),
            book: "Ján".to_string(),
            chapter: 1,
            translation: "SEB".to_string(),
        },
        BibleItem::Verse {
            number: 1,
            text: "second".to_string(),
            book: "Marek".to_string(),
            chapter: 1,
            translation: "SEB".to_string(),
        },
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].main_reference, "Ján 1:1 (SEB)");
    assert_eq!(slides[1].main_reference, "Marek 1:1 (SEB)");
}

#[test]
fn compose_items_empty_returns_empty() {
    let slides = compose_bible_items_into_slides(&[], 320);
    assert!(slides.is_empty());
}

#[test]
fn compose_items_single_verse_longer_than_limit_is_split_into_parts() {
    // #1026 (reverses #394's "kept whole"): limit 30, the verse line is 46
    // characters. It is split at the word boundary nearest the even cut into
    // two parts, each within the limit, labelled 1a / 1b.
    let items = vec![verse(1, "Na počiatku bolo Slovo a Slovo bolo u Boha.")];
    let slides = compose_bible_items_into_slides(&items, 30);
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].main, "1a. Na počiatku bolo Slovo");
    assert_eq!(slides[1].main, "1b. a Slovo bolo u Boha.");
    assert_eq!(slides[0].main_reference, "Ján 1:1 (SEB)");
    assert_eq!(slides[1].main_reference, "Ján 1:1 (SEB)");
}

#[test]
fn compose_items_same_verse_number_fragments_merge_then_split_evenly() {
    // Issue #394: the LLM may emit ONE logical verse as several consecutive
    // `Verse` items sharing the SAME verse number. They are merged back into
    // one verse first; #1026 then splits that verse into the smallest number
    // of parts that each fit (3 here), never cutting a word.
    let items = vec![
        verse(1, "Na počiatku bolo Slovo"),
        verse(1, "a Slovo bolo u Boha a Boh bol to Slovo."),
    ];
    let slides = compose_bible_items_into_slides(&items, 30);
    let mains: Vec<String> = slides.iter().map(|s| s.main.clone()).collect();
    assert_eq!(part_letters(&mains), vec!["1a", "1b", "1c"]);
    assert_eq!(
        part_bodies(&mains),
        "Na počiatku bolo Slovo a Slovo bolo u Boha a Boh bol to Slovo."
    );
    for main in &mains {
        assert!(main.chars().count() <= 30, "{main}");
    }
    assert!(slides.iter().all(|s| s.main_reference == "Ján 1:1 (SEB)"));
}

#[test]
fn compose_items_split_verse_never_shares_a_slide_with_the_next_verse() {
    let items = vec![
        verse(1, "Na počiatku bolo Slovo"),
        verse(1, "a Slovo bolo u Boha a Boh bol to Slovo."),
        verse(2, "Ono bolo u Boha."),
    ];
    let slides = compose_bible_items_into_slides(&items, 30);
    let last = slides.last().unwrap();
    assert_eq!(last.main, "2. Ono bolo u Boha.");
    for slide in &slides[..slides.len() - 1] {
        assert!(slide.main.starts_with('1'), "{}", slide.main);
        assert_eq!(slide.main.lines().count(), 1);
        assert!(slide.main.chars().count() <= 30, "{}", slide.main);
    }
    assert!(slides.iter().all(|s| s.main_reference == "Ján 1:1-2 (SEB)"));
}

#[test]
fn compose_items_same_number_fragment_after_earlier_verse_moves_growing_verse_to_own_slides() {
    // Verse 1 and verse 2 first pack onto one slide; a verse-2 continuation
    // fragment then pushes it over the limit. Verse 1 flushes alone and the
    // grown verse 2 is split into parts of its own (#1026), each <= limit.
    let items = vec![
        verse(1, "short one"),
        verse(2, "bbb"),
        verse(2, "this is a long continuation fragment that makes it big"),
    ];
    let slides = compose_bible_items_into_slides(&items, 30);
    assert_eq!(slides[0].main, "1. short one");
    let rest: Vec<String> = slides[1..].iter().map(|s| s.main.clone()).collect();
    assert_eq!(part_letters(&rest), vec!["2a", "2b", "2c"]);
    assert_eq!(
        part_bodies(&rest),
        "bbb this is a long continuation fragment that makes it big"
    );
    for main in &rest {
        assert!(main.chars().count() <= 30, "{main}");
    }
}

#[test]
fn compose_items_same_number_fragment_that_still_fits_stays_with_earlier_verse() {
    // When the merged verse still fits under the limit, the same-number fragment
    // merges in place and stays on the shared slide (no premature split).
    let items = vec![verse(1, "alpha"), verse(2, "beta"), verse(2, "gamma")];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].main, "1. alpha 2. beta gamma");
    assert_eq!(slides[0].main_reference, "Ján 1:1-2 (SEB)");
}

#[test]
fn compose_items_merge_fragment_exactly_at_limit_stays_on_one_slide() {
    // Pins would_overflow_merge's boundary at `prospective > limit` (ASCII).
    // verse 1 = "1. a" (4), verse 2 = "2. b" (4) pack onto one slide (existing
    // = 8, lines = 2). A verse-2 fragment of 10 chars gives prospective =
    // 8 + (2-1) + 1 + 10 = 20 == limit → does NOT overflow → all three stay on
    // ONE slide. Kills the `+`/`-` arithmetic and `> -> >=` mutants on
    // would_overflow_merge. Final main = "1. a 2. b cccccccccc" (20 bytes).
    let items = vec![verse(1, "a"), verse(2, "b"), verse(2, "cccccccccc")];
    let slides = compose_bible_items_into_slides(&items, 20);
    assert_eq!(
        slides.len(),
        1,
        "merge prospective == limit must NOT overflow"
    );
    assert_eq!(slides[0].main, "1. a 2. b cccccccccc");
    assert_eq!(slides[0].main.len(), 20);
}

#[test]
fn compose_items_merge_fragment_one_over_limit_splits_growing_verse() {
    // One char more than the at-limit merge case: fragment of 11 chars →
    // prospective = 8 + 1 + 1 + 11 = 21 > 20 → overflow → verse 1 flushes
    // alone, verse 2 grows whole on its own slide.
    let items = vec![verse(1, "a"), verse(2, "b"), verse(2, "ccccccccccc")];
    let slides = compose_bible_items_into_slides(&items, 20);
    assert_eq!(
        slides.len(),
        2,
        "merge prospective == limit+1 must overflow"
    );
    assert_eq!(slides[0].main, "1. a");
    assert_eq!(slides[1].main, "2. b ccccccccccc");
}

#[test]
fn compose_items_adjacent_emphasis_emit_separate_slides() {
    let items = vec![emphasis("FIRST"), emphasis("SECOND"), verse(1, "verse")];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 3);
    assert_eq!(slides[0].main, "FIRST");
    assert_eq!(slides[1].main, "SECOND");
    assert_eq!(slides[2].main_reference, "Ján 1:1 (SEB)");
}

fn verse_full(number: u32, text: &str, book: &str, chapter: u32, translation: &str) -> BibleItem {
    BibleItem::Verse {
        number,
        text: text.to_string(),
        book: book.to_string(),
        chapter,
        translation: translation.to_string(),
    }
}

#[test]
fn compose_uses_full_passage_range_across_split_slides() {
    // Numeri 13:17-20 forced to split into 2 slides via low char limit.
    // Both slides must show the FULL range "Numeri 13:17-20 (SEB)".
    let items = vec![
        verse_full(
            17,
            "Verse seventeen text long enough to fill",
            "Numeri",
            13,
            "SEB",
        ),
        verse_full(18, "Verse eighteen text", "Numeri", 13, "SEB"),
        verse_full(
            19,
            "Verse nineteen text long enough to fill",
            "Numeri",
            13,
            "SEB",
        ),
        verse_full(20, "Verse twenty text", "Numeri", 13, "SEB"),
    ];
    // Char limit chosen so that 2 verses pack into one slide and the
    // next two pack into the second slide.
    let slides = compose_bible_items_into_slides(&items, 80);
    assert!(
        slides.len() >= 2,
        "expected at least 2 slides, got {}",
        slides.len()
    );
    for (i, slide) in slides.iter().enumerate() {
        assert_eq!(
            slide.main_reference, "Numeri 13:17-20 (SEB)",
            "slide {} must show full range",
            i
        );
    }
}

#[test]
fn compose_handles_emphasis_between_verses_with_full_range() {
    let items = vec![
        verse_full(17, "Verse seventeen", "Numeri", 13, "SEB"),
        emphasis("DÔLEŽITÉ SLOVO"),
        verse_full(18, "Verse eighteen", "Numeri", 13, "SEB"),
        verse_full(19, "Verse nineteen", "Numeri", 13, "SEB"),
        verse_full(20, "Verse twenty", "Numeri", 13, "SEB"),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    // Find the emphasis slide (empty reference, main = "DÔLEŽITÉ SLOVO")
    let emphasis_slide = slides
        .iter()
        .find(|s| s.main == "DÔLEŽITÉ SLOVO")
        .expect("emphasis slide present");
    assert_eq!(
        emphasis_slide.main_reference, "",
        "emphasis slide has empty reference"
    );
    // Every verse slide (the ones whose main contains "Verse ") must
    // show the full passage range.
    let verse_slides: Vec<&ComposedBibleSlide> = slides
        .iter()
        .filter(|s| s.main.contains("Verse "))
        .collect();
    assert!(verse_slides.len() >= 2, "expected at least 2 verse slides");
    for (i, slide) in verse_slides.iter().enumerate() {
        assert_eq!(
            slide.main_reference, "Numeri 13:17-20 (SEB)",
            "verse slide {} must show full range across emphasis interruption",
            i
        );
    }
}

#[test]
fn compose_two_distinct_passages_get_independent_ranges() {
    let items = vec![
        verse_full(1, "In the beginning was the Word.", "Ján", 1, "SEB"),
        verse_full(2, "He was in the beginning with God.", "Ján", 1, "SEB"),
        verse_full(3, "Blessed are the poor in spirit.", "Mat", 5, "SEB"),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    let jan_slides: Vec<&ComposedBibleSlide> = slides
        .iter()
        .filter(|s| s.main_reference.starts_with("Ján"))
        .collect();
    let mat_slides: Vec<&ComposedBibleSlide> = slides
        .iter()
        .filter(|s| s.main_reference.starts_with("Mat"))
        .collect();
    assert!(!jan_slides.is_empty(), "Ján slides present");
    assert!(!mat_slides.is_empty(), "Mat slides present");
    for slide in &jan_slides {
        assert_eq!(slide.main_reference, "Ján 1:1-2 (SEB)");
    }
    for slide in &mat_slides {
        assert_eq!(slide.main_reference, "Mat 5:3 (SEB)");
    }
}

#[test]
fn compose_non_contiguous_verses_are_separate_passages() {
    // #939 (owner 12.11.2026) reverses the #292 comma list: verses 1, 3, 5
    // are three passages, each labelled by its own verse — never "1, 3, 5".
    let items = vec![
        verse_full(1, "First cited verse content here", "Numeri", 13, "SEB"),
        verse_full(3, "Third cited verse content here", "Numeri", 13, "SEB"),
        verse_full(5, "Fifth cited verse content here", "Numeri", 13, "SEB"),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    let references: Vec<&str> = slides.iter().map(|s| s.main_reference.as_str()).collect();
    assert_eq!(
        references,
        vec![
            "Numeri 13:1 (SEB)",
            "Numeri 13:3 (SEB)",
            "Numeri 13:5 (SEB)"
        ]
    );
}

#[test]
fn compose_mixed_gap_splits_into_two_passages() {
    // #939: 1, 2, 4, 5 are the passages 1-2 and 4-5, each on its own slides.
    let items = vec![
        verse_full(1, "Verse one", "Numeri", 13, "SEB"),
        verse_full(2, "Verse two", "Numeri", 13, "SEB"),
        verse_full(4, "Verse four", "Numeri", 13, "SEB"),
        verse_full(5, "Verse five", "Numeri", 13, "SEB"),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    let references: Vec<&str> = slides.iter().map(|s| s.main_reference.as_str()).collect();
    assert_eq!(
        references,
        vec!["Numeri 13:1-2 (SEB)", "Numeri 13:4-5 (SEB)"]
    );
}

fn bible(slide: &BiblePresentationSlide) -> &presenter_core::slide::BibleSlideMetadata {
    slide.metadata.as_ref().expect("bible metadata")
}

#[test]
fn labelled_composer_puts_the_given_labels_on_every_slide() {
    let seb = test_translation("slk-seb");
    let kjv = test_translation("eng-kjv");
    let passages = vec![
        test_passage("Hebrejom", 11, 1, "Viera je zárukou toho, v čo dúfame"),
        test_passage(
            "Hebrejom",
            11,
            3,
            "Vierou poznávame, že svety vznikli slovom.",
        ),
    ];
    let labels = Labels {
        main: "Hebrejom 11:1a, 3 (SEB)".to_string(),
        second: Some("Hebrews 11:1, 3 (KJV)".to_string()),
    };

    let of = Verses {
        translation: &seb,
        verses: &passages,
        second: Some(&kjv),
        second_verses: &HashMap::new(),
    };
    let slides = compose_passage(&of, Named::As(labels), 50).expect("compose");

    assert_eq!(slides.len(), 2, "50 chars hold one verse per slide");
    for slide in &slides {
        assert_eq!(slide.main_reference, "Hebrejom 11:1a, 3 (SEB)");
        let meta = bible(slide);
        assert_eq!(
            meta.main_reference_label.as_deref(),
            Some("Hebrejom 11:1a, 3 (SEB)")
        );
        assert_eq!(
            meta.translation_reference_label.as_deref(),
            Some("Hebrews 11:1, 3 (KJV)")
        );
        assert_eq!(meta.secondary_translation_code.as_deref(), Some("eng-kjv"));
    }
    assert_eq!(
        slides[0].main.value(),
        "1. Viera je zárukou toho, v čo dúfame"
    );
    assert_eq!(bible(&slides[1]).verses[0].start, 3);
}

#[test]
fn labelled_composer_splits_by_the_longer_text_and_splits_a_lone_oversized_verse() {
    let seb = test_translation("slk-seb");
    let kjv = test_translation("eng-kjv");
    let passages = vec![
        test_passage("Hebrejom", 11, 2, "Krátky verš."),
        test_passage("Hebrejom", 11, 3, "Ďalší krátky."),
    ];
    let mut lookup = HashMap::new();
    for (verse, text) in [
        (2, "For by it the elders obtained a good report."),
        (3, "Through faith we understand the worlds were framed."),
    ] {
        lookup.insert(verse, test_passage("Hebrews", 11, verse, text));
    }
    let labels = || Labels {
        main: "Hebrejom 11:2-3 (SEB)".to_string(),
        second: Some("Hebrews 11:2-3 (KJV)".to_string()),
    };

    let both = Verses {
        translation: &seb,
        verses: &passages,
        second: Some(&kjv),
        second_verses: &lookup,
    };
    let split = compose_passage(&both, Named::As(labels()), 60).expect("compose");
    let one = Verses {
        verses: &passages[..1],
        second: None,
        second_verses: &HashMap::new(),
        ..both
    };
    let lone = compose_passage(&one, Named::As(labels()), 12).expect("compose");

    // The SEB lines fit 60 chars together, the KJV lines (102) do not.
    assert_eq!(split.len(), 2);
    // #1026: "2. Krátky verš." (15) is over 12, so it is split into two parts
    // that keep the caller's label.
    let mains: Vec<&str> = lone.iter().map(|s| s.main.value()).collect();
    assert_eq!(mains, vec!["2a. Krátky", "2b. verš."]);
    assert!(lone
        .iter()
        .all(|s| bible(s).main_reference_label.as_deref() == Some("Hebrejom 11:2-3 (SEB)")));
}

// --- #939: separate passages of one chapter stay separate ---

/// The owner's input from 12.11.2026 (#939): 1Sa 4:1-11 + 1Sa 4:20-22 +
/// Ef 1:16-23 + Ef 3:14-16, one verse item per DB verse, in sermon order.
fn owner_939_items() -> Vec<BibleItem> {
    let mut items = Vec::new();
    let passages: [(&str, u32, std::ops::RangeInclusive<u32>); 4] = [
        ("1. Samuelova", 4, 1..=11),
        ("1. Samuelova", 4, 20..=22),
        ("Efezanom", 1, 16..=23),
        ("Efezanom", 3, 14..=16),
    ];
    for (book, chapter, verses) in passages {
        for number in verses {
            items.push(verse_full(
                number,
                &format!("Text verša {number} kapitoly {chapter}."),
                book,
                chapter,
                "SEB",
            ));
        }
    }
    items
}

#[test]
fn owner_939_two_passages_of_one_chapter_get_their_own_references() {
    let slides = compose_bible_items_into_slides(&owner_939_items(), 320);
    let mut references: Vec<&str> = Vec::new();
    for slide in &slides {
        if references.last() != Some(&slide.main_reference.as_str()) {
            references.push(&slide.main_reference);
        }
    }
    assert_eq!(
        references,
        vec![
            "1. Samuelova 4:1-11 (SEB)",
            "1. Samuelova 4:20-22 (SEB)",
            "Efezanom 1:16-23 (SEB)",
            "Efezanom 3:14-16 (SEB)",
        ]
    );
}

#[test]
fn owner_939_no_slide_mixes_verses_of_two_passages() {
    // A limit large enough to hold all 14 Samuel verses on one slide, so only
    // the passage break (not a full slide) can keep 4:11 and 4:20 apart.
    let slides = compose_bible_items_into_slides(&owner_939_items(), 2000);
    let mixed = slides
        .iter()
        .find(|slide| slide.main.contains("11. Text") && slide.main.contains("20. Text"));
    assert_eq!(mixed, None, "4:11 and 4:20 must not share a slide");
}

#[test]
fn a_reference_is_never_a_verse_by_verse_list() {
    // Two runs of one chapter (5-7, then a gap to 16-17) are two passages,
    // labelled by runs, never "1, 2, 3, …".
    let items = vec![
        verse_full(5, "Päť.", "Ján", 3, "SEB"),
        verse_full(6, "Šesť.", "Ján", 3, "SEB"),
        verse_full(7, "Sedem.", "Ján", 3, "SEB"),
        verse_full(16, "Šestnásť.", "Ján", 3, "SEB"),
        verse_full(17, "Sedemnásť.", "Ján", 3, "SEB"),
    ];
    let slides = compose_bible_items_into_slides(&items, 320);
    let references: Vec<&str> = slides.iter().map(|s| s.main_reference.as_str()).collect();
    assert_eq!(references, vec!["Ján 3:5-7 (SEB)", "Ján 3:16-17 (SEB)"]);
}

// --- #1026: the character limit is a HARD maximum — a verse that does not fit
// is split into the smallest number of parts that each fit ---

/// The `16a`-style labels of split verse lines ("16a. text" → "16a").
fn part_letters(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            line.split_once(". ")
                .map(|(label, _)| label.to_string())
                .unwrap_or_default()
        })
        .collect()
}

/// The texts of split verse lines joined back with one space: equal to the
/// verse when no word was cut and nothing was dropped.
fn part_bodies(lines: &[String]) -> String {
    lines
        .iter()
        .filter_map(|line| line.split_once(". ").map(|(_, body)| body))
        .filter(|body| !body.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// KJV John 3:16 (public domain), 141 characters.
const JOHN_3_16: &str = "For God so loved the world, that he gave his only begotten Son, \
that whosoever believeth in him should not perish, but have everlasting life.";

fn kjv_passage(verse: u16, text: &str) -> BiblePassage {
    BiblePassage::new(
        BibleReference::new("John", 3, verse, verse).unwrap(),
        test_translation("eng-kjv"),
        text.to_string(),
    )
}

fn compose_kjv(passages: &[BiblePassage], limit: u32) -> Vec<BiblePresentationSlide> {
    let first = passages[0].reference.verse_start;
    let last = passages[passages.len() - 1].reference.verse_end;
    compose_bible_slides(
        &test_translation("eng-kjv"),
        None,
        passages,
        &HashMap::new(),
        limit,
        first,
        last,
    )
    .unwrap()
}

fn mains_of(slides: &[BiblePresentationSlide]) -> Vec<String> {
    slides
        .iter()
        .map(|slide| slide.main.value().to_string())
        .collect()
}

#[test]
fn a_verse_about_twice_the_limit_is_split_into_two_parts_within_the_limit() {
    let line_chars = format!("16. {JOHN_3_16}").chars().count();
    assert_eq!(line_chars, 145);
    let slides = compose_kjv(&[kjv_passage(16, JOHN_3_16)], 80);

    let mains = mains_of(&slides);
    assert_eq!(part_letters(&mains), vec!["16a", "16b"]);
    for main in &mains {
        assert!(main.chars().count() <= 80, "{main}");
    }
    assert_eq!(part_bodies(&mains), JOHN_3_16);
    // Each part keeps its verse number in the slide data.
    for slide in &slides {
        assert_eq!(bible(slide).verses.len(), 1);
        assert_eq!(bible(slide).verses[0].start, 16);
        assert_eq!(bible(slide).verses[0].end, 16);
    }
}

#[test]
fn a_verse_about_two_and_a_half_times_the_limit_is_split_into_three_parts() {
    // 145 / 58 = 2.5: two halves (~75 characters) do not fit, three thirds do.
    let slides = compose_kjv(&[kjv_passage(16, JOHN_3_16)], 58);

    let mains = mains_of(&slides);
    assert_eq!(part_letters(&mains), vec!["16a", "16b", "16c"]);
    for main in &mains {
        assert!(main.chars().count() <= 58, "{main}");
    }
    assert_eq!(part_bodies(&mains), JOHN_3_16);
}

#[test]
fn the_translation_is_split_into_the_same_number_of_parts() {
    // The Slovak line fits the limit, its KJV translation does not: the LONGER
    // text decides, and BOTH are split into the same two parts.
    let main = "Lebo tak Boh miloval svet.";
    let passages = vec![test_passage("Ján", 3, 16, main)];
    let mut lookup = HashMap::new();
    lookup.insert(16, kjv_passage(16, JOHN_3_16));

    let slides = compose_bible_slides(
        &test_translation("slk-seb"),
        Some(&test_translation("eng-kjv")),
        &passages,
        &lookup,
        80,
        16,
        16,
    )
    .unwrap();

    let texts = slide_texts(&slides);
    assert_eq!(texts.len(), 2, "{texts:?}");
    let mains: Vec<String> = texts.iter().map(|(m, _)| m.clone()).collect();
    let translations: Vec<String> = texts.iter().map(|(_, t)| t.clone()).collect();
    assert_eq!(part_letters(&mains), vec!["16a", "16b"]);
    assert_eq!(part_letters(&translations), vec!["16a", "16b"]);
    assert_eq!(part_bodies(&mains), main);
    assert_eq!(part_bodies(&translations), JOHN_3_16);
    for text in mains.iter().chain(&translations) {
        assert!(text.chars().count() <= 80, "{text}");
    }
}

#[test]
fn a_split_verse_has_slides_of_its_own_and_packing_continues_after_it() {
    let passages = vec![
        kjv_passage(15, "That whosoever believeth."),
        kjv_passage(16, JOHN_3_16),
        kjv_passage(17, "For God sent not his Son."),
        kjv_passage(18, "He that believeth is not condemned."),
    ];
    let slides = compose_kjv(&passages, 80);

    let mains = mains_of(&slides);
    assert_eq!(mains.len(), 4, "{mains:?}");
    assert_eq!(mains[0], "15. That whosoever believeth.");
    assert_eq!(part_letters(&mains[1..3]), vec!["16a", "16b"]);
    assert_eq!(
        mains[3],
        "17. For God sent not his Son. 18. He that believeth is not condemned."
    );
    for main in &mains {
        assert!(main.chars().count() <= 80, "{main}");
    }
}

#[test]
fn packing_whole_verses_up_to_the_limit_is_unchanged() {
    let passages = vec![
        kjv_passage(1, "aaaa"),
        kjv_passage(2, "bbbb"),
        kjv_passage(3, "cccc"),
    ];
    // "1. aaaa 2. bbbb" = 15 characters (#1039: one space between verses): two verses fit 15, the third does not.
    let slides = compose_kjv(&passages, 15);
    assert_eq!(
        mains_of(&slides),
        vec!["1. aaaa 2. bbbb".to_string(), "3. cccc".to_string()]
    );
}

#[test]
fn a_split_prefers_a_clause_end_near_the_even_cut() {
    // The nearest word boundary to the middle is after "epsilon" (31 of 57),
    // but "delta," (23) ends a clause close enough to the even cut.
    let text = "alpha beta gamma delta, epsilon zeta eta theta iota kappa";
    let slides = compose_kjv(&[kjv_passage(1, text)], 45);
    assert_eq!(
        mains_of(&slides),
        vec![
            "1a. alpha beta gamma delta,".to_string(),
            "1b. epsilon zeta eta theta iota kappa".to_string(),
        ]
    );
}

#[test]
fn a_split_never_cuts_inside_a_word() {
    let slides = compose_kjv(&[kjv_passage(16, JOHN_3_16)], 50);
    let mains = mains_of(&slides);
    assert!(mains.len() >= 3, "{mains:?}");
    let words: Vec<&str> = JOHN_3_16.split_whitespace().collect();
    for main in &mains {
        assert!(main.chars().count() <= 50, "{main}");
        let (_, body) = main.split_once(". ").unwrap();
        for word in body.split_whitespace() {
            assert!(words.contains(&word), "{word} is not a whole word");
        }
    }
    assert_eq!(part_bodies(&mains), JOHN_3_16);
}

#[test]
fn compose_items_split_parts_count_diacritics_as_one_character() {
    // 23 characters of "ľ" words — far more bytes than the limit of 16, yet
    // only one split is needed when counted in characters.
    let items = vec![verse(1, "ľľľľľ ľľľľľ ľľľľľ ľľľľľ")];
    let slides = compose_bible_items_into_slides(&items, 16);
    let mains: Vec<String> = slides.iter().map(|s| s.main.clone()).collect();
    assert_eq!(mains, vec!["1a. ľľľľľ ľľľľľ", "1b. ľľľľľ ľľľľľ"]);
}

#[test]
fn compose_items_a_word_longer_than_the_limit_is_still_cut_to_fit() {
    // The hard maximum holds even for a single 400-character "word": the
    // last resort cuts it by characters (a word cut only when no word
    // boundary can make the parts fit).
    let items = vec![verse(1, &"a".repeat(400))];
    let slides = compose_bible_items_into_slides(&items, 320);
    assert_eq!(slides.len(), 2);
    for slide in &slides {
        assert!(slide.main.chars().count() <= 320, "{}", slide.main.len());
    }
    let mains: Vec<String> = slides.iter().map(|s| s.main.clone()).collect();
    assert_eq!(part_letters(&mains), vec!["1a", "1b"]);
}
