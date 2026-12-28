//! #1142 (owner 28.12.2026): the pieces a sermon was made of before it became
//! one text (`m20261227_000001_sermon_text`). Nothing has read or written them
//! since 1.4.0. The deploy makes a backup of the database first.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(r#"DROP TABLE IF EXISTS "bible_sermon_items""#)
            .await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        // The texts are in `bible_sermons`; the pieces are only in a backup.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectOptions, ConnectionTrait, Database, DbBackend, Statement};
    use sea_orm_migration::{MigratorTrait, SchemaManager};

    use crate::Migrator;

    /// A database of before 1.4.0: its sermon has only pieces.
    #[tokio::test]
    async fn the_pieces_go_and_the_text_made_of_them_stays() {
        let mut options = ConnectOptions::new("sqlite::memory:");
        options.max_connections(1).min_connections(1);
        let db = Database::connect(options).await.expect("connect");
        let names: Vec<String> = Migrator::migrations()
            .iter()
            .map(|one| one.name().to_string())
            .collect();
        let one_text = "m20261227_000001_sermon_text";
        let before = names.iter().position(|name| name == one_text);
        let before = u32::try_from(before.expect("it is there")).expect("a number");
        Migrator::up(&db, Some(before)).await.expect("1.3");
        for row in [
            "INSERT INTO bible_presentations (id, name) VALUES ('one', 'Nedeľa')",
            "INSERT INTO bible_sermons (presentation_id, service_date, default_translation_code) \
             VALUES ('one', '2026-12-27', 'slk-seb')",
            r#"INSERT INTO bible_sermon_items (id, presentation_id, item_order, translation_code,
             book_code, book_number, book_name, chapter, verse_start, verse_end, source_json,
             edits_json) VALUES ('item', 'one', 0, 'slk-seb', 'HEB', 58, 'Hebrejom', 11, 1, 1,
             '[{"verse":1,"text":"prvý verš"}]', '{}')"#,
        ] {
            db.execute_unprepared(row).await.expect(row);
        }

        Migrator::up(&db, None).await.expect("now");

        let query = |sql: &str| Statement::from_string(DbBackend::Sqlite, sql.to_string());
        let pieces = "SELECT 1 FROM sqlite_master WHERE name LIKE '%sermon_items%'";
        assert!(db.query_one(query(pieces)).await.expect("query").is_none());
        let text = db.query_one(query("SELECT text FROM bible_sermons")).await;
        let text = text.expect("query").expect("the sermon");
        let text: String = text.try_get("", "text").expect("text");
        assert_eq!(text, "Hebrejom 11:1 (SEB)\nprvý verš");
        let again = super::Migration;
        let manager = SchemaManager::new(&db);
        let again = sea_orm_migration::MigrationTrait::up(&again, &manager).await;
        assert!(again.is_ok(), "a second run does nothing");
    }
}
