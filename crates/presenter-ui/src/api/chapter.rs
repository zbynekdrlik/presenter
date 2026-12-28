//! One chapter of the Bible with its headings, as the study page and the
//! interpreter's reader show it.

use presenter_api::study::reading::{Chapter, ChapterAsk, ReadChapter};

use super::call::call;
use super::ApiError;

/// A chapter with no verses = this translation does not have it. A failure
/// carries the server's message ("NLT nedostupné…").
pub async fn load_chapter(
    translation: &str,
    book_code: &str,
    chapter: u16,
) -> Result<Chapter, ApiError> {
    let ask = ChapterAsk {
        translation: translation.to_string(),
        book_code: book_code.to_string(),
        chapter,
    };
    call(ReadChapter, (), ask).await
}
