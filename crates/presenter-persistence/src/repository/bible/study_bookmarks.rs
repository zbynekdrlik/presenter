//! The study page's bookmarks (#915, reshaped by #951): plain rows of
//! `study_bookmarks`, one list per owner (`owner_email`, NULL = the shared list
//! of the LAN). Every rule (a name, a real place, the limit) is checked by the
//! caller; this layer only keeps the order and answers an unknown id — or
//! another owner's — with `NotFound` (404), so one list never reveals another's
//! rows.
//!
//! **The order is shown NEWEST FIRST (#951) without touching a stored row:** the
//! stored `position` keeps its #915 meaning (ascending = older, so the rows
//! already on SNV, 0..n oldest to newest, show newest first as they are), and
//! every list and index this layer speaks is TOP-FIRST: `list` reads
//! `position DESC`, an index 0 is the top, `renumber` writes `len - 1 - i`.
//!
//! **A list = an owner AND a folder (#952):** `folder` `None` is the default
//! folder "Kde som skončil" (`folder_id IS NULL`, every bookmark stored before
//! #952), `Some(id)` one of the owner's own folders (`study_bookmark_folders`).
//! A folder of another owner, or none at all, is `NotFound` (404) before any
//! row is read or written.

use std::collections::HashSet;

use anyhow::Context;
use chrono::Utc;
use sea_orm::{
    ConnectionTrait, DatabaseTransaction, FromQueryResult, Statement, TransactionTrait, Value,
};
use tracing::instrument;

use super::super::util::RepositoryError;
use super::super::Repository;
use super::study_bookmark_folders::ensure_folder;
use super::study_bookmark_texts::add_texts;

/// The refusal of an id that is not in the caller's list.
pub const BOOKMARK_NOT_FOUND: &str = "Záložka neexistuje";

/// A place in a translation, as a bookmark keeps it: the verses `verse` to
/// `verse_end` (the same for one verse), with the reader's own text of them
/// (`None` = the Bible's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkPlace {
    pub translation_code: String,
    pub book_code: String,
    pub book_name: String,
    pub chapter: u16,
    pub verse: u16,
    pub verse_end: u16,
    pub edited_text: Option<String>,
}

/// One stored bookmark. `position` orders the owner's list (ascending = older).
/// `text`, `text_translation` and the verses around are read with the Bible's text
/// (`study_bookmark_texts.rs`), else `None`.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct StudyBookmarkRecord {
    pub id: i64,
    pub owner_email: Option<String>,
    /// The folder (#952); `None` = the default folder.
    pub folder_id: Option<i64>,
    pub name: String,
    pub translation_code: String,
    pub book_code: String,
    pub book_name: String,
    pub chapter: i64,
    pub verse: i64,
    /// The last verse of a passage; `None` = the one `verse` (#1110).
    pub verse_end: Option<i64>,
    /// The reader's own text of the place; `None` = the Bible's (#1110).
    pub edited_text: Option<String>,
    pub position: i64,
    pub created_at: String,
    pub updated_at: String,
    /// The Bible's text of the whole place, and the translation it is from.
    pub text: Option<String>,
    pub text_translation: Option<String>,
    /// The nearest verses that translation has before and after the place.
    pub verse_before: Option<i64>,
    pub verse_after: Option<i64>,
}

/// A deleted bookmark and its index in the list as it was (top-first): Späť
/// puts it back there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedStudyBookmark {
    pub row: StudyBookmarkRecord,
    pub index: usize,
}

const COLUMNS: &str =
    "id, owner_email, folder_id, name, translation_code, book_code, book_name, chapter, \
     verse, verse_end, edited_text, position, created_at, updated_at, NULL AS text, \
     NULL AS text_translation, NULL AS verse_before, NULL AS verse_after";

pub(super) fn owner_value(owner: Option<&str>) -> Value {
    owner.map(str::to_string).into()
}

pub(super) fn folder_value(folder: Option<i64>) -> Value {
    folder.into()
}

