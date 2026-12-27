//! #1150: a sermon is ONE text. `bible_sermons.text` gets what its items hold:
//! the line of each place and its text, a cut where the preacher left a line
//! empty. The words come from `edited_text`, from the word marks of before
//! #1111, or are the Bible's own.
//!
//! `bible_sermon_items` stays as it is for one release, so the version before
//! this one still finds its sermons; a later migration drops it.
//!
//! The column and all its texts come in one transaction: on SQLite the
//! migrator opens none, and a column without texts would look finished.
use presenter_core::bible::sermon::{source_text, text_of_marks, Place, SourceVerse, WordMarks};
use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::{
    ConnectionTrait, DbBackend, QueryResult, Statement, TransactionTrait,
};

#[derive(DeriveMigrationName)]
pub struct Migration;

const HAS_TEXT: &str = "SELECT 1 FROM pragma_table_info('bible_sermons') WHERE name = 'text'";

const ITEMS: &str = r#"SELECT "presentation_id", "translation_code", "book_code", "book_name",
    "chapter", "verse_start", "verse_end", "source_json", "edits_json", "edited_text"
    FROM "bible_sermon_items" ORDER BY "presentation_id", "item_order""#;

const WRITE: &str = r#"UPDATE "bible_sermons" SET "text" = ? WHERE "presentation_id" = ?"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        let there = Statement::from_string(DbBackend::Sqlite, HAS_TEXT.to_string());
        if db.query_one(there).await?.is_some() {
            return Ok(());
        }
        let items = Statement::from_string(DbBackend::Sqlite, ITEMS.to_string());
        let mut sermons: Vec<(String, Vec<String>)> = Vec::new();
        for row in db.query_all(items).await? {
            let sermon: String = row.try_get("", "presentation_id")?;
            let text = item_text(&row)?;
            match sermons.last_mut() {
                Some((id, texts)) if *id == sermon => texts.push(text),
                _ => sermons.push((sermon, vec![text])),
            }
        }
        let whole = db.begin().await?;
        whole
            .execute_unprepared(
                r#"ALTER TABLE "bible_sermons" ADD COLUMN "text" text NOT NULL DEFAULT ''"#,
            )
            .await?;
        for (id, texts) in sermons {
            let values = [texts.join("\n\n").into(), id.into()];
            let write = Statement::from_sql_and_values(DbBackend::Sqlite, WRITE, values);
            whole.execute(write).await?;
        }
        whole.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The column stays: the older code never reads it.
        Ok(())
    }
}

