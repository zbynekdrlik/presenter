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
//!   packed with the composer's rule (`SlideDraft`: verses joined by one
//!   space (#1039), counted in `chars()`, main AND translation ≤ limit) and a verse longer than the
//!   limit is split again by `verse_split::split_verse` — main and translation
//!   into the same number of parts.
//! - A slide is read back by `verse_text::read_verse_text`: the old format
//!   (one verse per line) and the running text (`38. … 39. …`, #1039), whose
//!   markers are found in verse order (the slide's metadata verses), never by
//!   a bare number pattern. A re-pack writes the running text.
//! - The words never change (the operator's edits such as capitals stay); a
//!   passage whose texts come out the same keeps its slides untouched.

use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef};
use presenter_core::{BiblePresentationSlide, BibleSlideId, SlideText};
use std::collections::{HashMap, HashSet};

use super::compose::SlideDraft;
use super::verse_split::{part_letter, split_verse};
use super::verse_text::{read_verse_text, VerseSegment};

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
    /// The letter of a split verse's part (`a`, `b`, …).
    part: Option<String>,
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
            let per_slide = names_own_verses(slides, index, run_end);
            out.extend(rebuild_slides(run, packed, per_slide));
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
        let continues = same_reference
            || slides
                .get(end - 1)
                .is_some_and(|prev| continues_split_verse(prev, next));
        if !continues || read_verse_slide(next).is_none() {
            break;
        }
        end += 1;
    }
    Some(end)
}

/// Whether `next` holds the next part of the verse `prev` ends with (`3a` →
/// `3b`) in the same book, chapter and translation. A whole-chapter preview
/// labels each part on its own (`4:3a`, `4:3b`, #1028), so the parts of one
/// verse belong to one run whatever their labels: joined back and split
/// again, they come out unchanged at an unchanged limit.
fn continues_split_verse(prev: &BiblePresentationSlide, next: &BiblePresentationSlide) -> bool {
    let last = read_verse_slide(prev).and_then(|lines| lines.into_iter().last());
    let first = read_verse_slide(next).and_then(|lines| lines.into_iter().next());
    let (Some((last, _)), Some((first, _))) = (last, first) else {
        return false;
    };
    let same_place = match (&prev.metadata, &next.metadata) {
        (Some(a), Some(b)) => {
            a.book == b.book && a.chapter == b.chapter && a.translation_code == b.translation_code
        }
        (None, None) => true,
        _ => false,
    };
    same_place
        && !last.letter.is_empty()
        && first.number == last.number
        && next_part_letter(&last.letter).as_deref() == Some(first.letter.as_str())
}

/// The letter after `letter` (`a` → `b`, `z` → `aa`); `None` for no letter.
fn next_part_letter(letter: &str) -> Option<String> {
    (0..MAX_PARTS)
        .position(|index| part_letter(index) == letter)
        .map(|index| part_letter(index + 1))
}

/// More parts than any limit the Prepared page accepts can produce.
const MAX_PARTS: usize = 1000;

impl From<VerseSegment> for VerseLine {
    fn from(segment: VerseSegment) -> Self {
        Self {
            number: segment.number,
            letter: segment.letter,
            text: segment.text,
        }
    }
}

/// The verse numbers the slide's metadata says it holds, in order (empty
/// without metadata): they tell the verse markers from a number with a dot
/// inside a verse (#1039).
fn metadata_verses(slide: &BiblePresentationSlide) -> Vec<u32> {
    slide
        .metadata
        .as_ref()
        .map(|metadata| {
            metadata
                .verses
                .iter()
                .flat_map(|verse| u32::from(verse.start)..=u32::from(verse.end.max(verse.start)))
                .collect()
        })
        .unwrap_or_default()
}

/// The verse lines of a slide with their translation, or `None` when the
/// slide is not made of verse lines only (it then stays as it is). A
/// translation line must belong to one of the slide's main lines.
fn read_verse_slide(slide: &BiblePresentationSlide) -> Option<Vec<(VerseLine, Option<String>)>> {
    let main = slide.main.value();
    if main.trim().is_empty() {
        return None;
    }
    let lines: Vec<VerseLine> = read_verse_text(main, &metadata_verses(slide))?
        .into_iter()
        .map(VerseLine::from)
        .collect();
    // A label twice on one slide (an operator paste) would pair a
    // translation with the wrong line or drop one: keep such a slide as is.
    let mut keys = HashSet::new();
    if !lines
        .iter()
        .all(|l| keys.insert((l.number, l.letter.as_str())))
    {
        return None;
    }
    let numbers: Vec<u32> = lines.iter().map(|line| line.number).collect();
    let mut translations: HashMap<(u32, String), String> = HashMap::new();
    let secondary = slide.secondary.value();
    let secondary_lines = if secondary.trim().is_empty() {
        Vec::new()
    } else {
        read_verse_text(secondary, &numbers)?
    };
    for parsed in secondary_lines {
        if translations
            .insert((parsed.number, parsed.letter), parsed.text)
            .is_some()
        {
            return None;
        }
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
            for (index, part) in parts.into_iter().enumerate() {
                let mut part_draft = SlideDraft::default();
                part_draft.push(&part.main, part.translation.as_deref(), (span, span));
                flush(&mut packed, &mut part_draft);
                if let Some(slide) = packed.last_mut() {
                    slide.part = Some(part_letter(index));
                }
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
        part: None,
    });
}

