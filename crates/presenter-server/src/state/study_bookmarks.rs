//! The study page's bookmarks (#915, the owner's option 2 of 2026-11-08;
//! reshaped by #951 into "where did I stop": newest first, the verse's text in
//! the list, no rename; by #1110 into collections of verses: a passage of
//! several verses, a text the reader may rewrite): a list per
//! reader, kept on the server so the phone and the PC show the same one. The reader is the Cloudflare Access e-mail (`None` = the shared list of
//! the LAN). That e-mail picks WHICH list a request reads and writes — a
//! convenience scope for one preacher's devices, not a protection of the
//! rows (`access_identity.rs`). Every rule lives here; the repository only stores and orders.
//! Lookups and `study.last` never touch a bookmark: only these writes do.

use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::running_text::{with_verse, Side};

use crate::bible_remote::structure_source;
use presenter_core::bible::sermon::{translation_short_code, MAX_ITEM_VERSES};
use presenter_persistence::{BookmarkPlace, DeletedStudyBookmark, StudyBookmarkRecord};

use super::AppState;

/// The longest name, in characters.
pub(crate) const MAX_NAME_CHARS: usize = 80;
/// The most bookmarks one list keeps — one FOLDER since #952 (each folder,
/// the default one too, holds up to this many).
pub(crate) const MAX_BOOKMARKS: usize = 100;
/// The longest text a reader may write for one place, in characters: far over
/// the longest passage, a bound for a broken client only.
pub(crate) const MAX_TEXT_CHARS: usize = 20_000;

pub(crate) const LOG_TARGET: &str = "presenter::bible::bookmark";

/// A bookmark request the server refuses with 422 and this Slovak message (no
/// name, a name too long, a full list, a place the translation does not have).
/// Decided here, so its own type (repository-error-pattern rule);
/// `router/bible/bookmarks.rs` maps it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub(crate) struct BookmarkRefusal(pub(crate) String);

/// A place as a request names it: one verse, or a passage up to `verse_end`,
/// with the reader's own text of it (Späť brings a rewritten one back).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaceRequest {
    pub(crate) translation: String,
    pub(crate) book_code: String,
    pub(crate) chapter: u16,
    pub(crate) verse: u16,
    pub(crate) verse_end: Option<u16>,
    pub(crate) edited: Option<String>,
}

/// A stored bookmark as the API shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StudyBookmark {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) translation: String,
    pub(crate) book_code: String,
    pub(crate) book: String,
    pub(crate) chapter: u16,
    pub(crate) verse: u16,
    /// The last verse; `verse` itself for one.
    pub(crate) verse_end: u16,
    pub(crate) updated_at: String,
    /// The Bible's text of the whole place (#1110), only in a read.
    pub(crate) text: Option<String>,
    /// The translation that text is from (an NLT place borrows another's).
    pub(crate) text_translation: Option<String>,
    /// The nearest verses there before and after the place: it grows by them.
    pub(crate) verse_before: Option<u16>,
    pub(crate) verse_after: Option<u16>,
    /// The text as the reader rewrote it; `None` = the Bible's.
    pub(crate) edited: Option<String>,
}

impl TryFrom<StudyBookmarkRecord> for StudyBookmark {
    type Error = anyhow::Error;

    /// A stored place that is no `u16` is a damaged row: an error, never verse 0.
    fn try_from(row: StudyBookmarkRecord) -> anyhow::Result<Self> {
        let place = |value: i64, what: &str| {
            u16::try_from(value)
                .map_err(|_| anyhow::anyhow!("bookmark {}: stored {what} {value}", row.id))
        };
        Ok(Self {
            id: row.id,
            chapter: place(row.chapter, "chapter")?,
            verse: place(row.verse, "verse")?,
            verse_end: place(row.verse_end.unwrap_or(row.verse), "last verse")?,
            verse_before: row
                .verse_before
                .map(|verse| place(verse, "verse before"))
                .transpose()?,
            verse_after: row
                .verse_after
                .map(|verse| place(verse, "verse after"))
                .transpose()?,
            name: row.name,
            translation: row.translation_code,
            book_code: row.book_code,
            book: row.book_name,
            updated_at: row.updated_at,
            text: row.text,
            text_translation: row.text_translation,
            edited: row.edited_text,
        })
    }
}

/// The reader's text as it is stored: Unix line ends; a blank one is `None`
/// (the Bible's text again).
pub(crate) fn check_text(text: Option<&str>) -> Result<Option<String>, BookmarkRefusal> {
    let Some(text) = text else {
        return Ok(None);
    };
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(BookmarkRefusal(format!(
            "Text môže mať najviac {MAX_TEXT_CHARS} znakov"
        )));
    }
    let text = text.replace("\r\n", "\n");
    Ok((!text.trim().is_empty()).then_some(text))
}

