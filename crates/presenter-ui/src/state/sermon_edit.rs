//! One sermon item as the editor holds it (#1111), pure and host-tested. The
//! text itself always comes from the core's `render_item`, so the phone and the
//! server's slides never disagree.

use presenter_core::bible::sermon::{
    item_label, render_item, source_range, source_text, SourceVerse,
};

use crate::state::study_bookmarks::own_text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    Saved,
    Saving,
    Error,
}

impl SaveState {
    pub fn key(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Saving => "saving",
            Self::Error => "error",
        }
    }
}

/// One item: the Bible's text and the preacher's own one (`None` = not
/// rewritten).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDraft {
    pub source: Vec<SourceVerse>,
    pub edited: Option<String>,
}

impl ItemDraft {
    pub fn new(source: Vec<SourceVerse>, edited: Option<String>) -> Self {
        Self { source, edited }
    }

    /// What the preacher sees: his own text, else the Bible's.
    pub fn shown(&self) -> String {
        self.edited
            .clone()
            .unwrap_or_else(|| source_text(&self.source))
    }

    pub fn verses(&self) -> (u16, u16) {
        source_range(&self.source)
    }

    /// `Hebrejom 11:1a (SEB)`, computed like the server's.
    pub fn label(&self, book: &str, chapter: u16, translation: &str) -> String {
        let rendered = render_item(&self.source, self.edited.as_deref());
        item_label(book, chapter, &rendered.suffix, translation)
    }

    /// Nothing left to show: the item gives no slide.
    pub fn is_empty(&self) -> bool {
        render_item(&self.source, self.edited.as_deref()).is_empty()
    }

    /// The preacher typed: true when his text changed.
    pub fn type_text(&mut self, typed: &str) -> bool {
        self.set(own_text(typed, Some(&source_text(&self.source))))
    }

    /// His text, or `None` = the Bible's again. True when it changed.
    pub fn set(&mut self, text: Option<String>) -> bool {
        let changed = self.edited != text;
        self.edited = text;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> ItemDraft {
        let verse = |verse: u16, text: &str| SourceVerse {
            verse,
            text: text.to_string(),
        };
        ItemDraft::new(vec![verse(1, "jeden dva tri"), verse(2, "štyri päť")], None)
    }

    #[test]
    fn an_untouched_item_shows_the_bibles_text_by_verses() {
        let item = draft();
        assert_eq!(item.shown(), "1 jeden dva tri\n2 štyri päť");
        assert_eq!(item.verses(), (1, 2));
        assert_eq!(
            item.label("Hebrejom", 11, "slk-seb"),
            "Hebrejom 11:1-2 (SEB)"
        );
    }

    #[test]
    fn typing_keeps_the_text_and_gives_the_truthful_label() {
        let mut item = draft();
        assert!(item.type_text("1 jeden dva tri\n2 štyri"));
        assert_eq!(item.shown(), "1 jeden dva tri\n2 štyri");
        assert_eq!(
            item.label("Hebrejom", 11, "slk-seb"),
            "Hebrejom 11:1-2a (SEB)"
        );
        assert!(!item.type_text("1 jeden dva tri\n2 štyri"), "nothing new");
    }

    #[test]
    fn the_bibles_text_typed_again_is_no_edit() {
        let mut item = draft();
        item.type_text("1 iné");
        assert!(item.type_text("1 jeden dva tri\n2 štyri päť"));
        assert_eq!(item.edited, None);
    }

    #[test]
    fn a_text_with_no_words_gives_no_slide() {
        let mut item = draft();
        assert!(!item.is_empty());
        item.set(Some(String::new()));
        assert!(item.is_empty(), "every word struck before #1111");
    }
}
