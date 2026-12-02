//! #1022: stream-graphics composition presets.
//!
//! - `stream_presets`: a named whole-composition preset; exactly one is active
//!   per site (`is_active = 1`), the one every output shows.
//! - `stream_scenes.preset_id`: the preset that OWNS the scene (edited there).
//! - `stream_preset_scenes`: the scenes a preset shows, own or LINKED from the
//!   preset that owns them. Per reference its order (`position`), the activation
//!   it had when it was last switched away from (`remembered_active`), and the
//!   scene an own copy was forked from (`forked_from_scene_id`, for "znova
//!   zdieľať").
//!
//! Incremental and idempotent: every existing scene goes into ONE preset
//! "Predvolený" (active), each as an own reference keeping its position. The
//! live show state (`stream_outputs.active_scene_id`, `stream_scenes.is_active`)
//! is untouched, so nothing on air changes.
use sea_orm::{ConnectionTrait, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%S+00:00','now')";

fn sql(text: String) -> Statement {
    Statement::from_string(sea_orm::DatabaseBackend::Sqlite, text)
}

async fn scenes_have_preset_column<C: ConnectionTrait>(db: &C) -> Result<bool, DbErr> {
    let row = db
        .query_one(sql(
            "SELECT COUNT(*) AS cnt FROM pragma_table_info('stream_scenes') WHERE name='preset_id'"
                .to_string(),
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<i32>("", "cnt").unwrap_or(0) > 0)
        .unwrap_or(false))
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute(sql(format!(
            "CREATE TABLE IF NOT EXISTS stream_presets (\
             id INTEGER PRIMARY KEY AUTOINCREMENT, \
             name TEXT NOT NULL, \
             is_active INTEGER NOT NULL DEFAULT 0, \
             position INTEGER NOT NULL DEFAULT 0, \
             created_at TEXT NOT NULL DEFAULT ({NOW}), \
             updated_at TEXT NOT NULL DEFAULT ({NOW}))"
        )))
        .await?;
        if !scenes_have_preset_column(db).await? {
            db.execute(sql(
                "ALTER TABLE stream_scenes ADD COLUMN preset_id INTEGER \
                 REFERENCES stream_presets(id)"
                    .to_string(),
            ))
            .await?;
        }
        db.execute(sql(
            "CREATE TABLE IF NOT EXISTS stream_preset_scenes (\
             id INTEGER PRIMARY KEY AUTOINCREMENT, \
             preset_id INTEGER NOT NULL REFERENCES stream_presets(id) ON DELETE CASCADE, \
             scene_id INTEGER NOT NULL REFERENCES stream_scenes(id) ON DELETE CASCADE, \
             position INTEGER NOT NULL DEFAULT 0, \
             remembered_active INTEGER NOT NULL DEFAULT 0, \
             forked_from_scene_id INTEGER NULL REFERENCES stream_scenes(id) ON DELETE SET NULL)"
                .to_string(),
        ))
        .await?;
        db.execute(sql(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_stream_preset_scenes_unique \
             ON stream_preset_scenes (preset_id, scene_id)"
                .to_string(),
        ))
        .await?;
        db.execute(sql(
            "CREATE INDEX IF NOT EXISTS idx_stream_preset_scenes_scene \
             ON stream_preset_scenes (scene_id)"
                .to_string(),
        ))
        .await?;
        db.execute(sql(format!(
            "INSERT INTO stream_presets (name, is_active, position, created_at, updated_at) \
             SELECT 'Predvolený', 1, 0, {NOW}, {NOW} \
             WHERE NOT EXISTS (SELECT 1 FROM stream_presets)"
        )))
        .await?;
        db.execute(sql("UPDATE stream_scenes SET preset_id = \
             (SELECT id FROM stream_presets ORDER BY is_active DESC, id LIMIT 1) \
             WHERE preset_id IS NULL"
            .to_string()))
            .await?;
        db.execute(sql(
            "INSERT INTO stream_preset_scenes (preset_id, scene_id, position) \
             SELECT s.preset_id, s.id, s.position FROM stream_scenes s \
             WHERE NOT EXISTS (SELECT 1 FROM stream_preset_scenes r \
             WHERE r.preset_id = s.preset_id AND r.scene_id = s.id)"
                .to_string(),
        ))
        .await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // Additive; dropping would discard the owner's presets. No-op.
        Ok(())
    }
}
