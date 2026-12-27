//! The New Living Translation (#826). Every other translation is a file read
//! into the database; this one is copyrighted and the repository is public, so
//! it cannot be. Tyndale's own API (`api.nlt.to`) lets a non-commercial app
//! SHOW the text: a passage is fetched when it is loaded, kept in a bounded
//! cache in memory, never stored and never copied in bulk (the owner's decision
//! on #826).
//!
//! Its books, chapters and English book names are the KJV's, the same 66
//! books, so it has no rows in the database.

mod books;
mod cache;
mod client;
mod parse;
#[cfg(test)]
mod tests;

use std::time::Duration;

use presenter_core::bible::{BibleBookCanonical, BibleBookChapterSummary};
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};

pub(crate) use client::NltClient;
pub use client::NltConfig;
pub(crate) use parse::NltVerse;

/// Its lines in the log.
pub(crate) const LOG_TARGET: &str = "presenter::bible::nlt";

/// The NLT's code.
pub const NLT: &str = "eng-nlt";

/// The KJV: the NLT has its books and chapters, and the study's tables (the
/// words, the places, the cross-references) number like it.
pub const KJV: &str = "eng-kjv";

/// Read over the internet: its text is never stored, so it cannot be searched,
/// read aloud or be the text of a sermon.
pub fn is_remote(code: &str) -> bool {
    code.trim().eq_ignore_ascii_case(NLT)
}

/// Its short code (`NLT`, the end of the code) is the "(NLT)" that Tyndale
/// requires after every quotation.
pub(crate) fn translation() -> BibleTranslation {
    BibleTranslation::new(NLT, "New Living Translation", "en")
        .with_source("Tyndale NLT API (api.nlt.to), fetched on demand")
}

/// The installed translation that has the books and chapters of `code`: the
/// KJV for the NLT, else itself.
pub fn structure_source(code: &str) -> &str {
    if is_remote(code) {
        KJV
    } else {
        code
    }
}

/// Chapters where the NLT numbers MORE verses than eng-kjv, whose structure
/// it otherwise reuses: `(book code, chapter, NLT verse count)`. Checked live
/// on 2026-10-09 against eng-kjv (3 John 1 = 14 verses, Revelation 12 = 17).
const NLT_LONGER_CHAPTERS: [(&str, u16, u16); 2] = [("3JN", 1, 15), ("REV", 12, 18)];

/// The KJV's chapters with the NLT's longer ones, so a whole chapter of the NLT
/// reaches its last verse.
pub(crate) fn structure(
    mut summaries: Vec<BibleBookChapterSummary>,
) -> Vec<BibleBookChapterSummary> {
    for summary in &mut summaries {
        let Some(code) = summary.book_code.as_deref() else {
            continue;
        };
        let longer = NLT_LONGER_CHAPTERS.iter().find(|(book, chapter, _)| {
            book.eq_ignore_ascii_case(code) && *chapter == summary.chapter
        });
        if let Some((_, _, verses)) = longer {
            summary.verse_count = summary.verse_count.max(*verses);
        }
    }
    summaries
}

/// One passage per fetched verse; `book` is the KJV's name of it.
pub(crate) fn passages(
    verses: &[NltVerse],
    book: &str,
    canon: BibleBookCanonical,
) -> Vec<BiblePassage> {
    let translation = translation();
    verses
        .iter()
        .filter_map(|verse| {
            BibleReference::new_with_code(
                book,
                canon.code,
                canon.number,
                verse.chapter,
                verse.verse,
                verse.verse,
            )
            .ok()
            .map(|reference| BiblePassage::new(reference, translation.clone(), verse.text.clone()))
        })
        .collect()
}

/// The NLT cannot be read now. The message is for the operator: as the main
/// translation's error it is the answer (503 when the API could not be reached,
/// 502 when it answered unusably), as the second one's the main text loads and
/// this is its warning.
#[derive(Debug, thiserror::Error)]
pub enum RemoteBibleError {
    /// No answer within the request timeout.
    #[error("NLT nedostupné — API/internet: {reference} neodpovedalo do {timeout:?}")]
    Timeout {
        reference: String,
        timeout: Duration,
    },
    /// The request got no HTTP answer at all (DNS, refused connection, TLS).
    #[error("NLT nedostupné — API/internet: {reference}: {detail}")]
    Network { reference: String, detail: String },
    /// The API answered with a non-success HTTP status.
    #[error("NLT nedostupné — API/internet: {reference} vrátilo HTTP {status}")]
    Status { reference: String, status: u16 },
    /// The API answered 200, but the page held no verse at all.
    #[error("NLT nedostupné — API/internet: {reference} nevrátilo žiadny verš")]
    NoVerses { reference: String },
    /// The API was unreachable a moment ago; not asked again yet.
    #[error(
        "NLT nedostupné — API/internet: {reference}: posledný pokus zlyhal, \
         ďalší o {retry_secs} s"
    )]
    Backoff { reference: String, retry_secs: u64 },
}

impl RemoteBibleError {
    /// `true` when the API could not be reached (→ 503); `false` when it
    /// answered with something unusable (→ 502).
    pub fn is_unreachable(&self) -> bool {
        matches!(
            self,
            Self::Timeout { .. } | Self::Network { .. } | Self::Backoff { .. }
        )
    }
}