impl Repository {
    /// The owner's list, newest first, each row with the Bible's text of its
    /// place: the bookmark's own translation, else `fallback_translation` (the
    /// main one; the remote NLT has no text here).
    #[instrument(skip_all)]
    pub async fn list_study_bookmarks(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        fallback_translation: Option<&str>,
    ) -> anyhow::Result<Vec<StudyBookmarkRecord>> {
        ensure_folder(&self.db, owner, folder).await?;
        let mut rows = StudyBookmarkRecord::find_by_statement(Statement::from_sql_and_values(
            self.db.get_database_backend(),
            format!(
                "SELECT {COLUMNS} FROM study_bookmarks \
                 WHERE owner_email IS ? AND folder_id IS ? ORDER BY position DESC, id DESC"
            ),
            [owner_value(owner), folder_value(folder)],
        ))
        .all(&self.db)
        .await
        .context("bookmark: list")?;
        add_texts(&self.db, &mut rows, fallback_translation).await?;
        Ok(rows)
    }

    /// One bookmark of the owner's folder with the Bible's text of its place.
    #[instrument(skip_all)]
    pub async fn study_bookmark(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        id: i64,
        fallback_translation: Option<&str>,
    ) -> anyhow::Result<StudyBookmarkRecord> {
        let mut rows = [find_in(&self.db, owner, folder, id).await?];
        add_texts(&self.db, &mut rows, fallback_translation).await?;
        let [row] = rows;
        Ok(row)
    }

    /// The reader's own text of a bookmark; `None` = the Bible's again.
    #[instrument(skip_all)]
    pub async fn set_study_bookmark_text(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        id: i64,
        text: Option<&str>,
    ) -> anyhow::Result<()> {
        let done = self
            .db
            .execute(Statement::from_sql_and_values(
                self.db.get_database_backend(),
                "UPDATE study_bookmarks SET edited_text = ?, updated_at = ? \
                 WHERE id = ? AND owner_email IS ? AND folder_id IS ?",
                [
                    text.map(str::to_string).into(),
                    Utc::now().to_rfc3339().into(),
                    id.into(),
                    owner_value(owner),
                    folder_value(folder),
                ],
            ))
            .await
            .context("bookmark: text")?;
        found(done.rows_affected())
    }

    /// Other verses for a bookmark (a passage made longer), with their name and
    /// the reader's text of them.
    #[instrument(skip_all)]
    pub async fn set_study_bookmark_verses(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        id: i64,
        name: &str,
        (verse, verse_end): (u16, u16),
        text: Option<&str>,
    ) -> anyhow::Result<()> {
        let done = self
            .db
            .execute(Statement::from_sql_and_values(
                self.db.get_database_backend(),
                "UPDATE study_bookmarks SET name = ?, verse = ?, verse_end = ?, \
                 edited_text = ?, updated_at = ? \
                 WHERE id = ? AND owner_email IS ? AND folder_id IS ?",
                [
                    name.into(),
                    i64::from(verse).into(),
                    end_value(verse, verse_end),
                    text.map(str::to_string).into(),
                    Utc::now().to_rfc3339().into(),
                    id.into(),
                    owner_value(owner),
                    folder_value(folder),
                ],
            ))
            .await
            .context("bookmark: verses")?;
        found(done.rows_affected())
    }

    /// How many bookmarks the owner's folder holds (the limit check).
    #[instrument(skip_all)]
    pub async fn count_study_bookmarks(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
    ) -> anyhow::Result<usize> {
        ensure_folder(&self.db, owner, folder).await?;
        Ok(ids_in(&self.db, owner, folder).await?.len())
    }

    /// A new bookmark at `index` of the owner's list (top-first; the TOP when
    /// `None`, the end when past it); the list is numbered again in the same
    /// transaction.
    #[instrument(skip_all)]
    pub async fn insert_study_bookmark(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        name: &str,
        place: &BookmarkPlace,
        index: Option<usize>,
    ) -> anyhow::Result<StudyBookmarkRecord> {
        let backend = self.db.get_database_backend();
        let txn = self.db.begin().await.context("bookmark: begin")?;
        // Inside the transaction: a folder deleted meanwhile takes no new row.
        ensure_folder(&txn, owner, folder).await?;
        let now = Utc::now().to_rfc3339();
        let inserted = txn
            .execute(Statement::from_sql_and_values(
                backend,
                "INSERT INTO study_bookmarks (owner_email, folder_id, name, translation_code, \
                 book_code, book_name, chapter, verse, verse_end, edited_text, position, \
                 created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, -1, ?, ?)",
                [
                    owner_value(owner),
                    folder_value(folder),
                    name.into(),
                    place.translation_code.clone().into(),
                    place.book_code.clone().into(),
                    place.book_name.clone().into(),
                    i64::from(place.chapter).into(),
                    i64::from(place.verse).into(),
                    end_value(place.verse, place.verse_end),
                    place.edited_text.clone().into(),
                    now.clone().into(),
                    now.into(),
                ],
            ))
            .await
            .context("bookmark: insert")?;
        let id = i64::try_from(inserted.last_insert_id()).context("bookmark: id")?;
        let mut ids: Vec<i64> = ids_in(&txn, owner, folder)
            .await?
            .into_iter()
            .filter(|row_id| *row_id != id)
            .collect();
        let at = index.unwrap_or(0).min(ids.len());
        ids.insert(at, id);
        renumber(&txn, &ids).await?;
        let row = find_in(&txn, owner, folder, id).await?;
        txn.commit().await.context("bookmark: commit")?;
        Ok(row)
    }

