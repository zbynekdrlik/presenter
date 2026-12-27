//! A sermon changed from Presenter's slide editor (#1150): the slide is
//! changed in the sermon's TEXT (`SermonSlides`), so the sermon's own editor
//! goes on from it. The slide's reference and second language are computed.

use presenter_core::bible::sermon::{Block, Document, SermonSlides, MAX_ITEM_VERSES};
use presenter_core::{
    BiblePresentation, BiblePresentationId, BiblePresentationSlide, BibleSlideId,
};
use presenter_persistence::RepositoryError;

use super::super::AppState;
use super::commit::SermonChange;
use super::passage::VerseRange;
use super::{SermonOp, SermonOrigin};

const SLIDE_NOT_FOUND: &str = "slide not found in presentation";
const SLIDES_MADE_AGAIN: &str = "Slajdy kázne sa medzitým zmenili — otvor ju znova";

/// The sermon's slides by the places its text gives them.
struct Held {
    slides: SermonSlides,
    ids: Vec<BibleSlideId>,
}

impl Held {
    fn index(&self, slide: BibleSlideId) -> anyhow::Result<usize> {
        self.ids
            .iter()
            .position(|id| *id == slide)
            .ok_or_else(|| RepositoryError::NotFound(SLIDE_NOT_FOUND).into())
    }
}

impl AppState {
    pub(super) async fn sermon_presentation(
        &self,
        id: BiblePresentationId,
    ) -> anyhow::Result<BiblePresentation> {
        Ok(self
            .repository
            .fetch_bible_presentation(id)
            .await?
            .ok_or(RepositoryError::NotFound("bible presentation not found"))?)
    }

    /// Write `main` on one slide and answer it: the slide, or the one that is
    /// in its place now.
    pub(crate) async fn write_sermon_slide(
        &self,
        id: BiblePresentationId,
        slide: BibleSlideId,
        main: &str,
        origin: &SermonOrigin,
    ) -> anyhow::Result<BiblePresentationSlide> {
        let mut index = 0;
        let change = |held: &mut Held| {
            index = held.index(slide)?;
            held.slides.write(index, main);
            Ok(())
        };
        let slides = self
            .change_sermon_slides(id, SermonOp::WriteSlide, origin, change)
            .await?
            .slides;
        let same = slides.iter().find(|one| one.id == slide);
        let written = same.or_else(|| slides.get(index)).cloned();
        Ok(written.ok_or(RepositoryError::NotFound(SLIDE_NOT_FOUND))?)
    }

    pub(crate) async fn delete_sermon_slide(
        &self,
        id: BiblePresentationId,
        slide: BibleSlideId,
        origin: &SermonOrigin,
    ) -> anyhow::Result<BiblePresentation> {
        let change = |held: &mut Held| {
            let index = held.index(slide)?;
            held.slides.remove(index);
            Ok(())
        };
        self.change_sermon_slides(id, SermonOp::DeleteSlide, origin, change)
            .await
    }

    /// The slides in the order of `order`; those it does not name follow.
    pub(crate) async fn reorder_sermon_slides(
        &self,
        id: BiblePresentationId,
        order: &[BibleSlideId],
        origin: &SermonOrigin,
    ) -> anyhow::Result<BiblePresentation> {
        let change = |held: &mut Held| {
            let order: Vec<usize> = order
                .iter()
                .filter_map(|slide| held.index(*slide).ok())
                .collect();
            held.slides.order(&order);
            Ok(())
        };
        self.change_sermon_slides(id, SermonOp::Reorder, origin, change)
            .await
    }

    /// `slides` after the slide `after` (None = at the end): verses as the
    /// Bible's own text of their place, words without a verse as the
    /// preacher's own, no words as an empty slide. 422 (`SermonRefusal`) for
    /// verses a sermon cannot hold (the NLT, verses the translation lacks).
    pub(crate) async fn add_to_sermon(
        &self,
        id: BiblePresentationId,
        after: Option<BibleSlideId>,
        slides: &[BiblePresentationSlide],
        origin: &SermonOrigin,
    ) -> anyhow::Result<BiblePresentation> {
        let mut added = Document::default();
        for part in parts(slides) {
            added.append(match part {
                Part::Own(block) => Document {
                    places: Vec::new(),
                    blocks: vec![block],
                },
                Part::Verses(range) => {
                    let (place, verses) = self.sermon_passage(&range).await?;
                    Document::of_passage(&place, &verses)
                }
            });
        }
        let change = |held: &mut Held| {
            let after = after.map(|slide| held.index(slide)).transpose()?;
            held.slides.insert(after, added);
            Ok(())
        };
        self.change_sermon_slides(id, SermonOp::Add, origin, change)
            .await
    }