/// The line of the item's place and its words under it. Several empty lines were
/// one cut then, an empty slide did not exist.
fn item_text(item: &QueryResult) -> Result<String, DbErr> {
    let number = |column: &str| -> Result<u16, DbErr> {
        let value: i32 = item.try_get("", column)?;
        TryFrom::try_from(value)
            .map_err(|err| DbErr::Custom(format!("sermon item {column}: {err}")))
    };
    let json = |err| DbErr::Custom(format!("sermon item: {err}"));
    let text = |column: &str| item.try_get::<String>("", column);
    let verses = (number("verse_start")?, number("verse_end")?);
    let place = Place::new(
        &text("book_name")?,
        &text("book_code")?,
        number("chapter")?,
        verses,
        &text("translation_code")?,
    );
    let place = place.ok_or_else(|| DbErr::Custom("sermon item of an unknown book".to_string()))?;
    let source: Vec<SourceVerse> = serde_json::from_str(&text("source_json")?).map_err(json)?;
    let written = match item.try_get::<Option<String>>("", "edited_text")? {
        Some(written) => written,
        None => {
            let marks: WordMarks = serde_json::from_str(&text("edits_json")?).map_err(json)?;
            text_of_marks(&source, &marks).unwrap_or_else(|| source_text(verses, &source))
        }
    };
    let rows: Vec<&str> = written.lines().map(str::trim).collect();
    let cuts = rows
        .split(|row| row.is_empty())
        .filter(|rows| !rows.is_empty())
        .map(|rows| rows.join("\n"));
    let words = cuts.collect::<Vec<_>>().join("\n\n");
    Ok(format!("{}\n{words}", place.line()).trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectOptions, Database, DatabaseConnection};

    async fn before() -> DatabaseConnection {
        let mut options = ConnectOptions::new("sqlite::memory:");
        options.max_connections(1).min_connections(1);
        let db = Database::connect(options).await.expect("connect");
        let manager = SchemaManager::new(&db);
        crate::m20261014_000003_bible_sermons::Migration
            .up(&manager)
            .await
            .expect("tables");
        crate::m20261224_000001_sermon_item_text::Migration
            .up(&manager)
            .await
            .expect("text");
        db.execute_unprepared("CREATE TABLE bible_presentations (id varchar(36) PRIMARY KEY)")
            .await
            .expect("presentations");
        for id in ["one", "none"] {
            let presentation = format!("INSERT INTO bible_presentations VALUES ('{id}')");
            db.execute_unprepared(&presentation).await.expect("row");
            let sermon = format!(
                "INSERT INTO bible_sermons (presentation_id, service_date, \
                 default_translation_code) VALUES ('{id}', '2026-12-27', 'slk-seb')"
            );
            db.execute_unprepared(&sermon).await.expect("sermon");
        }
        db
    }

    async fn item(
        db: &DatabaseConnection,
        order: i32,
        (book, code, name): (i32, &str, &str),
        verses: (i32, i32),
        (source, marks, edited): (&str, &str, Option<&str>),
    ) {
        let sql = "INSERT INTO bible_sermon_items (id, presentation_id, item_order, \
             translation_code, book_code, book_number, book_name, chapter, verse_start, \
             verse_end, source_json, edits_json, edited_text) \
             VALUES (?, 'one', ?, 'slk-seb', ?, ?, ?, 11, ?, ?, ?, ?, ?)";
        let values: Vec<sea_orm::Value> = vec![
            format!("item-{order}").into(),
            order.into(),
            code.into(),
            book.into(),
            name.into(),
            verses.0.into(),
            verses.1.into(),
            source.into(),
            marks.into(),
            edited.map(str::to_string).into(),
        ];
        db.execute(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .expect("item");
    }

    async fn text_of(db: &DatabaseConnection, id: &str) -> String {
        let sql = format!("SELECT text FROM bible_sermons WHERE presentation_id = '{id}'");
        db.query_one(Statement::from_string(DbBackend::Sqlite, sql))
            .await
            .expect("query")
            .expect("row")
            .try_get("", "text")
            .expect("text")
    }

    const TWO: &str = r#"[{"verse":1,"text":"prvý verš tu"},{"verse":2,"text":"druhý verš"}]"#;
    const HEB: (i32, &str, &str) = (58, "HEB", "Hebrejom");

    #[tokio::test]
    async fn the_items_become_one_text() {
        let db = before().await;
        // The Bible's own words, stored out of order.
        item(&db, 2, HEB, (1, 2), (TWO, "{}", None)).await;
        // Word marks from before #1111.
        let marks = r#"{"1":{"deleted":[2],"emphasized":[0]}}"#;
        item(&db, 0, HEB, (1, 2), (TWO, marks, None)).await;
        // Written by hand, cut by empty lines, the second part without a number.
        let edited = "1 prvý\n2 druhý\n\n\nverš";
        item(&db, 1, HEB, (1, 2), (TWO, "{}", Some(edited))).await;
        // Every word deleted.
        item(&db, 3, HEB, (1, 2), (TWO, "{}", Some(" "))).await;

        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.expect("up");

        assert_eq!(
            text_of(&db, "one").await,
            "Hebrejom 11:1-2 (SEB)\n1 #prvý# verš …\n2 druhý verš\n\n\
             Hebrejom 11:1-2 (SEB)\n1 prvý\n2 druhý\n\nverš\n\n\
             Hebrejom 11:1-2 (SEB)\n1 prvý verš tu\n2 druhý verš\n\n\
             Hebrejom 11:1-2 (SEB)"
        );
        assert_eq!(text_of(&db, "none").await, "");
        Migration
            .up(&manager)
            .await
            .expect("a second run does nothing");
    }
    /// The start that could not finish it leaves nothing behind, so the next
    /// one makes every text.
    #[tokio::test]
    async fn an_interrupted_run_is_made_again_whole() {
        let db = before().await;
        item(&db, 0, HEB, (1, 2), (TWO, "{}", None)).await;
        db.execute_unprepared(
            "CREATE TRIGGER stop BEFORE UPDATE ON bible_sermons \
             BEGIN SELECT RAISE(ABORT, 'the server was stopped'); END",
        )
        .await
        .expect("trigger");
        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.expect_err("stopped");
        db.execute_unprepared("DROP TRIGGER stop")
            .await
            .expect("no trigger");

        Migration.up(&manager).await.expect("the next start");

        assert_eq!(
            text_of(&db, "one").await,
            "Hebrejom 11:1-2 (SEB)\n1 prvý verš tu\n2 druhý verš"
        );
    }
}