    /// Delete some of the owner's bookmarks in ONE transaction; answers each with
    /// its index in the list as it was (ascending), so Späť restores them in
    /// that order to their exact places. An id not in the list deletes nothing
    /// (`NotFound`, 404).
    #[instrument(skip_all)]
    pub async fn delete_study_bookmarks(
        &self,
        owner: Option<&str>,
        folder: Option<i64>,
        ids: &[i64],
    ) -> anyhow::Result<Vec<DeletedStudyBookmark>> {
        let backend = self.db.get_database_backend();
        let txn = self.db.begin().await.context("bookmark: begin")?;
        ensure_folder(&txn, owner, folder).await?;
        let held = ids_in(&txn, owner, folder).await?;
        let gone: HashSet<i64> = ids.iter().copied().collect();
        let mut deleted = Vec::with_capacity(gone.len());
        for (index, id) in held.iter().enumerate() {
            if gone.contains(id) {
                let row = find_in(&txn, owner, folder, *id).await?;
                deleted.push(DeletedStudyBookmark { row, index });
            }
        }
        if deleted.len() != gone.len() {
            return Err(RepositoryError::NotFound(BOOKMARK_NOT_FOUND).into());
        }
        for item in &deleted {
            txn.execute(Statement::from_sql_and_values(
                backend,
                "DELETE FROM study_bookmarks WHERE id = ?",
                [item.row.id.into()],
            ))
            .await
            .context("bookmark: delete")?;
        }
        let kept: Vec<i64> = held.into_iter().filter(|id| !gone.contains(id)).collect();
        renumber(&txn, &kept).await?;
        txn.commit().await.context("bookmark: commit")?;
        Ok(deleted)
    }
}

/// One verse is stored without an end, as every bookmark before #1110.
fn end_value(verse: u16, verse_end: u16) -> Value {
    (verse_end > verse).then_some(i64::from(verse_end)).into()
}

/// A write that met no row is another list's bookmark or none at all.
fn found(rows: u64) -> anyhow::Result<()> {
    if rows == 0 {
        return Err(RepositoryError::NotFound(BOOKMARK_NOT_FOUND).into());
    }
    Ok(())
}

/// The ids of the owner's folder, top-first.
async fn ids_in(
    db: &impl ConnectionTrait,
    owner: Option<&str>,
    folder: Option<i64>,
) -> anyhow::Result<Vec<i64>> {
    #[derive(FromQueryResult)]
    struct IdRow {
        id: i64,
    }
    let rows = IdRow::find_by_statement(Statement::from_sql_and_values(
        db.get_database_backend(),
        "SELECT id FROM study_bookmarks WHERE owner_email IS ? AND folder_id IS ? \
         ORDER BY position DESC, id DESC",
        [owner_value(owner), folder_value(folder)],
    ))
    .all(db)
    .await
    .context("bookmark: ids")?;
    Ok(rows.into_iter().map(|row| row.id).collect())
}

async fn find_in(
    db: &impl ConnectionTrait,
    owner: Option<&str>,
    folder: Option<i64>,
    id: i64,
) -> anyhow::Result<StudyBookmarkRecord> {
    let row = StudyBookmarkRecord::find_by_statement(Statement::from_sql_and_values(
        db.get_database_backend(),
        format!(
            "SELECT {COLUMNS} FROM study_bookmarks \
             WHERE id = ? AND owner_email IS ? AND folder_id IS ?"
        ),
        [id.into(), owner_value(owner), folder_value(folder)],
    ))
    .one(db)
    .await
    .context("bookmark: read")?;
    Ok(row.ok_or(RepositoryError::NotFound(BOOKMARK_NOT_FOUND))?)
}

