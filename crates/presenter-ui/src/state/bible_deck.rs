//! The cards of the Bible page: the chapter around the passage that is ready,
//! with that passage in its place as it goes to the wall, and the bar of the
//! chapter's verses. The console says what is ready; nothing here sends.
//! Pure, host-tested; the views are `pages/bible_deck.rs`.

use std::collections::HashMap;

use presenter_api::bible::console::{BibleSlide, PassageAsk};
use presenter_api::bible::prepared::SlideText;
use presenter_core::bible::resolver::{segment_label, Segment};
use presenter_core::{BibleReference, BibleSlideId};

use super::bible_console::PreviewTarget;
use super::bible_grid::slide_verse_label;
use super::prepared_saves::text_of;

/// A chapter read verse by verse, for one pair of translations and one limit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    pub key: String,
    pub slides: Vec<BibleSlide>,
    /// The second translation could not be read; it is asked for again.
    pub is_short: bool,
}

impl Chapter {
    /// The slides of one verse, as the verse alone is composed.
    pub fn verse(&self, verse: u16) -> Vec<BibleSlide> {
        let of_verse = |slide: &&BibleSlide| verses_of(slide) == Some((verse, verse));
        self.slides.iter().filter(of_verse).cloned().collect()
    }
}

/// The chapter of `ask`, a request for a passage in it.
pub fn chapter_ask(ask: PassageAsk) -> PassageAsk {
    PassageAsk {
        verse_start: 1,
        verse_end: None,
        verse_by_verse: true,
        query: None,
        ..ask
    }
}

/// Which chapter a passage lies in, read how.
pub fn chapter_key(
    target: &PreviewTarget,
    main: &str,
    second: Option<&str>,
    character_limit: Option<u32>,
) -> String {
    let (book, chapter) = (&target.book.code, target.segment.chapter);
    let second = second.unwrap_or_default();
    let limit = character_limit.unwrap_or_default();
    format!("{book}:{chapter}|{main}|{second}|{limit}")
}

/// One card.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub slide: BibleSlide,
    /// Its place among the slides that are ready.
    pub ready: Option<usize>,
}

/// What a card on the page is drawn for: its texts, not the id of the slide. A
/// verse read again is another slide with the same texts; it keeps its card, and
/// whoever writes in it keeps the caret.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CardKey {
    text: SlideText,
    /// A slide of a sermon; it is not written in here.
    is_of_sermon: bool,
    /// How many cards before it have the same texts.
    before: usize,
}

impl CardKey {
    pub fn of(slide: &BibleSlide, is_of_sermon: bool) -> Self {
        Self {
            text: text_of(slide),
            is_of_sermon,
            before: 0,
        }
    }
}

/// Every card with its key; no two have the same one.
pub fn keyed(cards: Vec<Card>, is_of_sermon: bool) -> Vec<(CardKey, Card)> {
    let mut seen = HashMap::<CardKey, usize>::new();
    let with_key = |card: Card| {
        let mut key = CardKey::of(&card.slide, is_of_sermon);
        let count = seen.entry(key.clone()).or_default();
        key.before = *count;
        *count += 1;
        (key, card)
    };
    cards.into_iter().map(with_key).collect()
}

/// The chapter before the ready passage, the passage, the chapter after it. A
/// whole chapter that is ready is all there is; while the ready one is not
/// loaded the chapter stands alone.
pub fn deck(chapter: &[BibleSlide], ready: &[BibleSlide], aim: Option<Segment>) -> Vec<Card> {
    let plain = |slide: &BibleSlide| Card {
        slide: slide.clone(),
        ready: None,
    };
    let as_ready = ready.iter().enumerate().map(|(at, slide)| Card {
        slide: slide.clone(),
        ready: Some(at),
    });
    if ready.is_empty() {
        return chapter.iter().map(plain).collect();
    }
    let Some((start, end)) = aim.and_then(span) else {
        return as_ready.collect();
    };
    let verse = |slide: &&BibleSlide| verses_of(slide).map_or(0, |verses| verses.0);
    let before = chapter.iter().filter(|slide| verse(slide) < start);
    let after = chapter.iter().filter(|slide| verse(slide) > end);
    before
        .map(plain)
        .chain(as_ready)
        .chain(after.map(plain))
        .collect()
}

