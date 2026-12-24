//! The Bible's text of saved places (#1110): every verse of a bookmark's
//! passage from its own translation, else from the fallback one, in one query
//! for the whole list.

use std::collections::HashMap;

use anyhow::Context;
use presenter_core::bible::running_text::{passage_text, Side};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use tracing::instrument;

use super::super::Repository;
use super::study_bookmarks::StudyBookmarkRecord;

/// One stored passage of a bookmark's place. `verse_before` and
/// `verse_after` = the nearest verses the translation has beside the place.
#[derive(Debug, FromQueryResult)]
struct PlaceLine {
    id: i64,
    translation_code: String,
    verse_start: i64,
    content: String,
    verse_before: Option<i64>,
    verse_after: Option<i64>,
}

/// A verse next to a passage: the verses its stored row covers, and their text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeighbourVerse {
    pub verse_start: u16,
    pub verse_end: u16,
    pub text: String,
}

/// Fill `text`, `text_translation` and the verses around of `rows`. A place neither
/// translation has keeps `None`. Served by `idx_bible_passages_place`.
pub(super) async fn add_texts(
    db: &impl ConnectionTrait,
    rows: &mut [StudyBookmarkRecord],
    fallback: Option<&str>,
) -> anyhow::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let marks = vec!["?"; rows.len()].join(", ");
    let sql = format!(
        "SELECT b.id AS id, p.translation_code AS translation_code, \
         p.verse_start AS verse_start, p.content AS content, \
         (SELECT MAX(MIN(l.verse_end, b.verse - 1)) FROM bible_passages l \
          WHERE l.translation_code = p.translation_code AND l.book_code = p.book_code \
          AND l.chapter = p.chapter AND l.verse_start < b.verse) AS verse_before, \
         (SELECT MIN(MAX(l.verse_start, COALESCE(b.verse_end, b.verse) + 1)) \
          FROM bible_passages l \
          WHERE l.translation_code = p.translation_code AND l.book_code = p.book_code \
          AND l.chapter = p.chapter \
          AND l.verse_end > COALESCE(b.verse_end, b.verse)) AS verse_after \
         FROM study_bookmarks b JOIN bible_passages p \
         ON p.translation_code IN (b.translation_code, ?) AND p.book_code = b.book_code \
         AND p.chapter = b.chapter AND p.verse_start <= COALESCE(b.verse_end, b.verse) \
         AND p.verse_end >= b.verse \
         WHERE b.id IN ({marks}) ORDER BY b.id, p.verse_start"
    );
    let mut values: Vec<Value> = vec![fallback.map(str::to_string).into()];
    values.extend(rows.iter().map(|row| Value::from(row.id)));
    let lines = PlaceLine::find_by_statement(Statement::from_sql_and_values(
        db.get_database_backend(),
        sql,
        values,
    ))
    .all(db)
    .await
    .context("bookmark: texts")?;
    let mut by_id: HashMap<i64, Vec<PlaceLine>> = HashMap::new();
    for line in lines {
        by_id.entry(line.id).or_default().push(line);
    }
    for row in rows {
        if let Some(lines) = by_id.remove(&row.id) {
            fill(row, lines)?;
        }
    }
    Ok(())
}

/// The row's own translation where it has the place, else the fallback's lines.
fn fill(row: &mut StudyBookmarkRecord, mut lines: Vec<PlaceLine>) -> anyhow::Result<()> {
    if lines
        .iter()
        .any(|line| line.translation_code == row.translation_code)
    {
        lines.retain(|line| line.translation_code == row.translation_code);
    }
    let Some(first) = lines.first() else {
        return Ok(());
    };
    row.verse_before = first.verse_before;
    row.verse_after = first.verse_after;
    row.text_translation = Some(first.translation_code.clone());
    let from = u16::try_from(row.verse).context("bookmark: verse")?;
    let to = u16::try_from(row.verse_end.unwrap_or(row.verse)).context("bookmark: verse end")?;
    let lines = lines
        .into_iter()
        .map(|line| {
            let start = u16::try_from(line.verse_start).context("bookmark: passage verse")?;
            Ok((start.max(from), line.content))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    row.text = Some(passage_text((from, to), &lines));
    Ok(())
}

impl Repository {
    /// The stored verse next to the passage `verses` on one side: the nearest
    /// one the translation has, for a translation leaves some verses out. A row
    /// that keeps several verses as one may start inside the passage. `None` at
    /// the chapter's end.
    #[instrument(skip_all)]
    pub async fn neighbour_verse(
        &self,
        translation: &str,
        (book_code, chapter): (&str, u16),
        verses: (u16, u16),
        side: Side,
    ) -> anyhow::Result<Option<NeighbourVerse>> {
        #[derive(FromQueryResult)]
        struct Row {
            verse_start: i64,
            verse_end: i64,
            content: String,
        }
        let (edge, nearest) = match side {
            Side::Before => (verses.0, "verse_start < ? ORDER BY verse_start DESC"),
            Side::After => (verses.1, "verse_end > ? ORDER BY verse_start"),
        };
        let row = Row::find_by_statement(Statement::from_sql_and_values(
            self.db.get_database_backend(),
            format!(
                "SELECT verse_start, verse_end, content FROM bible_passages \
                 WHERE translation_code = ? AND book_code = ? AND chapter = ? \
                 AND {nearest} LIMIT 1"
            ),
            [
                translation.into(),
                book_code.into(),
                i64::from(chapter).into(),
                i64::from(edge).into(),
            ],
        ))
        .one(&self.db)
        .await
        .context("bookmark: neighbour verse")?;
        row.map(|row| {
            Ok(NeighbourVerse {
                verse_start: u16::try_from(row.verse_start).context("bookmark: verse start")?,
                verse_end: u16::try_from(row.verse_end).context("bookmark: verse end")?,
                text: row.content,
            })
        })
        .transpose()
    }
}