/// Store a top-first order: the top gets the highest position.
async fn renumber(txn: &DatabaseTransaction, ids: &[i64]) -> anyhow::Result<()> {
    let backend = txn.get_database_backend();
    let len = ids.len();
    for (index, id) in ids.iter().enumerate() {
        let position = i64::try_from(len - 1 - index).context("bookmark: position")?;
        txn.execute(Statement::from_sql_and_values(
            backend,
            "UPDATE study_bookmarks SET position = ? WHERE id = ?",
            [position.into(), (*id).into()],
        ))
        .await
        .context("bookmark: order")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::bible::running_text::Side;
    use presenter_core::bible::BibleIngestionBatch;
    use presenter_core::{BiblePassage, BibleReference, BibleTranslation};

    fn place(book: &str, chapter: u16, verse: u16) -> BookmarkPlace {
        BookmarkPlace {
            translation_code: "slk-seb".to_string(),
            book_code: book.to_string(),
            book_name: "Hebrejom".to_string(),
            chapter,
            verse,
            verse_end: verse,
            edited_text: None,
        }
    }

    async fn repo() -> Repository {
        Repository::connect_in_memory().await.unwrap()
    }

    /// Hebrews 11:1-3 in `code`, verse 2+3 as ONE passage (a range).
    async fn seed(repo: &Repository, code: &str, word: &str) {
        let translation = BibleTranslation::new(code, code, "sk");
        let passages = [(1, 1), (2, 3)]
            .into_iter()
            .map(|(start, end)| {
                let reference =
                    BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, start, end).unwrap();
                BiblePassage::new(reference, translation.clone(), format!("{word} {start}"))
            })
            .collect();
        let batch = BibleIngestionBatch::new(translation, passages).unwrap();
        repo.replace_bible_translation_passages(&batch)
            .await
            .unwrap();
    }

    fn names(rows: &[StudyBookmarkRecord]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    async fn add(repo: &Repository, owner: Option<&str>, name: &str) -> i64 {
        repo.insert_study_bookmark(owner, None, name, &place("HEB", 11, 1), None)
            .await
            .unwrap()
            .id
    }

    #[tokio::test]
    async fn a_new_bookmark_goes_on_top_or_to_its_index() {
        let repo = repo().await;
        let owner = Some("preacher@example.org");
        add(&repo, owner, "Prvá").await;
        add(&repo, owner, "Druhá").await;
        assert_eq!(repo.count_study_bookmarks(owner, None).await.unwrap(), 2);
        assert_eq!(repo.count_study_bookmarks(None, None).await.unwrap(), 0);
        repo.insert_study_bookmark(owner, None, "Stred", &place("JHN", 3, 16), Some(1))
            .await
            .unwrap();
        repo.insert_study_bookmark(owner, None, "Ďaleko", &place("GEN", 1, 1), Some(99))
            .await
            .unwrap();
        let rows = repo.list_study_bookmarks(owner, None, None).await.unwrap();
        assert_eq!(names(&rows), vec!["Druhá", "Stred", "Prvá", "Ďaleko"]);
        // Stored ascending = older: the top holds the highest position.
        let positions: Vec<i64> = rows.iter().map(|row| row.position).collect();
        assert_eq!(positions, vec![3, 2, 1, 0]);
        assert_eq!(rows[1].book_code, "JHN");
        assert_eq!((rows[1].chapter, rows[1].verse), (3, 16));
        assert_eq!(rows[1].owner_email.as_deref(), owner);
    }

    #[tokio::test]
    async fn rows_stored_oldest_first_by_915_show_newest_first() {
        // SNV's rows: positions 0..n in the order they were added (#915).
        let repo = repo().await;
        for (position, name) in ["10:1", "10:26", "12:1"].into_iter().enumerate() {
            repo.db
                .execute(Statement::from_string(
                    repo.db.get_database_backend(),
                    format!(
                        "INSERT INTO study_bookmarks (owner_email, name, translation_code, \
                         book_code, book_name, chapter, verse, position, created_at, updated_at) \
                         VALUES (NULL, '{name}', 'slk-seb', '1SA', 'x', 1, 1, {position}, 't', 't')"
                    ),
                ))
                .await
                .unwrap();
        }
        let rows = repo.list_study_bookmarks(None, None, None).await.unwrap();
        assert_eq!(names(&rows), vec!["12:1", "10:26", "10:1"]);
        add(&repo, None, "nová").await;
        let rows = repo.list_study_bookmarks(None, None, None).await.unwrap();
        assert_eq!(names(&rows), vec!["nová", "12:1", "10:26", "10:1"]);
    }

    #[tokio::test]
    async fn the_list_carries_the_verse_text_of_its_translation_else_the_fallback() {
        let repo = repo().await;
        seed(&repo, "slk-seb", "seb").await;
        seed(&repo, "slk-roh", "roh").await;
        let at = |translation: &str, verse| BookmarkPlace {
            translation_code: translation.to_string(),
            ..place("HEB", 11, verse)
        };
        for (name, place) in [
            ("seb1", at("slk-seb", 1)),
            ("roh3", at("slk-roh", 3)),
            ("nlt2", at("eng-nlt", 2)),
            ("seb-none", at("slk-seb", 9)),
        ] {
            repo.insert_study_bookmark(None, None, name, &place, Some(99))
                .await
                .unwrap();
        }
        let text = |rows: &[StudyBookmarkRecord]| -> Vec<Option<String>> {
            rows.iter().map(|row| row.text.clone()).collect()
        };
        let rows = repo
            .list_study_bookmarks(None, None, Some("slk-seb"))
            .await
            .unwrap();
        assert_eq!(names(&rows), vec!["seb1", "roh3", "nlt2", "seb-none"]);
        // A verse inside a range passage (2-3) reads that passage.
        assert_eq!(
            text(&rows),
            vec![
                Some("seb 1".to_string()),
                Some("roh 2".to_string()),
                Some("seb 2".to_string()),
                None,
            ]
        );
        // No main translation: the NLT has no text.
        let rows = repo.list_study_bookmarks(None, None, None).await.unwrap();
        assert_eq!(rows[2].text, None);
    }

    #[tokio::test]
    async fn each_owner_sees_only_its_own_list_and_the_lan_has_one_of_its_own() {
        let repo = repo().await;
        let mine = Some("preacher@example.org");
        let kept = add(&repo, mine, "Moja").await;
        add(&repo, None, "Spoločná").await;
        assert_eq!(
            names(&repo.list_study_bookmarks(mine, None, None).await.unwrap()),
            vec!["Moja"]
        );
        assert_eq!(
            names(&repo.list_study_bookmarks(None, None, None).await.unwrap()),
            vec!["Spoločná"]
        );
        assert!(repo
            .list_study_bookmarks(Some("other@example.org"), None, None)
            .await
            .unwrap()
            .is_empty());
        // Another owner's id is not found.
        let err = repo
            .delete_study_bookmarks(Some("other@example.org"), None, &[kept])
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<RepositoryError>(),
            Some(RepositoryError::NotFound(BOOKMARK_NOT_FOUND))
        ));
        assert_eq!(
            names(&repo.list_study_bookmarks(mine, None, None).await.unwrap()),
            vec!["Moja"]
        );
    }

    #[tokio::test]
    async fn a_passage_reads_every_verse_and_keeps_the_readers_text() {
        let repo = repo().await;
        seed(&repo, "slk-seb", "seb").await;
        let whole = BookmarkPlace {
            verse_end: 3,
            ..place("HEB", 11, 1)
        };
        let id = repo
            .insert_study_bookmark(None, None, "x", &whole, None)
            .await
            .unwrap()
            .id;
        let read = || async { repo.study_bookmark(None, None, id, None).await.unwrap() };
        let row = read().await;
        // Verses 2-3 are one passage in this translation: one line.
        assert_eq!(row.text.as_deref(), Some("1 seb 1\n2 seb 2"));
        assert_eq!(row.text_translation.as_deref(), Some("slk-seb"));
        assert_eq!(
            (row.verse_end, row.verse_before, row.verse_after),
            (Some(3), None, None)
        );
        assert_eq!(row.edited_text, None);

        repo.set_study_bookmark_text(None, None, id, Some("1 moje"))
            .await
            .unwrap();
        assert_eq!(read().await.edited_text.as_deref(), Some("1 moje"));
        repo.set_study_bookmark_verses(None, None, id, "y", (1, 1), None)
            .await
            .unwrap();
        let row = read().await;
        assert_eq!((row.verse_end, row.edited_text), (None, None));
        assert_eq!(
            (row.name.as_str(), row.text.as_deref()),
            ("y", Some("seb 1"))
        );
    }

    #[tokio::test]
    async fn the_verses_around_are_the_nearest_the_translation_has() {
        let repo = repo().await;
        seed(&repo, "slk-seb", "seb").await;
        // Verse 1, then 2-3 kept as one passage; with verse 1 moved to 5 the
        // chapter has no verses 1 and 4.
        repo.db
            .execute_unprepared(
                "UPDATE bible_passages SET verse_start = 5, verse_end = 5 \
                 WHERE chapter = 11 AND verse_start = 1",
            )
            .await
            .unwrap();
        let id = repo
            .insert_study_bookmark(None, None, "x", &place("HEB", 11, 2), None)
            .await
            .unwrap()
            .id;
        let row = repo.study_bookmark(None, None, id, None).await.unwrap();
        // The stored row reaches on to verse 3.
        assert_eq!((row.verse_before, row.verse_after), (None, Some(3)));
        let next = |verses, side| repo.neighbour_verse("slk-seb", ("HEB", 11), verses, side);
        let found = next((2, 2), Side::After).await.unwrap().unwrap();
        assert_eq!((found.verse_start, found.verse_end), (2, 3));
        let found = next((2, 3), Side::After).await.unwrap().unwrap();
        assert_eq!((found.verse_start, found.verse_end), (5, 5));
        let found = next((5, 5), Side::Before).await.unwrap().unwrap();
        assert_eq!((found.verse_start, found.verse_end), (2, 3));
        assert_eq!(next((5, 5), Side::After).await.unwrap(), None);
        assert_eq!(next((2, 3), Side::Before).await.unwrap(), None);
    }

    #[tokio::test]
    async fn another_lists_bookmark_takes_no_text_and_no_verses() {
        let repo = repo().await;
        let id = add(&repo, Some("preacher@example.org"), "Moja").await;
        for err in [
            repo.set_study_bookmark_text(None, None, id, Some("x"))
                .await
                .unwrap_err(),
            repo.set_study_bookmark_verses(None, None, id, "x", (1, 2), None)
                .await
                .unwrap_err(),
            repo.study_bookmark(None, None, id, None).await.unwrap_err(),
        ] {
            assert!(matches!(
                err.downcast_ref::<RepositoryError>(),
                Some(RepositoryError::NotFound(BOOKMARK_NOT_FOUND))
            ));
        }
    }

    #[tokio::test]
    async fn a_delete_answers_the_old_indices_and_putting_them_back_restores_the_order() {
        let repo = repo().await;
        let mut ids = Vec::new();
        for name in ["E", "D", "C", "B", "A"] {
            ids.push(add(&repo, None, name).await);
        }
        // Shown: A B C D E. Delete A (top), C and E (bottom).
        let (a, c, e) = (ids[4], ids[2], ids[0]);
        let deleted = repo
            .delete_study_bookmarks(None, None, &[e, a, c])
            .await
            .unwrap();
        let answered: Vec<(&str, usize)> = deleted
            .iter()
            .map(|item| (item.row.name.as_str(), item.index))
            .collect();
        assert_eq!(answered, vec![("A", 0), ("C", 2), ("E", 4)]);
        assert_eq!(
            names(&repo.list_study_bookmarks(None, None, None).await.unwrap()),
            vec!["B", "D"]
        );
        for item in &deleted {
            repo.insert_study_bookmark(
                None,
                None,
                &item.row.name,
                &place("HEB", 11, 1),
                Some(item.index),
            )
            .await
            .unwrap();
        }
        assert_eq!(
            names(&repo.list_study_bookmarks(None, None, None).await.unwrap()),
            vec!["A", "B", "C", "D", "E"]
        );
    }

    #[tokio::test]
    async fn a_delete_with_an_unknown_id_deletes_nothing() {
        let repo = repo().await;
        let a = add(&repo, None, "A").await;
        let err = repo
            .delete_study_bookmarks(None, None, &[a, 999])
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<RepositoryError>(),
            Some(RepositoryError::NotFound(_))
        ));
        assert_eq!(
            names(&repo.list_study_bookmarks(None, None, None).await.unwrap()),
            vec!["A"]
        );
    }
}
