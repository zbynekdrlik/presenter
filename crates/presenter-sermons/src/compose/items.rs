//! The slides of what the AI chat makes from a sermon somebody pasted: a stream
//! of verses and emphasised words, packed by the same rules as a passage of the
//! console. The evaluation of the AI models replays its answers through it.

use std::collections::BTreeSet;

use presenter_core::bible::sermon::{verse_suffix, VerseMark};
use presenter_core::bible::verse_text::VERSE_SEPARATOR;

use super::verse_split::split_verse;

/// Typed input for the AI-facing bible composer. A stream of these is
/// produced by the LLM after it edits DB verses against the sermon text,
/// and the server composes slides out of the stream respecting the
/// character limit, counted in characters like live mode (#828). AI slides
/// carry no translation text, so only the main text is measured.
#[derive(Debug, Clone)]
pub enum BibleItem {
    Verse {
        number: u32,
        text: String,
        book: String,
        chapter: u32,
        translation: String,
    },
    Emphasis {
        text: String,
    },
}

/// A slide produced by `compose_bible_items_into_slides`. Plain data —
/// the tool handler wraps it into `BiblePresentationSlide` for persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedBibleSlide {
    pub main: String,
    pub main_reference: String,
}

/// Format a sorted set of verse numbers as a reference suffix through the core
/// label formatter (#939): runs of consecutive verses (`"17"`, `"17-20"`,
/// `"1-11, 20-22"`), never a verse-by-verse comma list. Empty set → "".
fn format_verse_range(verses: &BTreeSet<u32>) -> String {
    let marks: Vec<VerseMark> = verses
        .iter()
        .map(|n| VerseMark::plain(u16::try_from(*n).unwrap_or(u16::MAX)))
        .collect();
    verse_suffix(&marks)
}

/// One passage of an items stream: its book, chapter and translation and the
/// verse numbers it holds.
struct Passage {
    book: String,
    chapter: u32,
    translation: String,
    verses: BTreeSet<u32>,
}

impl Passage {
    /// "1. Samuelova 4:1-11 (SEB)" — the label every slide of the passage shows.
    fn reference(&self) -> String {
        format!(
            "{} {}:{} ({})",
            self.book,
            self.chapter,
            format_verse_range(&self.verses),
            self.translation
        )
    }

    /// True when `number` of `book`/`chapter`/`translation` continues this
    /// passage: the same verse again (a #394 continuation fragment) or the
    /// next one.
    fn continues_with(&self, number: u32, book: &str, chapter: u32, translation: &str) -> bool {
        let Some(last) = self.verses.last().copied() else {
            return false;
        };
        self.book == book
            && self.chapter == chapter
            && self.translation == translation
            && (number == last || last.checked_add(1) == Some(number))
    }
}

/// Pass 1 (#939): split the stream into passages. A passage is a run of verse
/// items of one book, chapter and translation whose numbers repeat or step by
/// one; an emphasis item between them does not end it (#292). A gap or a step
/// back starts a NEW passage — the owner's 1Sa 4:1-11 + 4:20-22 are two
/// passages, never one "4:1, 2, …, 22" label. Returns the passage index of
/// every item (`None` for an emphasis) and the passages.
fn split_passages(items: &[BibleItem]) -> (Vec<Option<usize>>, Vec<Passage>) {
    let mut passages: Vec<Passage> = Vec::new();
    let mut index_of_item: Vec<Option<usize>> = Vec::with_capacity(items.len());
    for item in items {
        let BibleItem::Verse {
            number,
            book,
            chapter,
            translation,
            ..
        } = item
        else {
            index_of_item.push(None);
            continue;
        };
        let continues = passages
            .last()
            .is_some_and(|p| p.continues_with(*number, book, *chapter, translation));
        if !continues {
            passages.push(Passage {
                book: book.clone(),
                chapter: *chapter,
                translation: translation.clone(),
                verses: BTreeSet::new(),
            });
        }
        let index = passages.len() - 1;
        if let Some(passage) = passages.get_mut(index) {
            passage.verses.insert(*number);
        }
        index_of_item.push(Some(index));
    }
    (index_of_item, passages)
}