    /// One change of the slides, made in the text and committed, one at a time:
    /// two made at once are both kept. A change that changes nothing writes
    /// nothing.
    async fn change_sermon_slides(
        &self,
        id: BiblePresentationId,
        op: SermonOp,
        origin: &SermonOrigin,
        change: impl FnOnce(&mut Held) -> anyhow::Result<()>,
    ) -> anyhow::Result<BiblePresentation> {
        let _one_at_a_time = self.bible.sermon_slides_write.lock().await;
        let mut sermon = self.load_sermon(id).await?;
        let stored = self.sermon_presentation(id).await?;
        let reading = self.read_sermon_text(&sermon).await?;
        let texts: Vec<&str> = stored
            .slides
            .iter()
            .map(|slide| slide.main.value())
            .collect();
        let Some(slides) = SermonSlides::new(reading.document.clone(), &reading.shown, &texts)
        else {
            // Made by older rules of the text: make them again, change then.
            self.regenerate_current(id, origin).await?;
            return Err(RepositoryError::Conflict(SLIDES_MADE_AGAIN).into());
        };
        let ids = stored.slides.iter().map(|slide| slide.id).collect();
        let mut held = Held { slides, ids };
        change(&mut held)?;
        let text = held.slides.text();
        if Document::read(&text) == reading.document {
            return Ok(stored);
        }
        sermon.text = text;
        self.commit_sermon(SermonChange {
            op,
            origin,
            expected_revision: sermon.revision,
            sermon,
        })
        .await?;
        self.sermon_presentation(id).await
    }
}

/// What a slide sent from the console adds to a sermon.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Own(Block),
    Verses(VerseRange),
}

/// The parts of `slides` in order; the verses of slides that follow each
/// other in one place are one part (a passage the console split over several
/// slides), at most `MAX_ITEM_VERSES` of them.
fn parts(slides: &[BiblePresentationSlide]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for slide in slides {
        let place = slide.metadata.as_ref().and_then(|meta| {
            let (book, translation) = (meta.book_code.as_deref()?.trim(), &meta.translation_code);
            let named = !book.is_empty() && !translation.trim().is_empty();
            (named && !meta.verses.is_empty()).then_some((meta, book, translation.trim()))
        });
        let Some((meta, book_code, translation)) = place else {
            let text = slide.main.value();
            parts.push(Part::Own(if text.trim().is_empty() {
                Block::Empty
            } else {
                Block::Own(text.to_string())
            }));
            continue;
        };
        for verse in &meta.verses {
            let next = VerseRange {
                translation: translation.to_string(),
                book_code: book_code.to_string(),
                chapter: meta.chapter,
                verse_start: verse.start,
                verse_end: verse.end,
            };
            match parts.last_mut() {
                Some(Part::Verses(last)) if continues(last, &next) => {
                    last.verse_end = last.verse_end.max(next.verse_end);
                }
                _ => parts.push(Part::Verses(next)),
            }
        }
    }
    parts
}

