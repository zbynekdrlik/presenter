//! The slide being built: verse after verse, as long as they fit.

use presenter_core::bible::verse_text::VERSE_SEPARATOR;

#[derive(Default)]
pub(super) struct SlideDraft {
    pub(super) main: String,
    pub(super) translation: String,
    pub(super) verses: Vec<(u16, u16)>,
    /// Which part of a split verse it is (#1026).
    pub(super) part: Option<usize>,
}

impl SlideDraft {
    pub(super) fn is_empty(&self) -> bool {
        self.main.is_empty()
    }

    /// Whether adding this verse would push the main OR the translation text
    /// over `limit` characters (#828: whichever translation is longer decides).
    pub(super) fn would_exceed(
        &self,
        main_line: &str,
        translation_line: Option<&str>,
        limit: usize,
    ) -> bool {
        joined_chars(&self.main, main_line) > limit
            || translation_line.is_some_and(|line| joined_chars(&self.translation, line) > limit)
    }

    pub(super) fn push(
        &mut self,
        main_line: &str,
        translation_line: Option<&str>,
        verse: (u16, u16),
    ) {
        push_line(&mut self.main, main_line);
        if let Some(line) = translation_line {
            push_line(&mut self.translation, line);
        }
        self.verses.push(verse);
    }
}

/// Characters (never bytes: a Slovak diacritic is one) of `text` once `line`
/// is appended after the verse separator (one space, #1039).
fn joined_chars(text: &str, line: &str) -> usize {
    text.chars().count() + usize::from(!text.is_empty()) + line.chars().count()
}

/// Append the verse `line` to `text`: #1039 ROZHODNUTÉ (owner 6.12.2026),
/// the verses of one slide continue in the same text separated by ONE space,
/// never a newline.
fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push_str(VERSE_SEPARATOR);
    }
    text.push_str(line);
}
