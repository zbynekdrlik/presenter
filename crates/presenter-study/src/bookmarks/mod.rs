//! The study page's bookmarks (#915, #951, #1110): collections of passages, the
//! newest first, each with the Bible's text and the reader's own one if they
//! rewrote it, in folders (`folders.rs`, #952). A list per reader, kept on the
//! server so the phone and the PC show the same one.
//!
//! The reader is the login's e-mail (`None` = the shared list of the LAN). It
//! picks WHICH list a request reads and writes, a convenience for one preacher's
//! devices, not a protection of the rows. Every rule lives here; the repository
//! only stores and orders. Reading a chapter never touches a bookmark.

mod folders;
#[cfg(test)]
mod tests;

use presenter_api::study::bookmarks::{
    Bookmark, BookmarkPlace, Bookmarks as Chosen, DeletedBookmark, Extend, NewBookmark, OwnText,
};
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::running_text::{own_text, with_verse};
use presenter_core::bible::sermon::{translation_short_code, MAX_ITEM_VERSES};
use presenter_kit::Refusal;
use presenter_persistence::{DeletedStudyBookmark, Repository, StudyBookmarkRecord};
use presenter_scripture::{structure_source, Scripture};


/// The longest name, in characters.
const MAX_NAME_CHARS: usize = 80;
/// The most bookmarks one list keeps — one FOLDER since #952 (each folder,
/// the default one too, holds up to this many).
const MAX_BOOKMARKS: usize = 100;
const LOG_TARGET: &str = "presenter::bible::bookmark";

pub struct Bookmarks {
    repository: Repository,
    scripture: Scripture,
}