fn same_texts(run: &[BiblePresentationSlide], packed: &[PackedSlide]) -> bool {
    run.len() == packed.len()
        && run.iter().zip(packed).all(|(slide, new)| {
            slide.main.value() == new.main && slide.secondary.value().trim() == new.translation
        })
}

/// The passage's new slides: the references and the metadata of its first
/// slide (with each slide's own verses), the old ids reused in order. With
/// `per_slide` (a whole-chapter preview saved slide by slide, #1028) each
/// new slide's labels name its own verses (`4:14`, `4:14a`), never the
/// verses of the slide it was split from.
fn rebuild_slides(
    run: &[BiblePresentationSlide],
    packed: Vec<PackedSlide>,
    per_slide: bool,
) -> Vec<BiblePresentationSlide> {
    let Some(template) = run.first() else {
        return Vec::new();
    };
    packed
        .into_iter()
        .enumerate()
        .map(|(index, slide)| {
            let suffix = per_slide.then(|| packed_suffix(&slide));
            let label = |label: &str| match &suffix {
                Some(suffix) => with_suffix(label, suffix),
                None => label.to_string(),
            };
            BiblePresentationSlide {
                id: run.get(index).map_or_else(BibleSlideId::new, |old| old.id),
                order: 0,
                main_reference: label(&template.main_reference),
                secondary_reference: label(&template.secondary_reference),
                metadata: template
                    .metadata
                    .as_ref()
                    .map(|metadata| BibleSlideMetadata {
                        verses: slide
                            .verses
                            .iter()
                            .map(|(start, end)| BibleSlideVerseRef::new(*start, *end))
                            .collect(),
                        main_reference_label: metadata.main_reference_label.as_deref().map(label),
                        translation_reference_label: metadata
                            .translation_reference_label
                            .as_deref()
                            .map(label),
                        ..metadata.clone()
                    }),
                // Stored words re-packed, not new text: a packed slide is
                // within the limit (≤ 4000, the Prepared page).
                main: SlideText::from_stored_unchecked(slide.main),
                secondary: SlideText::from_stored_unchecked(slide.translation),
            }
        })
        .collect()
}

/// The verse part of a reference label: `"Nehemiáš 4:14-16 (ROH)"` → `14-16`.
fn label_suffix(label: &str) -> Option<&str> {
    let colon = label.rfind(':')?;
    let end = label[colon..].find(" (").map_or(label.len(), |i| colon + i);
    Some(&label[colon + 1..end])
}

/// `label` naming `suffix` instead of its own verses; unchanged when it has
/// no `chapter:verses` part.
fn with_suffix(label: &str, suffix: &str) -> String {
    match (label.rfind(':'), label_suffix(label)) {
        (Some(colon), Some(old)) => {
            let rest = &label[colon + 1 + old.len()..];
            format!("{}{suffix}{rest}", &label[..=colon])
        }
        _ => label.to_string(),
    }
}

/// The verses a packed slide names: `14`, `14-16`, `14a`.
fn packed_suffix(slide: &PackedSlide) -> String {
    let start = slide.verses.first().map_or(0, |v| v.0);
    let end = slide.verses.last().map_or(start, |v| v.1);
    match &slide.part {
        Some(letter) => format!("{start}{letter}"),
        None if end > start => format!("{start}-{end}"),
        None => start.to_string(),
    }
}

/// Whether the run `start..end` comes from a passage saved slide by slide
/// with per-slide labels (#1028, a whole chapter without an end verse):
/// either the parts of one verse under their own labels (`4:3a`, `4:3b`), or
/// ONE slide whose label names exactly its own verses next to a verse slide
/// of the same book, chapter and translation with another label. A run of
/// several slides under one label is a passage label (#292) and stays. A
/// single-slide explicit range next to a same-chapter neighbour cannot be
/// told apart and is labelled per slide too (accepted).
fn names_own_verses(slides: &[BiblePresentationSlide], start: usize, end: usize) -> bool {
    let Some(run) = slides.get(start..end) else {
        return false;
    };
    if run.iter().any(|slide| {
        run.first()
            .is_some_and(|f| f.main_reference != slide.main_reference)
    }) {
        return true; // the parts of one verse, each under its own label
    }
    if run.len() != 1 {
        return false;
    }
    let (Some(first), Some(lines)) = (run.first(), run_lines(run)) else {
        return false;
    };
    let Some(metadata) = &first.metadata else {
        return false;
    };
    if label_suffix(&first.main_reference) != Some(lines.as_str()) {
        return false;
    }
    let same_place = |other: &BiblePresentationSlide| {
        other.main_reference != first.main_reference
            && read_verse_slide(other).is_some()
            && other.metadata.as_ref().is_some_and(|m| {
                m.book == metadata.book
                    && m.chapter == metadata.chapter
                    && m.translation_code == metadata.translation_code
            })
    };
    let before = start.checked_sub(1).and_then(|i| slides.get(i));
    before.is_some_and(same_place) || slides.get(end).is_some_and(same_place)
}

/// The verses the run's lines name, like a per-slide label: `14`, `14-16`,
/// `14a` (one part line).
fn run_lines(run: &[BiblePresentationSlide]) -> Option<String> {
    let lines: Vec<VerseLine> = run
        .iter()
        .filter_map(read_verse_slide)
        .flatten()
        .map(|(line, _)| line)
        .collect();
    let (first, last) = (lines.first()?, lines.last()?);
    Some(match (lines.len(), first.number == last.number) {
        (1, _) => format!("{}{}", first.number, first.letter),
        (_, true) => first.number.to_string(),
        _ => format!("{}-{}", first.number, last.number),
    })
}
