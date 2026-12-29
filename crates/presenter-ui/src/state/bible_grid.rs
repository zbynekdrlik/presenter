//! What a verse is called at the right of Biblia: the title's passage, each
//! card's caption, and which card is on the wall. Pure, host-tested; the views
//! live in `pages/bible_deck.rs`.

use presenter_api::bible::console::BibleSlide;
use presenter_core::bible::sermon::translation_short_code;
use presenter_core::slide::BibleSlideMetadata;
use presenter_core::BibleSlideOutput;

/// "Ján 3:16-18 (SEB)" → "Ján 3:16-18": the reference without its trailing
/// translation code in brackets (the title row names the translations once).
pub fn without_translation_code(reference: &str) -> &str {
    let trimmed = reference.trim_end();
    match (trimmed.ends_with(')'), trimmed.rfind(" (")) {
        (true, Some(at)) if at > 0 => trimmed[..at].trim_end(),
        _ => trimmed,
    }
}

/// "SEB + NLT": the translations the slides hold, the second one only when they
/// carry its text (an unavailable NLT loads without it, #826). Before the slides
/// are there it is what was asked for.
pub fn translation_codes(
    slides: &[BibleSlide],
    main: Option<&str>,
    secondary: Option<&str>,
) -> String {
    let of_slides = slides.first().and_then(|slide| {
        let place = slide.metadata.as_ref()?.bible.as_ref()?;
        Some(place.translation_code.as_str())
    });
    let has_second = |slide: &BibleSlide| !slide.bible_translation.trim().is_empty();
    let secondary = secondary.filter(|_| slides.is_empty() || slides.iter().any(has_second));
    let codes = [of_slides.or(main), secondary].into_iter().flatten();
    let codes: Vec<_> = codes
        .filter(|code| !code.is_empty())
        .map(translation_short_code)
        .collect();
    codes.join(" + ")
}

/// The verses one card holds: "Ján 3:16", "Ján 3:16-17", "Ján 3:16, 18",
/// "Ján 3:4a" for one part of a split verse (#1026).
/// From the slide's metadata; without it, its reference minus the code.
pub fn slide_verse_label(slide: &BibleSlide) -> String {
    let meta = slide.metadata.as_ref().and_then(|m| m.bible.as_ref());
    let label = meta.and_then(verse_label_from_meta);
    match (
        label,
        meta.and_then(|meta| split_part_letters(meta, &slide.bible_main)),
    ) {
        (Some(label), Some(letters)) => format!("{label}{letters}"),
        (Some(label), None) => label,
        (None, _) => without_translation_code(&slide.bible_main_reference).to_string(),
    }
}

/// The part letters ("a", "b", "aa") of a slide holding one part of a split
/// verse: the slide holds exactly one verse and its text is the composer's
/// part line `"{verse}{letters}. …"` (#1026). `None` for anything else.
fn split_part_letters<'a>(meta: &BibleSlideMetadata, main: &'a str) -> Option<&'a str> {
    let [verse] = meta.verses.as_slice() else {
        return None;
    };
    if verse.start != verse.end {
        return None;
    }
    let rest = main.trim_start().strip_prefix(&verse.start.to_string())?;
    let (letters, _) = rest.split_once(". ")?;
    (!letters.is_empty() && letters.chars().all(|c| c.is_ascii_lowercase())).then_some(letters)
}

