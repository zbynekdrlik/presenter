//! The texts corrected in Úprava on Verše. They go to the wall in the place of
//! the Bible's own and are kept nowhere else. They are found by the text they
//! correct: the same verse read again is another slide with another id.
//! They are of one chapter and end when a verse of another one is shown.

use std::collections::HashMap;

use presenter_api::bible::prepared::SlideText;

/// A chapter: the code of its book and its number.
pub type ChapterAt = (String, u16);

#[derive(Debug, Default)]
pub struct Corrections {
    chapter: Option<ChapterAt>,
    /// By the text as it was loaded.
    texts: HashMap<SlideText, SlideText>,
}

impl Corrections {
    /// What stands in the slide that was loaded as `loaded`.
    pub fn of(&self, loaded: &SlideText) -> Option<&SlideText> {
        self.texts.get(loaded)
    }

    /// `now` stands in it from now on.
    pub fn write(&mut self, chapter: ChapterAt, loaded: &SlideText, now: SlideText) {
        self.end_elsewhere(&chapter);
        if now == *loaded {
            self.texts.remove(loaded);
        } else {
            self.chapter = Some(chapter);
            self.texts.insert(loaded.clone(), now);
        }
    }

    /// A verse of `chapter` went to the wall.
    pub fn end_elsewhere(&mut self, chapter: &ChapterAt) {
        if self.chapter.as_ref().is_some_and(|ours| ours != chapter) {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(main: &str) -> SlideText {
        SlideText {
            bible_main: main.to_owned(),
            ..SlideText::default()
        }
    }

    fn john(chapter: u16) -> ChapterAt {
        ("JHN".to_owned(), chapter)
    }

    #[test]
    fn a_correction_is_found_by_the_text_it_corrects() {
        let mut all = Corrections::default();
        all.write(john(3), &text("a"), text("a, opravené"));
        assert_eq!(all.of(&text("a")), Some(&text("a, opravené")));
        assert_eq!(all.of(&text("b")), None);
        all.write(john(3), &text("a"), text("a"));
        assert_eq!(all.of(&text("a")), None, "written back as it was");
    }

    #[test]
    fn corrections_end_with_a_verse_of_another_chapter() {
        let mut all = Corrections::default();
        all.write(john(3), &text("a"), text("a, opravené"));
        all.end_elsewhere(&john(3));
        assert!(all.of(&text("a")).is_some());
        all.end_elsewhere(&john(4));
        assert_eq!(all.of(&text("a")), None);
        all.write(john(3), &text("a"), text("a, opravené"));
        all.write(john(4), &text("b"), text("b, opravené"));
        assert_eq!(all.of(&text("a")), None, "one chapter at a time");
        assert!(all.of(&text("b")).is_some());
    }
}
