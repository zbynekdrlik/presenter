//! #1111: a sermon item is edited as one running text.
//! `bible_sermon_items.edited_text` = the text as the preacher rewrote it
//! (NULL = nothing written since). The word marks an older item holds
//! (`edits_json`) stay as they are: they are read as text and leave with the
//! item's next write.
//!
//! Incremental and idempotent (a `pragma_table_info` guard: SQLite refuses to
//! add a column twice).
use sea_orm::{ConnectionTrait, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        let row = db
            .query_one(Statement::from_string(
                db.get_database_backend(),
                "SELECT COUNT(*) AS cnt FROM pragma_table_info('bible_sermon_items') \
                 WHERE name = 'edited_text'"
                    .to_string(),
            ))
            .await?;
        let there = match row {
            Some(row) => row.try_get::<i32>("", "cnt")? > 0,
            None => false,
        };
        if !there {
            db.execute_unprepared(
                r#"ALTER TABLE "bible_sermon_items" ADD COLUMN "edited_text" text NULL"#,
            )
            .await?;
        }
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The column stays: SQLite before 3.35 has no DROP COLUMN, and the
        // older code never reads it.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{Database, DbBackend};

    #[tokio::test]
    async fn a_stored_item_keeps_its_marks_and_a_rerun_is_a_no_op() {
        let db = Database::connect("sqlite::memory:").await.expect("connect");
        db.execute_unprepared("PRAGMA foreign_keys = OFF")
            .await
            .expect("no parents here");
        let manager = SchemaManager::new(&db);
        crate::m20261014_000003_bible_sermons::Migration
            .up(&manager)
            .await
            .expect("the table");
        db.execute_unprepared(
            r#"INSERT INTO bible_sermon_items (id, presentation_id, item_order, translation_code,
               book_code, book_number, book_name, chapter, verse_start, verse_end, source_json,
               edits_json, slide_count, created_at, updated_at)
               VALUES ('i', 'p', 0, 'slk-seb', 'HEB', 58, 'Hebrejom', 11, 1, 1, '[]',
               '{"1":{"deleted":[1]}}', 1, 't', 't')"#,
        )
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
                "SELECT edits_json, edited_text FROM bible_sermon_items".to_string(),
            ))
            .await
            .expect("query")
            .expect("the row survived");
        assert_eq!(
            row.try_get_by::<String, _>("edits_json").expect("marks"),
            r#"{"1":{"deleted":[1]}}"#
        );
        assert_eq!(
            row.try_get_by::<Option<String>, _>("edited_text")
                .expect("text"),
            None
        );
    }
}
