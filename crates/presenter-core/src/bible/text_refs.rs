//! Bible references inside a running text (#1100): `Joz 9:3, 9`, `1 Krn 6:60`,
//! `2Sam 2:12–16`, `Joz 10:1–12, 10:28`. The study reader makes them tappable.
//!
//! Only a reference with a colon counts, and only behind a name the resolver
//! knows, so a year, a time or a scale never becomes a link.

/// One reference: where it stands in the text (byte offsets) and what it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRef {
    pub start: usize,
    pub end: usize,
    /// Where the numbers start, behind the book's name; `start` for a
    /// reference without a name of its own (the `9` of `Joz 9:3, 9`).
    pub numbers: usize,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    pub verse_end: Option<u16>,
}

/// Every reference in `text`, in reading order.
#[must_use]
pub fn text_refs(_text: &str) -> Vec<TextRef> {
    Vec::new()
}

#[cfg(test)]
#[path = "text_refs_tests.rs"]
mod tests;