fn verse_label_from_meta(meta: &BibleSlideMetadata) -> Option<String> {
    let (book, chapter) = (&meta.book, meta.chapter);
    if book.trim().is_empty() || meta.verses.is_empty() {
        return None;
    }
    let ranges: Vec<(u16, u16)> = meta.verses.iter().map(|v| (v.start, v.end)).collect();
    let verses = merge_runs(&ranges)
        .iter()
        .map(|&(start, end)| {
            if end > start {
                format!("{start}-{end}")
            } else {
                start.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{book} {chapter}:{verses}"))
}

/// The composer lists one range per verse ((16,16), (17,17)): runs that
/// touch become one range, so the caption reads "16-17", never "16, 17".
fn merge_runs(ranges: &[(u16, u16)]) -> Vec<(u16, u16)> {
    let mut merged: Vec<(u16, u16)> = Vec::new();
    for &(start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) && start >= last.0 => {
                last.1 = last.1.max(end);
            }
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Whether the wall shows this card: the same text of the same chapter. One
/// reference may name a whole passage and the other only the verse (#1028).
pub fn is_on_wall(output: Option<&BibleSlideOutput>, main_text: &str, main_ref: &str) -> bool {
    output.is_some_and(|output| {
        !main_text.trim().is_empty()
            && output.main_text.trim() == main_text.trim()
            && chapter_of(&output.main_reference) == chapter_of(main_ref)
    })
}

/// "Ján 3:16-18 (SEB)" → "Ján 3" and "(SEB)".
fn chapter_of(reference: &str) -> (&str, &str) {
    let code_at = reference.rfind(" (").unwrap_or(reference.len());
    let (place, code) = reference.split_at(code_at);
    let chapter = place.rsplit_once(':').map_or(place, |(chapter, _)| chapter);
    (chapter.trim(), code.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_ids;
    use presenter_core::slide::{BibleSlideVerseRef, SlideMetadata};

    fn slide(main_ref: &str, translation: &str, meta: Option<BibleSlideMetadata>) -> BibleSlide {
        BibleSlide {
            id: test_ids::slide("s"),
            order: 0,
            bible_main: "16. Veď Boh tak miloval svet".into(),
            bible_translation: translation.into(),
            metadata: meta.map(|bible| SlideMetadata::new().with_bible(bible)),
            bible_main_reference: main_ref.into(),
            bible_translation_reference: String::new(),
        }
    }

    fn meta(code: &str, verses: &[(u16, u16)]) -> BibleSlideMetadata {
        BibleSlideMetadata {
            translation_code: code.into(),
            secondary_translation_code: None,
            book: "Ján".into(),
            book_code: Some("JHN".into()),
            book_number: Some(43),
            chapter: 3,
            verses: verses
                .iter()
                .map(|&(start, end)| BibleSlideVerseRef { start, end })
                .collect(),
            main_reference_label: None,
            translation_reference_label: None,
        }
    }

    #[test]
    fn strips_only_a_trailing_code() {
        assert_eq!(without_translation_code("Ján 3:16-18 (SEB)"), "Ján 3:16-18");
        assert_eq!(without_translation_code("Ján 3:16-18"), "Ján 3:16-18");
        assert_eq!(without_translation_code("(SEB)"), "(SEB)");
        assert_eq!(without_translation_code(""), "");
    }

    #[test]
    fn codes_name_both_translations() {
        let slides = [slide(
            "Ján 3:16 (SEB)",
            "16. For God",
            Some(meta("slk-seb", &[(16, 16)])),
        )];
        let codes = translation_codes(&slides, Some("slk-seb"), Some("eng-kjv"));
        assert_eq!(codes, "SEB + KJV");
    }

    /// #826: an unavailable second translation loads without its text.
    #[test]
    fn codes_leave_out_a_second_translation_without_text() {
        let slides = [slide(
            "Ján 3:16 (SEB)",
            "",
            Some(meta("slk-seb", &[(16, 16)])),
        )];
        let with = |secondary| translation_codes(&slides, Some("slk-seb"), secondary);
        assert_eq!(with(Some("eng-nlt")), "SEB");
        assert_eq!(with(None), "SEB");
    }

    #[test]
    fn codes_come_from_the_slides_and_before_them_from_the_choice() {
        let slides = [slide(
            "Ján 3:16 (ROH)",
            "",
            Some(meta("slk-roh", &[(16, 16)])),
        )];
        assert_eq!(translation_codes(&slides, Some("slk-seb"), None), "ROH");
        let nothing_yet = translation_codes(&[], Some("slk-seb"), Some("eng-kjv"));
        assert_eq!(nothing_yet, "SEB + KJV");
        assert_eq!(translation_codes(&[], None, None), "");
    }

    #[test]
    fn a_card_names_its_verses() {
        let one = slide("Ján 3:16-18 (SEB)", "", Some(meta("slk-seb", &[(16, 16)])));
        assert_eq!(slide_verse_label(&one), "Ján 3:16");
        let range = slide("Ján 3:16-18 (SEB)", "", Some(meta("slk-seb", &[(16, 17)])));
        assert_eq!(slide_verse_label(&range), "Ján 3:16-17");
        let list = slide(
            "Ján 3:16-18 (SEB)",
            "",
            Some(meta("slk-seb", &[(16, 16), (18, 18)])),
        );
        assert_eq!(slide_verse_label(&list), "Ján 3:16, 18");
    }

    #[test]
    fn caption_joins_the_composers_one_verse_ranges() {
        // The live composer lists every verse on its own.
        let per_verse = slide(
            "Ján 3:16-18 (SEB)",
            "",
            Some(meta("slk-seb", &[(16, 16), (17, 17), (18, 18)])),
        );
        assert_eq!(slide_verse_label(&per_verse), "Ján 3:16-18");
        let gap = slide(
            "Ján 3:16-18 (SEB)",
            "",
            Some(meta("slk-seb", &[(16, 16), (17, 17), (19, 20)])),
        );
        assert_eq!(slide_verse_label(&gap), "Ján 3:16-17, 19-20");
    }

    /// #1026: both cards of a split verse name their part ("3:4a", "3:4b"),
    /// whichever reference the passage carries.
    #[test]
    fn caption_of_a_split_verse_names_its_part() {
        let mut first = slide("Ján 3:1-8 (SEB)", "", Some(meta("slk-seb", &[(4, 4)])));
        first.bible_main = "4a. Nikodém mu povedal:".into();
        let mut second = slide("Ján 3:1-8 (SEB)", "", Some(meta("slk-seb", &[(4, 4)])));
        second.bible_main = "4b. Ako sa môže človek narodiť?".into();
        assert_eq!(slide_verse_label(&first), "Ján 3:4a");
        assert_eq!(slide_verse_label(&second), "Ján 3:4b");
        let mut many = slide("Ján 3:4 (SEB)", "", Some(meta("slk-seb", &[(4, 4)])));
        many.bible_main = "4aa. koniec".into();
        assert_eq!(slide_verse_label(&many), "Ján 3:4aa");
        // A whole verse, or a letter that is not a part prefix, stays plain.
        let mut whole = slide("Ján 3:4 (SEB)", "", Some(meta("slk-seb", &[(4, 4)])));
        whole.bible_main = "4. Nikodém mu povedal".into();
        assert_eq!(slide_verse_label(&whole), "Ján 3:4");
        let mut other = slide("Ján 3:4 (SEB)", "", Some(meta("slk-seb", &[(4, 4)])));
        other.bible_main = "5a. iný verš".into();
        assert_eq!(slide_verse_label(&other), "Ján 3:4");
    }

    #[test]
    fn caption_of_a_slide_without_any_reference_is_its_number() {
        assert_eq!(slide_verse_label(&slide("", "", None)), "");
    }

    #[test]
    fn caption_falls_back_to_the_reference() {
        assert_eq!(
            slide_verse_label(&slide("Rim 8:28 (SEB)", "", None)),
            "Rim 8:28"
        );
        let mut bookless = meta("slk-seb", &[(1, 1)]);
        bookless.book = String::new();
        assert_eq!(
            slide_verse_label(&slide("Rim 8:28 (SEB)", "", Some(bookless))),
            "Rim 8:28"
        );
    }

    #[test]
    fn on_wall_needs_the_same_text_of_the_same_chapter() {
        let output = BibleSlideOutput::new("16. Veď", "Ján 3:16 (SEB)", "", "", chrono::Utc::now());
        assert!(is_on_wall(Some(&output), "16. Veď", "Ján 3:16 (SEB)"));
        assert!(is_on_wall(Some(&output), "16. Veď", "Ján 3:16-18 (SEB)"));
        assert!(!is_on_wall(Some(&output), "16. Veď", "Ján 3:16 (ROH)"));
        assert!(!is_on_wall(Some(&output), "16. Veď", "Ján 4:16 (SEB)"));
        assert!(!is_on_wall(Some(&output), "17. Lebo", "Ján 3:16 (SEB)"));
        assert!(!is_on_wall(None, "16. Veď", "Ján 3:16 (SEB)"));
        let blank = BibleSlideOutput::new("", "", "", "", chrono::Utc::now());
        assert!(!is_on_wall(Some(&blank), "", ""));
    }
}