/// What a tap on a card of the chapter makes ready: its verse, and which slide
/// of it. None for a card without a verse.
pub fn aim_at(
    slide: &BibleSlide,
    chapter: &Chapter,
    from: &PreviewTarget,
) -> Option<(PreviewTarget, Vec<BibleSlide>, usize)> {
    let (verse, _) = verses_of(slide)?;
    let slides = chapter.verse(verse);
    let at = slides.iter().position(|one| one.id == slide.id)?;
    Some((verse_target(from, verse), slides, at))
}

/// One verse of the chapter `from` lies in.
pub fn verse_target(from: &PreviewTarget, verse: u16) -> PreviewTarget {
    let segment = Segment::verses(from.segment.chapter, verse, verse);
    PreviewTarget {
        label: segment_label(&from.book.name, &segment),
        book: from.book.clone(),
        segment,
    }
}

/// A piece of the chapter's bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub verse: u16,
    pub is_ready: bool,
    pub is_live: bool,
}

/// The verses of the chapter `aim` lies in, `count` of them. Ready are those of
/// the slide that comes next; before it is read, those that are asked for.
/// `live` is what is on the wall, in whatever translation.
pub fn pieces(
    aim: &PreviewTarget,
    ready: Option<&BibleSlide>,
    count: u16,
    live: Option<&BibleReference>,
) -> Vec<Piece> {
    let ready = ready.and_then(verses_of).or_else(|| span(aim.segment));
    let live = live.filter(|live| {
        live.chapter == aim.segment.chapter && live.book_code.as_deref() == Some(&aim.book.code)
    });
    let piece = |verse| Piece {
        verse,
        is_ready: ready.is_some_and(|(first, last)| (first..=last).contains(&verse)),
        is_live: live.is_some_and(|live| (live.verse_start..=live.verse_end).contains(&verse)),
    };
    (1..=count).map(piece).collect()
}

/// Slides of a prepared presentation between two empty ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topic {
    /// What its first slide says: the preacher's own text, or a reference.
    pub name: String,
    pub slides: Vec<TopicSlide>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicSlide {
    pub id: BibleSlideId,
    /// Counted from 1, with the empty ones, as on its card.
    pub number: usize,
    pub name: String,
    /// The preacher's own text, no verse.
    pub is_own: bool,
}

/// The map of a prepared presentation.
pub fn topics(slides: &[BibleSlide]) -> Vec<Topic> {
    let mut topics = Vec::<Topic>::new();
    let mut is_parted = true;
    for (at, slide) in slides.iter().enumerate() {
        if slide.is_empty() {
            is_parted = true;
            continue;
        }
        let label = slide_verse_label(slide);
        let is_own = label.is_empty();
        let own = || slide.bible_main.split_whitespace();
        let name = if is_own {
            own().collect::<Vec<_>>().join(" ")
        } else {
            label
        };
        let piece = TopicSlide {
            id: slide.id,
            number: at + 1,
            name: name.clone(),
            is_own,
        };
        match topics.last_mut().filter(|_| !is_parted) {
            Some(topic) => topic.slides.push(piece),
            None => topics.push(Topic {
                name,
                slides: vec![piece],
            }),
        }
        is_parted = false;
    }
    topics
}

/// The first and the last verse; None for a whole chapter.
fn span(segment: Segment) -> Option<(u16, u16)> {
    let start = segment.verse_start?;
    Some((start, segment.verse_end.unwrap_or(start).max(start)))
}