/// `Hebrejom 11:4` or `Hebrejom 11:4–6`: a bookmark's name is its place.
fn place_name(book: &str, chapter: u16, (verse, verse_end): (u16, u16)) -> String {
    if verse_end > verse {
        format!("{book} {chapter}:{verse}\u{2013}{verse_end}")
    } else {
        format!("{book} {chapter}:{verse}")
    }
}

/// The trimmed name, or the refusal.
pub(crate) fn check_name(name: &str) -> Result<String, BookmarkRefusal> {
    let name = name.trim();
    if name.is_empty() {
        return Err(BookmarkRefusal("Záložka potrebuje názov".to_string()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(BookmarkRefusal(format!(
            "Názov záložky môže mať najviac {MAX_NAME_CHARS} znakov"
        )));
    }
    Ok(name.to_string())
}

impl AppState {
    /// The list of one folder (#952: `folder` `None` = "Kde som skončil").
    pub(crate) async fn list_study_bookmarks(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
    ) -> anyhow::Result<Vec<StudyBookmark>> {
        let fallback = self.bookmark_fallback().await?;
        let rows = self
            .repository
            .list_study_bookmarks(owner, folder, fallback.as_deref())
            .await?;
        rows.into_iter().map(StudyBookmark::try_from).collect()
    }

    /// Where a place takes its text when its own translation has none: the main
    /// one; the remote NLT has no text in the database, so it borrows its
    /// structure source's (the KJV).
    async fn bookmark_fallback(&self) -> anyhow::Result<Option<String>> {
        let main = self.get_bible_preferences().await?.main_translation;
        Ok(main.as_deref().map(structure_source).map(str::to_string))
    }

    /// The reader's own text of a place (#1110); `None` or a blank one = the
    /// Bible's again.
    pub(crate) async fn set_study_bookmark_text(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        id: i64,
        text: Option<&str>,
    ) -> anyhow::Result<()> {
        let text = check_text(text)?;
        self.repository
            .set_study_bookmark_text(owner, folder, id, text.as_deref())
            .await?;
        tracing::info!(
            target: LOG_TARGET,
            op = "text",
            id,
            owner = ?owner.unwrap_or("-"),
            folder = ?folder,
            chars = text.map_or(0, |text| text.chars().count()),
            "study bookmark write"
        );
        Ok(())
    }

    /// The nearest verse on a side joins a place (#1110), and its text joins
    /// the reader's own one as STORED: a page may show an older text than the
    /// one another device wrote. Answers the place with its new text.
    pub(crate) async fn extend_study_bookmark(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        id: i64,
        side: Side,
    ) -> anyhow::Result<StudyBookmark> {
        let fallback = self.bookmark_fallback().await?;
        let held = StudyBookmark::try_from(
            self.repository
                .study_bookmark(owner, folder, id, fallback.as_deref())
                .await?,
        )?;
        let verses = (held.verse, held.verse_end);
        let added = match held.text_translation.as_deref() {
            Some(translation) => {
                let chapter = (held.book_code.as_str(), held.chapter);
                self.repository
                    .neighbour_verse(translation, chapter, verses, side)
                    .await?
            }
            None => None,
        }
        .ok_or_else(|| BookmarkRefusal("Ďalší verš v kapitole nie je".to_string()))?;
        let grown = (
            held.verse.min(added.verse_start),
            held.verse_end.max(added.verse_end),
        );
        // The bookmark's own translation must have the place too, or a deleted
        // one could not come back (a borrowed text may have a longer chapter).
        self.bookmark_place(&PlaceRequest {
            translation: held.translation.clone(),
            book_code: held.book_code.clone(),
            chapter: held.chapter,
            verse: grown.0,
            verse_end: Some(grown.1),
            edited: None,
        })
        .await?;
        // A stored row that reaches into the place has its text there already.
        let inside = added.verse_start <= held.verse_end && added.verse_end >= held.verse;
        let edited = held.edited.map(|text| {
            if inside {
                text
            } else {
                with_verse(&text, verses, side, (added.verse_start, &added.text))
            }
        });
        let edited = check_text(edited.as_deref())?;
        let name = place_name(&held.book, held.chapter, grown);
        self.repository
            .set_study_bookmark_verses(owner, folder, id, &name, grown, edited.as_deref())
            .await?;
        let row = self
            .repository
            .study_bookmark(owner, folder, id, fallback.as_deref())
            .await?;
        log_write("extend", owner, &row);
        row.try_into()
    }

    /// A new bookmark on TOP of the list, or at `index` (top-first; Späť after
    /// a delete puts it back where it stood).
    pub(crate) async fn create_study_bookmark(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        name: &str,
        place: &PlaceRequest,
        index: Option<usize>,
    ) -> anyhow::Result<StudyBookmark> {
        let name = check_name(name)?;
        let place = self.bookmark_place(place).await?;
        if self.repository.count_study_bookmarks(owner, folder).await? >= MAX_BOOKMARKS {
            return Err(BookmarkRefusal(format!(
                "Záložiek môže byť najviac {MAX_BOOKMARKS} — niektorú zmaž"
            ))
            .into());
        }
        let row = self
            .repository
            .insert_study_bookmark(owner, folder, &name, &place, index)
            .await?;
        log_write("create", owner, &row);
        row.try_into()
    }

    /// Deletes bookmarks at once (the page's bin sends one); answers
    /// each with its index in the list as it was, ascending, for Späť.
    pub(crate) async fn delete_study_bookmarks(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        ids: &[i64],
    ) -> anyhow::Result<Vec<(StudyBookmark, usize)>> {
        if ids.is_empty() {
            return Err(BookmarkRefusal("Nie je čo zmazať".to_string()).into());
        }
        let deleted = self
            .repository
            .delete_study_bookmarks(owner, folder, ids)
            .await?;
        deleted
            .into_iter()
            .map(|DeletedStudyBookmark { row, index }| {
                log_write("delete", owner, &row);
                Ok((row.try_into()?, index))
            })
            .collect()
    }

    /// A place this translation really has, with its own name of the book. The
    /// NLT is checked against its structure (the KJV's), so no request is made.
    async fn bookmark_place(&self, place: &PlaceRequest) -> anyhow::Result<BookmarkPlace> {
        // An end before the start is the one verse.
        let verse_end = place.verse_end.unwrap_or(place.verse).max(place.verse);
        check_length((place.verse, verse_end))?;
        let translation = self
            .list_bible_translations()
            .await?
            .into_iter()
            .find(|candidate| {
                candidate
                    .code
                    .eq_ignore_ascii_case(place.translation.trim())
            })
            .ok_or_else(|| {
                BookmarkRefusal(format!(
                    "Preklad {} nie je nainštalovaný",
                    place.translation
                ))
            })?;
        let canon = canonical_book_by_code(&place.book_code)
            .ok_or_else(|| BookmarkRefusal(format!("Neznáma kniha {}", place.book_code)))?;
        let book: Vec<_> = self
            .bible_book_chapter_summaries(&translation.code)
            .await?
            .into_iter()
            .filter(|summary| summary.book_code.as_deref() == Some(canon.code))
            .collect();
        // The refusal names the book as this translation does, when it has it.
        let book_name = book
            .first()
            .map_or_else(|| canon.code.to_string(), |summary| summary.book.clone());
        let chapter = book
            .into_iter()
            .find(|summary| summary.chapter == place.chapter);
        match chapter {
            Some(summary) if place.verse >= 1 && verse_end <= summary.verse_count => {
                Ok(BookmarkPlace {
                    translation_code: translation.code,
                    book_code: canon.code.to_string(),
                    book_name: summary.book,
                    chapter: place.chapter,
                    verse: place.verse,
                    verse_end,
                    edited_text: check_text(place.edited.as_deref())?,
                })
            }
            _ => Err(BookmarkRefusal(format!(
                "{} v preklade {} nie je",
                place_name(&book_name, place.chapter, (place.verse, verse_end)),
                translation_short_code(&translation.code)
            ))
            .into()),
        }
    }
}

/// A passage holds no more verses than a sermon's one.
fn check_length((verse, verse_end): (u16, u16)) -> Result<(), BookmarkRefusal> {
    if verse_end.saturating_sub(verse) >= MAX_ITEM_VERSES {
        return Err(BookmarkRefusal(format!(
            "Jedna záložka môže mať najviac {MAX_ITEM_VERSES} veršov"
        )));
    }
    Ok(())
}

/// One INFO line per write. The owner and the name are client input: quoted.
fn log_write(op: &str, owner: Option<&str>, row: &StudyBookmarkRecord) {
    tracing::info!(
        target: LOG_TARGET,
        op,
        id = row.id,
        owner = ?owner.unwrap_or("-"),
        folder = ?row.folder_id,
        name = ?row.name,
        place = %format!(
            "{} {} {}:{}-{}",
            row.translation_code,
            row.book_code,
            row.chapter,
            row.verse,
            row.verse_end.unwrap_or(row.verse)
        ),
        "study bookmark write"
    );
}

#[cfg(test)]
mod tests;
