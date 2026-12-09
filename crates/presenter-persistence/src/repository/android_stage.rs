//! Android stage display CRUD. Split out of `repository/mod.rs` (#590 — the
//! file crossed the 800-line warning cap) — same pattern as
//! `resolume.rs`/`audit.rs`: a self-contained `impl Repository` block in its
//! own file, calling the shared `Self::record_settings_audit_on` helper
//! defined in `audit.rs`.

use super::util::{android_stage_display_model_to_domain, RepositoryError};
use super::Repository;
use crate::audit::SettingsAuditSource;
use crate::entities::android_stage_display;
use anyhow::anyhow;
use chrono::{DateTime, Utc};
use presenter_core::{AndroidStageDisplay, AndroidStageDisplayDraft, AndroidStageDisplayId};
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, QueryOrder, Set, TransactionTrait};

impl Repository {
    pub async fn list_android_stage_displays(&self) -> anyhow::Result<Vec<AndroidStageDisplay>> {
        let models = android_stage_display::Entity::find()
            .order_by_asc(android_stage_display::Column::Label)
            .all(&self.db)
            .await?;
        models
            .into_iter()
            .map(android_stage_display_model_to_domain)
            .collect()
    }

    pub async fn create_android_stage_display(
        &self,
        draft: &AndroidStageDisplayDraft,
        source: SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<AndroidStageDisplay> {
        draft.validate().map_err(|err| anyhow!(err))?;
        let id = AndroidStageDisplayId::new();
        let now = Utc::now();
        let model = android_stage_display::ActiveModel {
            id: Set(id.to_string()),
            label: Set(draft.label.trim().to_string()),
            host: Set(draft.host.trim().to_string()),
            port: Set(draft.port as i32),
            launch_component: Set(draft.launch_component.trim().to_string()),
            is_enabled: Set(draft.is_enabled),
            created_at: Set(now.into()),
            updated_at: Set(now.into()),
            device_id: Set(None),
            announced_host: Set(None),
            announced_at: Set(None),
        };

        let txn = self.db.begin().await?;
        android_stage_display::Entity::insert(model)
            .exec(&txn)
            .await?;

        let inserted = android_stage_display::Entity::find_by_id(id.to_string())
            .one(&txn)
            .await?
            .ok_or_else(|| anyhow!("android stage display missing after insert"))?;
        let display = android_stage_display_model_to_domain(inserted)?;
        let after_json = serde_json::to_value(&display)?;
        Self::record_settings_audit_on(
            &txn,
            "android_stage_display",
            &id.to_string(),
            source,
            actor,
            None,
            after_json,
        )
        .await?;
        txn.commit().await?;
        Ok(display)
    }

    pub async fn update_android_stage_display(
        &self,
        id: AndroidStageDisplayId,
        draft: &AndroidStageDisplayDraft,
        source: SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<AndroidStageDisplay> {
        draft.validate().map_err(|err| anyhow!(err))?;
        let txn = self.db.begin().await?;
        let existing = android_stage_display::Entity::find_by_id(id.to_string())
            .one(&txn)
            .await?
            // #586: typed refusal (#584 pattern).
            .ok_or(RepositoryError::NotFound("android stage display not found"))?;
        let before = android_stage_display_model_to_domain(existing.clone())?;
        let before_json = serde_json::to_value(&before)?;

        let new_host = draft.host.trim().to_string();
        // #1062: an operator who points the row at another address re-pairs
        // it — the display found there binds on its next announcement.
        let host_changed = existing.host != new_host;
        let mut model = existing.into_active_model();
        if host_changed {
            model.device_id = Set(None);
        }
        model.label = Set(draft.label.trim().to_string());
        model.host = Set(new_host);
        model.port = Set(draft.port as i32);
        model.launch_component = Set(draft.launch_component.trim().to_string());
        model.is_enabled = Set(draft.is_enabled);
        model.updated_at = Set(Utc::now().into());

        let updated = model.update(&txn).await?;
        let display = android_stage_display_model_to_domain(updated)?;
        let after_json = serde_json::to_value(&display)?;
        Self::record_settings_audit_on(
            &txn,
            "android_stage_display",
            &id.to_string(),
            source,
            actor,
            Some(before_json),
            after_json,
        )
        .await?;
        txn.commit().await?;
        Ok(display)
    }

    pub async fn delete_android_stage_display(
        &self,
        id: AndroidStageDisplayId,
        source: SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<()> {
        let txn = self.db.begin().await?;
        let existing = android_stage_display::Entity::find_by_id(id.to_string())
            .one(&txn)
            .await?;
        let before_json = existing
            .map(|m| {
                let display = android_stage_display_model_to_domain(m)?;
                serde_json::to_value(&display).map_err(anyhow::Error::from)
            })
            .transpose()?;

        let result = android_stage_display::Entity::delete_by_id(id.to_string())
            .exec(&txn)
            .await?;
        if result.rows_affected == 0 {
            return Err(RepositoryError::NotFound("android stage display not found").into());
        }
        Self::record_settings_audit_on(
            &txn,
            "android_stage_display",
            &id.to_string(),
            source,
            actor,
            before_json,
            serde_json::json!({"deleted": true, "id": id.to_string()}),
        )
        .await?;
        txn.commit().await?;
        Ok(())
    }

    /// #1062: record one stage-display announcement on its row, in one
    /// transaction. `bind` = the identity now bound to the row, `new_host` =
    /// the address the row's launcher dials from now on. Either one is a
    /// setting change and is audited under `display_announce` (actor =
    /// `actor`); a plain announcement only refreshes `announced_host` /
    /// `announced_at` — an observation, not a setting, so no audit line.
    /// The row must still hold `expected_host` / `expected_device_id` (what
    /// the decision was made on): an operator save in between wins and this
    /// refuses with `RepositoryError::Conflict`.
    pub async fn record_android_stage_announce(
        &self,
        id: AndroidStageDisplayId,
        update: &AndroidStageAnnounce,
        actor: &str,
    ) -> anyhow::Result<AndroidStageDisplay> {
        let txn = self.db.begin().await?;
        let existing = android_stage_display::Entity::find_by_id(id.to_string())
            .one(&txn)
            .await?
            .ok_or(RepositoryError::NotFound("android stage display not found"))?;
        if existing.host != update.expected_host || existing.device_id != update.expected_device_id
        {
            return Err(RepositoryError::Conflict(ANNOUNCE_STALE).into());
        }
        let before = android_stage_display_model_to_domain(existing.clone())?;
        let audited = update.bind.is_some() || update.new_host.is_some();

        let mut model = existing.into_active_model();
        model.announced_host = Set(Some(update.announced_host.clone()));
        model.announced_at = Set(Some(update.announced_at.into()));
        if let Some(device_id) = &update.bind {
            model.device_id = Set(Some(device_id.clone()));
        }
        if let Some(host) = &update.new_host {
            model.host = Set(host.clone());
        }
        if audited {
            model.updated_at = Set(Utc::now().into());
        }
        let updated = model.update(&txn).await?;
        let display = android_stage_display_model_to_domain(updated)?;
        if audited {
            Self::record_settings_audit_on(
                &txn,
                "android_stage_display",
                &id.to_string(),
                SettingsAuditSource::DisplayAnnounce,
                actor,
                Some(serde_json::to_value(&before)?),
                serde_json::to_value(&display)?,
            )
            .await?;
        }
        txn.commit().await?;
        Ok(display)
    }
}

/// #1062: the row changed between the decision and the write.
pub const ANNOUNCE_STALE: &str = "android stage display changed meanwhile";

/// #1062: what one announcement writes to an Android row
/// (see [`Repository::record_android_stage_announce`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidStageAnnounce {
    /// The row's host and binding the decision was made on.
    pub expected_host: String,
    pub expected_device_id: Option<String>,
    pub bind: Option<String>,
    pub new_host: Option<String>,
    pub announced_host: String,
    pub announced_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_migration::{Migrator, MigratorTrait};
    use sea_orm::{ConnectOptions, ConnectionTrait, Database};

    /// #1062: a row stored before the announce columns existed reads back
    /// unbound, and the migration is idempotent.
    #[tokio::test]
    async fn a_row_from_before_the_announce_columns_reads_back_unbound() {
        let mut opts = ConnectOptions::new("sqlite::memory:");
        opts.max_connections(1).min_connections(1);
        let db = Database::connect(opts).await.expect("db");
        let before = Migrator::migrations()
            .iter()
            .position(|m| m.name() == "m20261209_000002_android_stage_announce")
            .expect("the announce migration") as u32;
        Migrator::up(&db, Some(before)).await.expect("older schema");
        db.execute_unprepared("DELETE FROM android_stage_displays")
            .await
            .expect("clear the seed");
        let id = AndroidStageDisplayId::new();
        db.execute_unprepared(&format!(
            "INSERT INTO android_stage_displays (id, label, host, port, launch_component, \
             is_enabled, created_at, updated_at) VALUES ('{id}', 'SDPP', '10.77.8.86', 5555, \
             'sk.newlevel.presenterstage', 1, '2026-11-30T17:41:00+00:00', \
             '2026-11-30T17:41:00+00:00')"
        ))
        .await
        .expect("an older row");
        Migrator::up(&db, None).await.expect("the announce columns");
        Migrator::up(&db, None).await.expect("idempotent");
        let repo = Repository { db };

        let read = repo.list_android_stage_displays().await.expect("list");
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].host, "10.77.8.86");
        assert_eq!(read[0].device_id, None);
        assert_eq!(read[0].announced_at, None);

        let at = Utc::now();
        let moved = repo
            .record_android_stage_announce(
                id,
                &AndroidStageAnnounce {
                    expected_host: "10.77.8.86".into(),
                    expected_device_id: None,
                    bind: Some("tv-a".into()),
                    new_host: Some("10.77.8.101".into()),
                    announced_host: "10.77.8.101".into(),
                    announced_at: at,
                },
                "display:tv-a",
            )
            .await
            .expect("announce");
        assert_eq!(moved.host, "10.77.8.101");
        assert_eq!(moved.device_id.as_deref(), Some("tv-a"));
        assert_eq!(moved.announced_host.as_deref(), Some("10.77.8.101"));
        assert_eq!(
            moved.announced_at.map(|t| t.timestamp_millis()),
            Some(at.timestamp_millis())
        );
        let audit = repo
            .list_settings_audit(
                Some("android_stage_display"),
                Some(&id.to_string()),
                None,
                10,
            )
            .await
            .expect("audit");
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].source, SettingsAuditSource::DisplayAnnounce);
        assert_eq!(audit[0].actor, "display:tv-a");
    }

    #[tokio::test]
    async fn announcing_an_unknown_row_is_not_found() {
        let repo = Repository::connect_in_memory().await.expect("repo");
        let err = repo
            .record_android_stage_announce(
                AndroidStageDisplayId::new(),
                &AndroidStageAnnounce {
                    expected_host: "10.0.0.1".into(),
                    expected_device_id: None,
                    bind: None,
                    new_host: None,
                    announced_host: "10.0.0.1".into(),
                    announced_at: Utc::now(),
                },
                "display:x",
            )
            .await
            .expect_err("unknown row");
        assert!(matches!(
            err.downcast_ref::<RepositoryError>(),
            Some(RepositoryError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn an_announcement_decided_on_an_older_row_is_refused() {
        let repo = Repository::connect_in_memory().await.expect("repo");
        let display = repo
            .create_android_stage_display(
                &AndroidStageDisplayDraft::new("Announce stale", "10.77.8.86"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .expect("create");
        // The operator typed another address after the decision was made.
        repo.update_android_stage_display(
            display.id,
            &AndroidStageDisplayDraft::new("Announce stale", "10.77.8.90"),
            SettingsAuditSource::HttpSetter,
            "test",
        )
        .await
        .expect("operator save");
        let err = repo
            .record_android_stage_announce(
                display.id,
                &AndroidStageAnnounce {
                    expected_host: "10.77.8.86".into(),
                    expected_device_id: None,
                    bind: Some("tv-a".into()),
                    new_host: None,
                    announced_host: "10.77.8.86".into(),
                    announced_at: Utc::now(),
                },
                "display:tv-a",
            )
            .await
            .expect_err("stale decision");
        assert!(matches!(
            err.downcast_ref::<RepositoryError>(),
            Some(RepositoryError::Conflict(ANNOUNCE_STALE))
        ));
        let after = repo.list_android_stage_displays().await.expect("list");
        let row = after.iter().find(|d| d.id == display.id).expect("row");
        assert_eq!(row.host, "10.77.8.90", "the operator's address stays");
        assert_eq!(row.device_id, None);
    }
}
