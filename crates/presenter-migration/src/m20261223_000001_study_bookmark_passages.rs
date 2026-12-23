//! #1110: a bookmark may hold several verses and a text of the reader's own.
//! `study_bookmarks.verse_end` = the last verse of a passage (NULL = the one
//! `verse`), `edited_text` = the text as the reader rewrote it (NULL = the
//! Bible's own). Every bookmark already stored keeps its meaning.
//!
//! Incremental and idempotent (a `pragma_table_info` guard per column: SQLite
//! refuses to add a column twice). The older migrations are never edited.
use sea_orm::{ConnectionTrait, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const COLUMNS: [(&str, &str); 2] = [("verse_end", "integer"), ("edited_text", "text")];

async fn has_column<C: ConnectionTrait>(db: &C, name: &str) -> Result<bool, DbErr> {
    let row = db
        .query_one(Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT COUNT(*) AS cnt FROM pragma_table_info('study_bookmarks') WHERE name = ?",
            [name.into()],
        ))
        .await?;
    Ok(match row {
        Some(row) => row.try_get::<i32>("", "cnt")? > 0,
        None => false,
    })
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        for (name, kind) in COLUMNS {
            if !has_column(db, name).await? {
                db.execute_unprepared(&format!(
                    r#"ALTER TABLE "study_bookmarks" ADD COLUMN "{name}" {kind} NULL"#
                ))
                .await?;
            }
        }
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The columns stay: SQLite before 3.35 has no DROP COLUMN, and the
        // older code never reads them.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{Database, DbBackend};

    #[tokio::test]
    async fn a_stored_bookmark_stays_one_verse_with_the_bibles_text_and_a_rerun_is_a_no_op() {
        let db = Database::connect("sqlite::memory:").await.expect("connect");
        let manager = SchemaManager::new(&db);
        crate::m20261108_000001_create_study_bookmarks::Migration
            .up(&manager)
            .await
            .expect("the table");
        db.execute(Statement::from_string(
            DbBackend::Sqlite,
            "INSERT INTO study_bookmarks (owner_email, name, translation_code, book_code, \
             book_name, chapter, verse, position, created_at, updated_at) \
             VALUES (NULL, 'Hebrejom 11:1', 'slk-seb', 'HEB', 'Hebrejom', 11, 1, 0, 't', 't')"
                .to_string(),
        ))
        .await
        .expect("seed");
        Migration.up(&manager).await.expect("up");
        Migration
            .up(&manager)
            .await
            .expect("a second up is a no-op");
        let row = db
            .query_one(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT name, verse, verse_end, edited_text FROM study_bookmarks".to_string(),
            ))
            .await
            .expect("query")
            .expect("the row survived");
        assert_eq!(
            row.try_get_by::<String, _>("name").expect("name"),
            "Hebrejom 11:1"
        );
        assert_eq!(row.try_get_by::<i64, _>("verse").expect("verse"), 1);
        assert_eq!(
            row.try_get_by::<Option<i64>, _>("verse_end").expect("end"),
            None
        );
        assert_eq!(
            row.try_get_by::<Option<String>, _>("edited_text")
                .expect("text"),
            None
        );
    }
}