/// `next` extends `last` into one passage: same place, starting inside `last`
/// or at its very next verse — the parts of a split verse (#1026: 16a, 16b)
/// carry the same verse, so a range `last` already covers adds nothing — and
/// the merged passage stays within `MAX_ITEM_VERSES`.
fn continues(last: &VerseRange, next: &VerseRange) -> bool {
    last.translation.eq_ignore_ascii_case(&next.translation)
        && last.book_code.eq_ignore_ascii_case(&next.book_code)
        && last.chapter == next.chapter
        && next.verse_end >= next.verse_start
        && next.verse_start >= last.verse_start
        && next.verse_start <= last.verse_end.saturating_add(1)
        && next.verse_end.max(last.verse_end) - last.verse_start < MAX_ITEM_VERSES
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef};
    use presenter_core::SlideText;

    fn slide(translation: &str, chapter: u16, verses: &[(u16, u16)]) -> BiblePresentationSlide {
        BiblePresentationSlide {
            id: BibleSlideId::new(),
            order: 0,
            main: SlideText::from_stored_unchecked("x"),
            main_reference: String::new(),
            secondary: SlideText::from_stored_unchecked(""),
            secondary_reference: String::new(),
            metadata: Some(BibleSlideMetadata {
                translation_code: translation.to_string(),
                secondary_translation_code: None,
                book: "Hebrejom".to_string(),
                book_code: Some("HEB".to_string()),
                book_number: Some(58),
                chapter,
                verses: verses
                    .iter()
                    .map(|(s, e)| BibleSlideVerseRef::new(*s, *e))
                    .collect(),
                main_reference_label: None,
                translation_reference_label: None,
            }),
        }
    }

    fn without_verses(text: &str) -> BiblePresentationSlide {
        BiblePresentationSlide {
            main: SlideText::from_stored_unchecked(text),
            metadata: None,
            ..slide("slk-seb", 11, &[])
        }
    }

    /// `slk-seb 11:1-3`, or the words of an own part.
    fn read(slides: &[BiblePresentationSlide]) -> Vec<String> {
        let parts = parts(slides).into_iter().map(|part| match part {
            Part::Verses(r) => format!(
                "{} {}:{}-{}",
                r.translation, r.chapter, r.verse_start, r.verse_end
            ),
            Part::Own(Block::Own(text)) => text,
            Part::Own(_) => "(empty)".to_string(),
        });
        parts.collect()
    }

    #[test]
    fn adjacent_verses_of_one_place_are_one_passage() {
        let slides = [
            slide("slk-seb", 11, &[(1, 2)]),
            slide("slk-seb", 11, &[(3, 3)]),
        ];
        assert_eq!(read(&slides), ["slk-seb 11:1-3"]);
    }

    #[test]
    fn a_gap_another_chapter_or_translation_starts_a_new_passage() {
        let slides = [
            slide("slk-seb", 11, &[(1, 1)]),
            slide("slk-seb", 11, &[(3, 3)]),
            slide("slk-seb", 12, &[(4, 4)]),
            slide("eng-kjv", 12, &[(5, 5)]),
        ];
        assert_eq!(
            read(&slides),
            [
                "slk-seb 11:1-1",
                "slk-seb 11:3-3",
                "slk-seb 12:4-4",
                "eng-kjv 12:5-5"
            ]
        );
    }

    /// #1026: the parts of a split verse (16a, 16b) carry the same verse; they
    /// are one verse of the sermon, never the verse twice.
    #[test]
    fn the_parts_of_a_split_verse_are_one_verse() {
        let slides = [
            slide("slk-seb", 11, &[(15, 15)]),
            slide("slk-seb", 11, &[(16, 16)]),
            slide("slk-seb", 11, &[(16, 16)]),
            slide("slk-seb", 11, &[(17, 17)]),
        ];
        assert_eq!(read(&slides), ["slk-seb 11:15-17"]);
        let covered = [
            slide("slk-seb", 11, &[(1, 5)]),
            slide("slk-seb", 11, &[(3, 4)]),
            slide("slk-seb", 11, &[(4, 7)]),
        ];
        assert_eq!(read(&covered), ["slk-seb 11:1-7"]);
    }

    #[test]
    fn a_merge_never_passes_sixty_verses() {
        let slides = [
            slide("slk-seb", 119, &[(1, 59)]),
            slide("slk-seb", 119, &[(60, 60)]),
            slide("slk-seb", 119, &[(61, 61)]),
        ];
        assert_eq!(read(&slides), ["slk-seb 119:1-60", "slk-seb 119:61-61"]);
    }

    #[test]
    fn an_empty_slide_and_own_words_part_the_verses() {
        let slides = [
            slide("slk-seb", 11, &[(1, 1)]),
            without_verses(" "),
            slide("slk-seb", 11, &[(2, 2)]),
            without_verses("Tri veci"),
        ];
        assert_eq!(
            read(&slides),
            ["slk-seb 11:1-1", "(empty)", "slk-seb 11:2-2", "Tri veci"]
        );
        let mut no_book = slide("slk-seb", 11, &[(1, 1)]);
        no_book.metadata.as_mut().expect("meta").book_code = None;
        assert_eq!(read(&[no_book]), ["x"]);
    }
}
