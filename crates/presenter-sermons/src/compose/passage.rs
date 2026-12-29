//! The slides of consecutive verses, the second language beside them.

use std::collections::HashMap;

use presenter_core::bible::sermon::translation_short_code;
use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef, SlideValidationError};
use presenter_core::{
    BiblePassage, BiblePresentationSlide, BibleSlideId, BibleTranslation, SlideText,
};

use super::draft::SlideDraft;
use super::verse_split::{part_letter, split_verse};

/// The words of the slides.
pub(crate) struct Verses<'a> {
    pub(crate) translation: &'a BibleTranslation,
    pub(crate) verses: &'a [BiblePassage],
    pub(crate) second: Option<&'a BibleTranslation>,
    /// By the verse number.
    pub(crate) second_verses: &'a HashMap<u16, BiblePassage>,
}

/// What a slide says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Labels {
    pub(crate) main: String,
    /// None without words of the second translation.
    pub(crate) second: Option<String>,
}

pub(crate) enum Named {
    /// The whole passage on every slide (`Ján 3:16-18`): a first and a last
    /// verse were asked for.
    Passage(u16, u16),
    /// The verses ON each slide (`Nehemiáš 4:14`, `4:14a` for a part of one):
    /// a whole chapter was asked for, and a shown verse never names a whole
    /// chapter (#1028).
    EachSlide,
    /// A sermon's own, counted from the words the preacher left (`16a`, #851).
    As(Labels),
}

/// `"{verse}. {text}"` one after the other, a new slide when the LONGER of the
/// main and the second text would pass `character_limit` characters (#828).
/// The limit is a hard maximum (#1026): a verse that does not fit on its own is
/// split into the fewest parts that do (`16a. `, `16b. `, …, both languages
/// into the same number), each a slide of its own.
pub(crate) fn compose_passage(
    of: &Verses<'_>,
    named: Named,
    character_limit: u32,
) -> Result<Vec<BiblePresentationSlide>, SlideValidationError> {
    let Some(first) = of.verses.first() else {
        return Ok(Vec::new());
    };
    let mut frame = Frame {
        of,
        first,
        named,
        slides: Vec::new(),
    };
    let limit = character_limit as usize;
    let mut draft = SlideDraft::default();
    for passage in of.verses {
        let verse = passage.reference.verse_start;
        let span = (verse, passage.reference.verse_end);
        let second = of.second_verses.get(&verse);
        let main_line = format!("{verse}. {}", passage.text);
        let second_line = second.map(|one| format!("{}. {}", one.reference.verse_start, one.text));
        let second_line = second_line.as_deref();
        if SlideDraft::default().would_exceed(&main_line, second_line, limit) {
            frame.push(std::mem::take(&mut draft))?;
            let translation = second.map(|one| one.text.as_str());
            let parts = split_verse(u32::from(verse), &passage.text, translation, limit);
            for (index, part) in parts.into_iter().enumerate() {
                let mut part_draft = SlideDraft {
                    part: Some(index),
                    ..SlideDraft::default()
                };
                part_draft.push(&part.main, part.translation.as_deref(), span);
                frame.push(part_draft)?;
            }
            continue;
        }
        if !draft.is_empty() && draft.would_exceed(&main_line, second_line, limit) {
            frame.push(std::mem::take(&mut draft))?;
        }
        draft.push(&main_line, second_line, span);
    }
    frame.push(draft)?;
    Ok(frame.slides)
}

/// Every verse on slides of its own, each as it is when asked for alone.
pub(crate) fn compose_each_verse(
    of: &Verses<'_>,
    character_limit: u32,
) -> Result<Vec<BiblePresentationSlide>, SlideValidationError> {
    let mut slides = Vec::new();
    for passage in of.verses {
        let alone = Verses {
            verses: std::slice::from_ref(passage),
            ..*of
        };
        let verse = passage.reference.verse_start;
        let named = Named::Passage(verse, verse);
        slides.extend(compose_passage(&alone, named, character_limit)?);
    }
    for (order, slide) in (0..).zip(&mut slides) {
        slide.order = order;
    }
    Ok(slides)
}

/// Everything the slides of one passage share besides their text.
struct Frame<'a> {
    of: &'a Verses<'a>,
    first: &'a BiblePassage,
    named: Named,
    slides: Vec<BiblePresentationSlide>,
}

impl Frame<'_> {
    /// A blank draft adds nothing.
    fn push(&mut self, draft: SlideDraft) -> Result<(), SlideValidationError> {
        if draft.main.trim().is_empty() {
            return Ok(());
        }
        let labels = self.labels(&draft);
        let place = &self.first.reference;
        let metadata = BibleSlideMetadata {
            translation_code: self.of.translation.code.clone(),
            secondary_translation_code: self.of.second.map(|second| second.code.clone()),
            book: place.book.clone(),
            book_code: place.book_code.clone(),
            book_number: place.book_number,
            chapter: place.chapter,
            verses: draft
                .verses
                .iter()
                .map(|(start, end)| BibleSlideVerseRef::new(*start, *end))
                .collect(),
            main_reference_label: Some(labels.main.clone()),
            translation_reference_label: labels.second.clone(),
        };
        let order = u32::try_from(self.slides.len()).unwrap_or(u32::MAX);
        self.slides.push(BiblePresentationSlide {
            id: BibleSlideId::new(),
            order,
            main: SlideText::new(&draft.main)?,
            main_reference: labels.main,
            secondary: SlideText::new(&draft.translation)?,
            secondary_reference: labels.second.unwrap_or_default(),
            metadata: Some(metadata),
        });
        Ok(())
    }

    fn labels(&self, draft: &SlideDraft) -> Labels {
        let (start, end) = match &self.named {
            Named::As(labels) => return labels.clone(),
            Named::Passage(start, end) => (*start, *end),
            Named::EachSlide => {
                let start = draft.verses.first().map_or(0, |verses| verses.0);
                (start, draft.verses.last().map_or(start, |verses| verses.1))
            }
        };
        let suffix = match (&self.named, draft.part) {
            (Named::EachSlide, Some(part)) => format!("{start}{}", part_letter(part)),
            _ if end > start => format!("{start}-{end}"),
            _ => start.to_string(),
        };
        let chapter = self.first.reference.chapter;
        let label = |book: &str, translation: &BibleTranslation| {
            let code = translation_short_code(&translation.code);
            format!("{book} {chapter}:{suffix} ({code})")
        };
        let second = self.of.second.zip(self.second_book());
        Labels {
            main: label(&self.first.reference.book, self.of.translation),
            second: second.map(|(translation, book)| label(book, translation)),
        }
    }

    /// As the second translation itself calls it (`1 John` in eng-kjv while the
    /// main slk-seb says `1 Ján`, #824). None when it has none of the verses:
    /// there are no words then, so no label either.
    fn second_book(&self) -> Option<&str> {
        let numbers = self.of.verses.iter().map(|one| one.reference.verse_start);
        let mut held = numbers.filter_map(|verse| self.of.second_verses.get(&verse));
        held.next().map(|verse| verse.reference.book.as_str())
    }
}