/// Compose a stream of `BibleItem` into slides. The greedy-packing rule of
/// a passage (`passage.rs`), on the main text only (AI slides have no
/// translation text): accumulate verses into one slide until the next verse
/// would overflow the character limit (characters, never bytes — #828), then
/// flush. Emphasis items and a new passage (translation/book/chapter change or
/// a gap in the verse numbers, #939) force a slide break.
///
/// Consecutive `Verse` items that share the same verse number are merged back
/// into one whole verse first (issue #394). The limit is then a HARD maximum
/// (#1026): a verse whose line does not fit on its own is split into the
/// fewest parts that do (`1a. `, `1b. `, … — `verse_split`), each a slide of
/// its own, so every composed slide passes the validator's length rule.
pub fn compose_bible_items_into_slides(
    items: &[BibleItem],
    character_limit: u32,
) -> Vec<ComposedBibleSlide> {
    let limit = character_limit as usize;
    let mut slides: Vec<ComposedBibleSlide> = Vec::new();

    // Pass 1: split the stream into passages (#939). Slides flushed in pass 2
    // use their passage's full verse set for the reference label, so all
    // slides of one passage display the same reference (issue #292).
    let (passage_of_item, passages) = split_passages(items);

    // Accumulator for the current verse slide.
    let mut acc = VerseAccumulator {
        limit,
        ..VerseAccumulator::default()
    };

    for (item, passage) in items.iter().zip(passage_of_item) {
        match item {
            BibleItem::Emphasis { text } => {
                acc.flush(&mut slides, &passages);
                slides.push(ComposedBibleSlide {
                    main: text.clone(),
                    main_reference: String::new(),
                });
            }
            BibleItem::Verse { number, text, .. } => {
                // A new passage (another translation / book / chapter, or a
                // gap in the verse numbers — #939) forces a slide break.
                if acc.group.is_some() && acc.group != passage {
                    acc.flush(&mut slides, &passages);
                }

                // Issue #394: the LLM's oversized-single-verse recovery path may
                // emit ONE logical verse as several consecutive `Verse` items
                // that share the SAME verse number. Merge those back into the
                // current line so the verse is never split mid-text — a whole
                // verse always lands intact on a slide.
                if acc.numbers.last() == Some(number) && !acc.lines.is_empty() {
                    // If the fragment would push this slide over the limit while
                    // OTHER (earlier-numbered) verses already share it, flush
                    // those earlier verses first so this growing verse ends up
                    // WHOLE on its own slide — never an oversized multi-verse
                    // slide that the validator would then reject. (flush_keeping_last
                    // is a no-op when the verse is alone on the slide, so no extra
                    // line-count guard is needed here.)
                    if acc.would_overflow_merge(text.chars().count(), limit) {
                        acc.flush_keeping_last(&mut slides, &passages);
                    }
                    if let Some(last) = acc.lines.last_mut() {
                        last.push(' ');
                        last.push_str(text);
                        acc.group = passage;
                        continue;
                    }
                }

                let line = format!("{number}. {text}");
                if acc.would_overflow(line.chars().count(), limit) {
                    acc.flush(&mut slides, &passages);
                }

                acc.lines.push(line);
                acc.numbers.push(*number);
                acc.group = passage;
            }
        }
    }

    acc.flush(&mut slides, &passages);
    slides
}

/// Mutable accumulator for the verses being packed onto the current slide.
/// `group` is the index (into the pass-1 passages) of the in-progress slide's
/// passage; `limit` the character limit a flushed lone verse is split to.
#[derive(Default)]
struct VerseAccumulator {
    lines: Vec<String>,
    numbers: Vec<u32>,
    group: Option<usize>,
    limit: usize,
}

