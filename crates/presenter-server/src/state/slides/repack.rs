//! #1039: re-pack a saved Bible presentation to a new character limit.
//!
//! The owner changes the limit in the Bible settings; sermons regenerate
//! themselves (#851 P3), plain presentations keep their old split until the
//! operator asks for "Použiť aj na prezentácie". This module is the pure half:
//!
//! - A PASSAGE is a run of consecutive slides with the same main + secondary
//!   reference whose every line is a verse line (`16. `, `16a. `). Any other
//!   slide (emphasis, free text, an operator note) stays exactly as it is and
//!   ends the run.
//! - The parts of a split verse (`16a. `, `16b. `, …) are joined back into one
//!   verse (the `…` placeholder of an empty part dropped), then the verses are
//!   packed with the composer's rule (`SlideDraft`: `\n`-joined lines, counted
//!   in `chars()`, main AND translation ≤ limit) and a verse longer than the
//!   limit is split again by `verse_split::split_verse` — main and translation
//!   into the same number of parts.
//! - The words never change (the operator's edits such as capitals stay); a
//!   passage whose texts come out the same keeps its slides untouched.

use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef};
use presenter_core::{BiblePresentationSlide, BibleSlideId, SlideText};
use std::collections::HashMap;

use super::compose::SlideDraft;
use super::verse_split::split_verse;

/// The result of re-packing one presentation's slides.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Repacked {
    pub(crate) slides: Vec<BiblePresentationSlide>,
    /// False when every slide came out unchanged (nothing to store).
    pub(crate) changed: bool,
}

/// One line of a stored verse slide: `16. text` → (16, "", "text"),
/// `16a. text` → (16, "a", "text").
#[derive(Debug, Clone, PartialEq, Eq)]
struct VerseLine {
    number: u32,
    letter: String,
    text: String,
}

/// A verse read back from the slides: its number, main text and translation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Verse {
    number: u32,
    main: String,
    translation: Option<String>,
}

/// One packed slide: its two texts and the verse spans on it.
struct PackedSlide {
    main: String,
    translation: String,
    verses: Vec<(u16, u16)>,
}

/// Re-pack `slides` (one presentation, in order) to `character_limit`.
pub(crate) fn repack_bible_slides(
    slides: &[BiblePresentationSlide],
    character_limit: u32,
) -> Repacked {
    let limit = character_limit as usize;
    let mut out = Vec::with_capacity(slides.len());
    let mut changed = false;
    let mut index = 0;
    while index < slides.len() {
        let Some(run_end) = passage_end(slides, index) else {
            out.push(slides[index].clone());
            index += 1;
            continue;
        };
        let run = &slides[index..run_end];
        let packed = pack_passage(run, limit);
        if same_texts(run, &packed) {
            out.extend(run.iter().cloned());
        } else {
            changed = true;
            out.extend(rebuild_slides(run, packed));
        }
        index = run_end;
    }
    Repacked {
        slides: out,
        changed,
    }
}

/// The end (exclusive) of the passage starting at `start`, or `None` when the
/// slide at `start` is not a verse slide.
fn passage_end(slides: &[BiblePresentationSlide], start: usize) -> Option<usize> {
    let first = slides.get(start)?;
    read_verse_slide(first)?;
    let mut end = start + 1;
    while let Some(next) = slides.get(end) {
        let same_reference = next.main_reference == first.main_reference
            && next.secondary_reference == first.secondary_reference;
        if !same_reference || read_verse_slide(next).is_none() {
            break;
        }
        end += 1;
    }
    Some(end)
}

/// `16. text` / `16a. text` → its number, letter and text; `None` for any
/// other line.
fn parse_verse_line(line: &str) -> Option<VerseLine> {
    let digits_end = line
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(line.len(), |(i, _)| i);
    if digits_end == 0 {
        return None;
    }
    let number: u32 = line[..digits_end].parse().ok()?;
    let rest = &line[digits_end..];
    let letters_end = rest
        .char_indices()
        .find(|(_, c)| !c.is_ascii_lowercase())
        .map_or(rest.len(), |(i, _)| i);
    let letter = &rest[..letters_end];
    let text = rest[letters_end..].strip_prefix(". ")?;
    Some(VerseLine {
        number,
        letter: letter.to_string(),
        text: text.to_string(),
    })
}

/// The verse lines of a slide with their translation, or `None` when the
/// slide is not made of verse lines only (it then stays as it is). A
/// translation line must belong to one of the slide's main lines.
fn read_verse_slide(slide: &BiblePresentationSlide) -> Option<Vec<(VerseLine, Option<String>)>> {
    let main = slide.main.value();
    if main.trim().is_empty() {
        return None;
    }
    let lines: Vec<VerseLine> = main
        .split('\n')
        .map(parse_verse_line)
        .collect::<Option<_>>()?;
    let mut translations: HashMap<(u32, String), String> = HashMap::new();
    for line in slide.secondary.value().split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let parsed = parse_verse_line(line)?;
        translations.insert((parsed.number, parsed.letter), parsed.text);
    }
    let known = translations
        .keys()
        .all(|key| lines.iter().any(|l| l.number == key.0 && l.letter == key.1));
    if !known {
        return None;
    }
    Some(
        lines
            .into_iter()
            .map(|line| {
                let translation = translations.remove(&(line.number, line.letter.clone()));
                (line, translation)
            })
            .collect(),
    )
}