fn verses_of(slide: &BibleSlide) -> Option<(u16, u16)> {
    slide.metadata.as_ref()?.bible.as_ref()?.verse_span()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_ids;
    use presenter_core::bible::resolver::BookRef;
    use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef, SlideMetadata};

    /// A slide with the verses `start..=end`; `id` names it.
    fn slide(id: &str, start: u16, end: u16) -> BibleSlide {
        let bible = BibleSlideMetadata {
            translation_code: "slk-seb".to_string(),
            secondary_translation_code: None,
            book: "Žalm".to_string(),
            book_code: Some("PSA".to_string()),
            book_number: Some(19),
            chapter: 121,
            verses: vec![BibleSlideVerseRef::new(start, end)],
            main_reference_label: None,
            translation_reference_label: None,
        };
        BibleSlide {
            id: test_ids::slide(id),
            order: 0,
            bible_main: id.to_string(),
            bible_translation: String::new(),
            metadata: Some(SlideMetadata::new().with_bible(bible)),
            bible_main_reference: String::new(),
            bible_translation_reference: String::new(),
        }
    }

    /// Four verses; the third one is over the limit and has two slides.
    fn psalm() -> Chapter {
        Chapter {
            key: "psalm".to_string(),
            slides: vec![
                slide("1", 1, 1),
                slide("2", 2, 2),
                slide("3a", 3, 3),
                slide("3b", 3, 3),
                slide("4", 4, 4),
            ],
            is_short: false,
        }
    }

    fn aim(segment: Segment) -> PreviewTarget {
        PreviewTarget {
            book: BookRef {
                code: "PSA".to_string(),
                number: 19,
                name: "Žalm".to_string(),
            },
            label: segment_label("Žalm", &segment),
            segment,
        }
    }

    /// The names of the cards, the ready ones with their number.
    fn shown(cards: &[Card]) -> Vec<String> {
        let name = |card: &Card| match card.ready {
            Some(at) => format!("{}={at}", card.slide.bible_main),
            None => card.slide.bible_main.clone(),
        };
        cards.iter().map(name).collect()
    }

    #[test]
    fn the_ready_passage_stands_in_its_chapter() {
        let chapter = psalm().slides;
        let range = Segment::verses(121, 2, 3);
        let ready = [slide("2-3", 2, 3)];
        assert_eq!(
            shown(&deck(&chapter, &ready, Some(range))),
            ["1", "2-3=0", "4"]
        );
        let ready = psalm().verse(3);
        let third = Segment::verses(121, 3, 3);
        assert_eq!(
            shown(&deck(&chapter, &ready, Some(third))),
            ["1", "2", "3a=0", "3b=1", "4"]
        );
    }

    /// A slide of the preacher's own text, or an empty one.
    fn own(text: &str) -> BibleSlide {
        BibleSlide {
            metadata: None,
            bible_main: text.to_string(),
            ..slide(text, 1, 1)
        }
    }

    #[test]
    fn empty_slides_part_a_presentation_into_topics() {
        let slides = [
            own(""),
            own("Kde je\npomoc"),
            slide("a", 1, 1),
            own(""),
            own(" "),
            slide("b", 2, 3),
        ];
        let said: Vec<_> = topics(&slides)
            .into_iter()
            .map(|topic| {
                let pieces = topic.slides.iter().map(|one| (one.number, one.is_own));
                (topic.name, pieces.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            said,
            [
                ("Kde je pomoc".to_string(), vec![(2, true), (3, false)]),
                ("Žalm 121:2-3".to_string(), vec![(6, false)]),
            ]
        );
    }

    #[test]
    fn a_presentation_of_empty_slides_has_no_topics() {
        assert_eq!(topics(&[own(""), own("")]), []);
        assert_eq!(topics(&[]), []);
    }

    #[test]
    fn a_chapter_that_is_not_read_leaves_the_ready_passage() {
        let ready = [slide("2", 2, 2)];
        let verse = Segment::verses(121, 2, 2);
        assert_eq!(shown(&deck(&[], &ready, Some(verse))), ["2=0"]);
        assert_eq!(shown(&deck(&[], &[], Some(verse))), Vec::<String>::new());
    }

    #[test]
    fn a_passage_that_is_loading_leaves_the_chapter() {
        let verse = Segment::verses(121, 2, 2);
        assert_eq!(
            shown(&deck(&psalm().slides, &[], Some(verse))),
            ["1", "2", "3a", "3b", "4"]
        );
    }

    #[test]
    fn a_verse_read_again_keeps_its_card() {
        let keys = |slides: &[BibleSlide], is_of_sermon| -> Vec<CardKey> {
            let cards = deck(slides, &[], None);
            let keyed = keyed(cards, is_of_sermon);
            keyed.into_iter().map(|(key, _)| key).collect()
        };
        let again = BibleSlide {
            id: test_ids::slide("read again"),
            ..slide("2", 2, 2)
        };
        let one = keys(&[slide("2", 2, 2)], false);
        assert_eq!(keys(&[again], false), one);
        // The same text in a sermon is a slide that is written elsewhere.
        assert_ne!(keys(&[slide("2", 2, 2)], true), one);
        // An empty slide stands in a sermon more than once.
        let sermon = keys(&[own(""), slide("2", 2, 2), own("")], true);
        assert_ne!(sermon[0], sermon[2]);
    }

    #[test]
    fn a_whole_chapter_and_a_prepared_sermon_stand_alone() {
        let ready = [slide("1-2", 1, 2), slide("3-4", 3, 4)];
        for aim in [Some(Segment::whole(121)), None] {
            assert_eq!(
                shown(&deck(&psalm().slides, &ready, aim)),
                ["1-2=0", "3-4=1"]
            );
        }
    }

    #[test]
    fn a_tap_makes_the_verse_of_the_card_ready_at_that_slide() {
        let chapter = psalm();
        let from = aim(Segment::verses(121, 1, 2));
        let (target, slides, at) = aim_at(&chapter.slides[3], &chapter, &from).expect("a verse");
        assert_eq!(target.label, "Žalm 121:3");
        assert_eq!(target.segment, Segment::verses(121, 3, 3));
        let names: Vec<_> = slides.iter().map(|one| one.bible_main.as_str()).collect();
        assert_eq!((names, at), (vec!["3a", "3b"], 1));

        let stranger = slide("9", 9, 9);
        assert_eq!(aim_at(&stranger, &chapter, &from), None);
    }

    #[test]
    fn the_bar_marks_the_ready_verses_and_those_on_the_wall() {
        let on_wall = |book: &str, chapter| {
            BibleReference::new_with_code("Psalms", book, 19, chapter, 1, 2).expect("a reference")
        };
        let mark = |piece: Piece| {
            let ready = if piece.is_ready { "r" } else { "" };
            let live = if piece.is_live { "L" } else { "" };
            format!("{}{ready}{live}", piece.verse)
        };
        let marks = |pieces: Vec<Piece>| -> Vec<String> { pieces.into_iter().map(mark).collect() };
        let verses = aim(Segment::verses(121, 2, 3));
        assert_eq!(
            marks(pieces(&verses, None, 4, Some(&on_wall("PSA", 121)))),
            ["1L", "2rL", "3r", "4"]
        );
        for other in [on_wall("PSA", 120), on_wall("PRO", 121)] {
            let bar = pieces(&verses, None, 4, Some(&other));
            assert_eq!(marks(bar), ["1", "2r", "3r", "4"]);
        }
        let whole = aim(Segment::whole(121));
        assert_eq!(marks(pieces(&whole, None, 4, None)), ["1", "2", "3", "4"]);
        let next = slide("next", 3, 4);
        let bar = pieces(&whole, Some(&next), 4, None);
        assert_eq!(marks(bar), ["1", "2", "3r", "4r"]);
    }

    #[test]
    fn the_chapter_of_a_passage_is_asked_for_verse_by_verse() {
        let passage = PassageAsk {
            main_translation: "slk-seb".to_string(),
            chapter: 121,
            verse_start: 3,
            verse_end: Some(4),
            character_limit: Some(200),
            query: Some("ž 121 3-4".to_string()),
            ..Default::default()
        };
        let asked = chapter_ask(passage.clone());
        assert_eq!((asked.verse_start, asked.verse_end), (1, None));
        assert!(asked.verse_by_verse);
        // Only what the operator typed is a lookup in the journal.
        assert_eq!(asked.query, None);
        assert_eq!(asked.character_limit, Some(200));

        let key = |segment, second| chapter_key(&aim(segment), "slk-seb", second, Some(200));
        let verse = key(Segment::verses(121, 3, 3), None);
        assert_eq!(verse, key(Segment::whole(121), None));
        assert_ne!(verse, key(Segment::whole(122), None));
        assert_ne!(verse, key(Segment::whole(121), Some("eng-kjv")));
    }
}