impl VerseAccumulator {
    /// True when appending `new_line_len` chars as a NEW line would push the
    /// joined slide past `limit` AND there is already content to flush. A lone
    /// verse (empty accumulator) is never reported as overflowing: it may still
    /// grow by same-number fragments (#394), and `flush` splits it into parts
    /// when it alone exceeds the limit (#1026).
    fn would_overflow(&self, new_line_len: usize, limit: usize) -> bool {
        if self.lines.is_empty() {
            return false;
        }
        let existing_len: usize = self.lines.iter().map(|line| line.chars().count()).sum();
        // joined existing verses = existing_len + (len - 1) one-character
        // separators (#1039: one space); adding a separator + the new verse =
        // + 1 + new_line_len -> existing_len + len + new_line_len.
        let prospective = existing_len + self.lines.len() + new_line_len;
        prospective > limit
    }

    /// True when MERGING `frag_len` chars (plus a joining space) into the last
    /// line would push the joined slide past `limit`. Used to decide whether a
    /// same-number continuation fragment should force the EARLIER verses on the
    /// slide onto their own slide first (so the growing verse stays whole on its
    /// own slide rather than producing a rejected oversized multi-verse slide).
    fn would_overflow_merge(&self, frag_len: usize, limit: usize) -> bool {
        if self.lines.is_empty() {
            return false;
        }
        let existing_len: usize = self.lines.iter().map(|line| line.chars().count()).sum();
        // current joined length + " " + fragment.
        let prospective = existing_len + (self.lines.len() - 1) + 1 + frag_len;
        prospective > limit
    }

    /// Build the reference label for a passage from its full verse set.
    fn group_reference(group: usize, passages: &[Passage]) -> String {
        passages
            .get(group)
            .map(Passage::reference)
            .unwrap_or_default()
    }

    /// Flush every accumulated line EXCEPT the last into one slide, keeping the
    /// last line (and its verse number) in the accumulator. Used when a
    /// same-number continuation fragment would overflow a slide that also holds
    /// earlier verses: the earlier verses flush, the growing verse stays.
    fn flush_keeping_last(&mut self, slides: &mut Vec<ComposedBibleSlide>, passages: &[Passage]) {
        if self.lines.len() < 2 {
            return;
        }
        let Some(group) = self.group else {
            return;
        };
        let last_line = self.lines.pop().unwrap_or_default();
        let last_number = self.numbers.pop();
        let main = self.lines.join(VERSE_SEPARATOR);
        slides.push(ComposedBibleSlide {
            main,
            main_reference: Self::group_reference(group, passages),
        });
        self.lines.clear();
        self.numbers.clear();
        self.lines.push(last_line);
        if let Some(n) = last_number {
            self.numbers.push(n);
        }
        // group stays set — the kept verse continues in the same group.
    }

    /// Flush the accumulated verses into one slide. The reference is derived
    /// from the PASSAGE's full verse set (pass 1), not from `numbers`, so every
    /// slide of one passage displays the same label.
    ///
    /// Uses let-else so there is no panic path — if an invariant is broken by a
    /// future refactor (e.g., group set without lines), the flush is a no-op
    /// rather than a crash.
    fn flush(&mut self, slides: &mut Vec<ComposedBibleSlide>, passages: &[Passage]) {
        if self.lines.is_empty() {
            self.group = None;
            return;
        }
        let Some(group) = self.group.take() else {
            self.lines.clear();
            self.numbers.clear();
            return;
        };
        if self.numbers.is_empty() {
            self.lines.clear();
            return;
        }
        let reference = Self::group_reference(group, passages);
        for main in self.slide_texts() {
            slides.push(ComposedBibleSlide {
                main,
                main_reference: reference.clone(),
            });
        }
        self.lines.clear();
        self.numbers.clear();
    }

    /// The texts of the accumulated slide: the joined lines, or — for a lone
    /// verse longer than the limit — the lines of its split parts (#1026).
    fn slide_texts(&self) -> Vec<String> {
        let main = self.lines.join(VERSE_SEPARATOR);
        let (Some(number), 1) = (self.numbers.first(), self.numbers.len()) else {
            return vec![main];
        };
        if main.chars().count() <= self.limit {
            return vec![main];
        }
        let prefix = format!("{number}. ");
        let text = main.strip_prefix(&prefix).unwrap_or(&main);
        split_verse(*number, text, None, self.limit)
            .into_iter()
            .map(|part| part.main)
            .collect()
    }
}
