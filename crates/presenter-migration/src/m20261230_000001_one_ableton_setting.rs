//! #1142: Ableton's switch and port were kept twice. The notes were listened to
//! by `osc_settings`, everything else goes by `ableset_settings`, and the
//! operator's key wrote only the second. From now on that one is the only one,
//! so it takes the port that is listened to today. `osc_settings` stays unused.
//! The table itself was made by the server at every reading until now.
use sea_orm::{ConnectionTrait, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const TABLE: &str = r#"CREATE TABLE IF NOT EXISTS "ableset_settings" (
    "id" varchar NOT NULL PRIMARY KEY,
    "enabled" boolean NOT NULL,
    "host" varchar NOT NULL,
    "osc_port" integer NOT NULL,
    "http_port" integer NOT NULL,
    "library_name" varchar NOT NULL,
    "song_prefix_length" integer NOT NULL,
    "created_at" timestamp_with_timezone_text NOT NULL,
    "updated_at" timestamp_with_timezone_text NOT NULL )"#;

const OTHER_PORT: &str = "SELECT ableset_settings.id, osc_port, listen_port \
     FROM ableset_settings JOIN osc_settings ON osc_port <> listen_port \
     WHERE ableset_settings.id = 'ableset' AND osc_settings.id = 'osc'";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        let backend = db.get_database_backend();
        db.execute_unprepared(TABLE).await?;
        let other = Statement::from_string(backend, OTHER_PORT.to_string());
        let Some(row) = db.query_one(other).await? else {
            return Ok(());
        };
        let id: String = row.try_get("", "id")?;
        let before: i32 = row.try_get("", "osc_port")?;
        let after: i32 = row.try_get("", "listen_port")?;
        let now = chrono::Utc::now().to_rfc3339();
        db.execute(Statement::from_sql_and_values(
            backend,
            "UPDATE ableset_settings SET osc_port = ?1, updated_at = ?2 WHERE id = ?3",
            [after.into(), now.clone().into(), id.clone().into()],
        ))
        .await?;
        db.execute(Statement::from_sql_and_values(
            backend,
            "INSERT INTO settings_audit \
             (id, setting_table, setting_id, source, actor, before_json, after_json, changed_at) \
             VALUES (?1, 'ableset_settings', ?2, 'schema_migration', 'migration', ?3, ?4, ?5)",
            [
                uuid::Uuid::new_v4().to_string().into(),
                id.into(),
                serde_json::json!({ "oscPort": before }).to_string().into(),
                serde_json::json!({ "oscPort": after }).to_string().into(),
                now.into(),
            ],
        ))
        .await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        // The row of 1.19 is still there, but that version does not start on a
        // database with a migration it does not know.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{
        ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement,
    };
    use sea_orm_migration::MigratorTrait;

    use super::TABLE;
    use crate::Migrator;

    async fn before_it() -> DatabaseConnection {
        let mut options = ConnectOptions::new("sqlite::memory:");
        options.max_connections(1).min_connections(1);
        let db = Database::connect(options).await.expect("connect");
        let all = Migrator::migrations();
        let it = all
            .iter()
            .position(|one| one.name() == "m20261230_000001_one_ableton_setting");
        let before = u32::try_from(it.expect("it is there")).expect("a number");
        Migrator::up(&db, Some(before)).await.expect("1.19");
        // As the server of 1.19 did.
        db.execute_unprepared(TABLE).await.expect("the table");
        db
    }

    async fn a_new_one() -> DatabaseConnection {
        let db = before_it().await;
        let gone = "DROP TABLE ableset_settings";
        db.execute_unprepared(gone).await.expect(gone);
        db
    }

    async fn rows(db: &DatabaseConnection, port: u16, listened_to: u16) {
        for row in [
            format!(
                "INSERT INTO ableset_settings VALUES \
                 ('ableset', 1, 'fohabl.lan', {port}, 80, 'Skúška', 3, 'then', 'then')"
            ),
            format!("INSERT INTO osc_settings (id, listen_port) VALUES ('osc', {listened_to})"),
        ] {
            db.execute_unprepared(&row).await.expect(&row);
        }
    }

    async fn one<T: sea_orm::TryGetable>(db: &DatabaseConnection, sql: &str) -> T {
        let query = Statement::from_string(DbBackend::Sqlite, sql.to_string());
        let row = db.query_one(query).await.expect(sql).expect("a row");
        row.try_get_by_index(0).expect(sql)
    }

    #[tokio::test]
    async fn the_port_that_is_listened_to_stays() {
        let db = before_it().await;
        rows(&db, 39_051, 40_100).await;

        Migrator::up(&db, None).await.expect("now");

        let port: i32 = one(&db, "SELECT osc_port FROM ableset_settings").await;
        assert_eq!(port, 40_100);
        let wrote = "SELECT before_json || after_json FROM settings_audit";
        let wrote: String = one(&db, wrote).await;
        assert_eq!(wrote, r#"{"oscPort":39051}{"oscPort":40100}"#);
    }

    /// The server only ever read the row `osc`.
    #[tokio::test]
    async fn a_row_nobody_read_gives_no_port() {
        let db = before_it().await;
        rows(&db, 39_051, 39_051).await;
        let stray = "INSERT INTO osc_settings (id, listen_port) VALUES ('other', 9000)";
        db.execute_unprepared(stray).await.expect(stray);

        Migrator::up(&db, None).await.expect("now");

        let port: i32 = one(&db, "SELECT osc_port FROM ableset_settings").await;
        assert_eq!(port, 39_051);
    }

    #[tokio::test]
    async fn the_same_port_and_a_new_database_are_left_alone() {
        let same = before_it().await;
        rows(&same, 39_051, 39_051).await;
        for db in [same, a_new_one().await] {
            Migrator::up(&db, None).await.expect("now");
            let wrote: i32 = one(&db, "SELECT count(*) FROM settings_audit").await;
            assert_eq!(wrote, 0);
        }
    }
}