/// The verses of a passage, the parts of a split verse joined back.
fn passage_verses(run: &[BiblePresentationSlide]) -> Vec<Verse> {
    let mut verses: Vec<Verse> = Vec::new();
    // Whether the last verse came from a lettered part (a following part of
    // the same number continues it; a repeated plain number never does).
    let mut last_was_part = false;
    for (line, translation) in run.iter().filter_map(read_verse_slide).flatten() {
        let is_part = !line.letter.is_empty();
        // The `…` of a part whose main text had no word (verse_split).
        let main_text = if is_part && line.text == "…" {
            String::new()
        } else {
            line.text
        };
        let continues =
            is_part && last_was_part && verses.last().is_some_and(|v| v.number == line.number);
        if let (true, Some(last)) = (continues, verses.last_mut()) {
            append_words(&mut last.main, &main_text);
            if let Some(text) = translation {
                append_words(last.translation.get_or_insert_with(String::new), &text);
            }
        } else {
            verses.push(Verse {
                number: line.number,
                main: main_text,
                translation,
            });
        }
        last_was_part = is_part;
    }
    verses
}

fn append_words(target: &mut String, words: &str) {
    if words.is_empty() {
        return;
    }
    if !target.is_empty() {
        target.push(' ');
    }
    target.push_str(words);
}

/// Pack the passage's verses with the composer's rule (#828, #1026).
fn pack_passage(run: &[BiblePresentationSlide], limit: usize) -> Vec<PackedSlide> {
    let mut packed = Vec::new();
    let mut draft = SlideDraft::default();
    for verse in passage_verses(run) {
        let span = u16::try_from(verse.number).unwrap_or(u16::MAX);
        let main_line = format!("{}. {}", verse.number, verse.main);
        let translation_line = verse
            .translation
            .as_ref()
            .map(|text| format!("{}. {text}", verse.number));
        if SlideDraft::default().would_exceed(&main_line, translation_line.as_deref(), limit) {
            flush(&mut packed, &mut draft);
            let parts = split_verse(
                verse.number,
                &verse.main,
                verse.translation.as_deref(),
                limit,
            );
            for part in parts {
                let mut part_draft = SlideDraft::default();
                part_draft.push(&part.main, part.translation.as_deref(), (span, span));
                flush(&mut packed, &mut part_draft);
            }
            continue;
        }
        if !draft.is_empty() && draft.would_exceed(&main_line, translation_line.as_deref(), limit) {
            flush(&mut packed, &mut draft);
        }
        draft.push(&main_line, translation_line.as_deref(), (span, span));
    }
    flush(&mut packed, &mut draft);
    packed
}

fn flush(packed: &mut Vec<PackedSlide>, draft: &mut SlideDraft) {
    let draft = std::mem::take(draft);
    if draft.is_empty() {
        return;
    }
    packed.push(PackedSlide {
        main: draft.main,
        translation: draft.translation,
        verses: draft.verses,
    });
}

fn same_texts(run: &[BiblePresentationSlide], packed: &[PackedSlide]) -> bool {
    run.len() == packed.len()
        && run.iter().zip(packed).all(|(slide, new)| {
            slide.main.value() == new.main && slide.secondary.value().trim() == new.translation
        })
}

/// The passage's new slides: the references and the metadata of its first
/// slide (with each slide's own verses), the old ids reused in order.
fn rebuild_slides(
    run: &[BiblePresentationSlide],
    packed: Vec<PackedSlide>,
) -> Vec<BiblePresentationSlide> {
    let Some(template) = run.first() else {
        return Vec::new();
    };
    packed
        .into_iter()
        .enumerate()
        .map(|(index, slide)| BiblePresentationSlide {
            id: run.get(index).map_or_else(BibleSlideId::new, |old| old.id),
            order: 0,
            // Stored words re-packed, not new text: a packed slide is within
            // the limit (≤ 4000, the Prepared page), so it never trips the cap.
            main: SlideText::from_stored_unchecked(slide.main),
            main_reference: template.main_reference.clone(),
            secondary: SlideText::from_stored_unchecked(slide.translation),
            secondary_reference: template.secondary_reference.clone(),
            metadata: template
                .metadata
                .as_ref()
                .map(|metadata| with_verses(metadata, &slide.verses)),
        })
        .collect()
}

fn with_verses(metadata: &BibleSlideMetadata, verses: &[(u16, u16)]) -> BibleSlideMetadata {
    BibleSlideMetadata {
        verses: verses
            .iter()
            .map(|(start, end)| BibleSlideVerseRef::new(*start, *end))
            .collect(),
        ..metadata.clone()
    }
}