/// A stored bookmark as the page reads it. A stored place that is no `u16` is a
/// damaged row: an error, never verse 0.
fn read_row(row: StudyBookmarkRecord) -> anyhow::Result<Bookmark> {
    let place = |value: i64, what: &str| {
        u16::try_from(value)
            .map_err(|_| anyhow::anyhow!("bookmark {}: stored {what} {value}", row.id))
    };
    let near = |value: Option<i64>, what: &str| value.map(|verse| place(verse, what)).transpose();
    Ok(Bookmark {
        id: row.id,
        chapter: place(row.chapter, "chapter")?,
        verse: place(row.verse, "verse")?,
        verse_end: place(row.verse_end.unwrap_or(row.verse), "last verse")?,
        verse_before: near(row.verse_before, "verse before")?,
        verse_after: near(row.verse_after, "verse after")?,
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

/// The text of [`own_text`], or its refusal.
fn check_text(text: Option<&str>) -> Result<Option<String>, Refusal> {
    own_text(text).map_err(|refusal| Refusal::unfit(refusal.to_string()))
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
fn check_name(name: &str) -> Result<String, Refusal> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Refusal::unfit("Záložka potrebuje názov"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Refusal::unfit(format!(
            "Názov záložky môže mať najviac {MAX_NAME_CHARS} znakov"
        )));
    }
    Ok(name.to_string())
}

impl Bookmarks {
    pub(crate) fn new(repository: Repository, scripture: Scripture) -> Self {
        Self {
            repository,
            scripture,
        }
    }

    /// The list of one folder (#952: `folder` `None` = "Kde som skončil").
    pub async fn list(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
    ) -> anyhow::Result<Vec<Bookmark>> {
        let fallback = self.fallback().await?;
        let rows = self
            .repository
            .list_study_bookmarks(owner, folder, fallback.as_deref())
            .await?;
        rows.into_iter().map(read_row).collect()
    }

    /// Where a place takes its text when its own translation has none: the main
    /// one; the remote NLT has no text in the database, so it borrows its
    /// structure source's (the KJV).
    async fn fallback(&self) -> anyhow::Result<Option<String>> {
        let main = self.scripture.preferences().await?.main_translation;
        Ok(main.as_deref().map(structure_source).map(str::to_string))
    }

    /// The reader's own text of a place (#1110); `None` or a blank one = the
    /// Bible's again.
    pub async fn rewrite(&self, owner: Option<&str>, ask: &OwnText) -> anyhow::Result<()> {
        let (id, folder) = (ask.id, ask.folder);
        let text = check_text(ask.text.as_deref())?;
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
    pub async fn extend(&self, owner: Option<&str>, ask: &Extend) -> anyhow::Result<Bookmark> {
        let &Extend { id, side, folder } = ask;
        let fallback = self.fallback().await?;
        let held = read_row(
            self.repository
                .study_bookmark(owner, folder, id, fallback.as_deref())
                .await?,
        )?;
        let verses = (held.verse, held.verse_end);
        let added = match held.text_translation.as_deref() {
            Some(translation) => {
                let chapter = (held.book_code.as_str(), held.chapter);
                self.scripture
                    .neighbour(translation, chapter, verses, side)
                    .await?
            }
            None => None,
        }
        .ok_or_else(|| Refusal::unfit("Ďalší verš v kapitole nie je"))?;
        let grown = (
            held.verse.min(added.verse_start),
            held.verse_end.max(added.verse_end),
        );
        // The bookmark's own translation must have the place too, or a deleted
        // one could not come back (a borrowed text may have a longer chapter).
        self.place(&BookmarkPlace {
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
        read_row(row)
    }

    /// A new bookmark on TOP of the list, or at `index` (top-first; Späť after
    /// a delete puts it back where it stood).
    pub async fn add(&self, owner: Option<&str>, ask: &NewBookmark) -> anyhow::Result<Bookmark> {
        let folder = ask.folder;
        let name = check_name(&ask.name)?;
        let place = self.place(&ask.place).await?;
        if self.repository.count_study_bookmarks(owner, folder).await? >= MAX_BOOKMARKS {
            return Err(Refusal::unfit(format!(
                "Záložiek môže byť najviac {MAX_BOOKMARKS} — niektorú zmaž"
            ))
            .into());
        }
        let row = self
            .repository
            .insert_study_bookmark(owner, folder, &name, &place, ask.index)
            .await?;
        log_write("create", owner, &row);
        read_row(row)
    }

    /// Deletes bookmarks at once (the page's bin sends one); answers
    /// each with its index in the list as it was, ascending, for Späť.
    pub async fn delete(
        &self,
        owner: Option<&str>,
        ask: &Chosen,
    ) -> anyhow::Result<Vec<DeletedBookmark>> {
        if ask.ids.is_empty() {
            return Err(Refusal::unfit("Nie je čo zmazať").into());
        }
        let deleted = self
            .repository
            .delete_study_bookmarks(owner, ask.folder, &ask.ids)
            .await?;
        deleted
            .into_iter()
            .map(|DeletedStudyBookmark { row, index }| {
                log_write("delete", owner, &row);
                Ok(DeletedBookmark {
                    bookmark: read_row(row)?,
                    index,
                })
            })
            .collect()
    }

    /// A place this translation really has, with its own name of the book. The
    /// NLT is checked against its structure (the KJV's), so no request is made.
    async fn place(
        &self,
        place: &BookmarkPlace,
    ) -> anyhow::Result<presenter_persistence::BookmarkPlace> {
        // An end before the start is the one verse.
        let verse_end = place.verse_end.unwrap_or(place.verse).max(place.verse);
        check_length((place.verse, verse_end))?;
        let translation = self
            .scripture
            .find_translation(&place.translation)
            .await?
            .ok_or_else(|| {
                Refusal::unfit(format!(
                    "Preklad {} nie je nainštalovaný",
                    place.translation
                ))
            })?;
        let canon = canonical_book_by_code(&place.book_code)
            .ok_or_else(|| Refusal::unfit(format!("Neznáma kniha {}", place.book_code)))?;
        let book: Vec<_> = self
            .scripture
            .chapters(&translation.code)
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
                Ok(presenter_persistence::BookmarkPlace {
                    translation_code: translation.code,
                    book_code: canon.code.to_string(),
                    book_name: summary.book,
                    chapter: place.chapter,
                    verse: place.verse,
                    verse_end,
                    edited_text: check_text(place.edited.as_deref())?,
                })
            }
            _ => Err(Refusal::unfit(format!(
                "{} v preklade {} nie je",
                place_name(&book_name, place.chapter, (place.verse, verse_end)),
                translation_short_code(&translation.code)
            ))
            .into()),
        }
    }
}

/// A passage holds no more verses than a sermon's one.
fn check_length((verse, verse_end): (u16, u16)) -> Result<(), Refusal> {
    if verse_end.saturating_sub(verse) >= MAX_ITEM_VERSES {
        return Err(Refusal::unfit(format!(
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
