//! The table `app_settings`: one value per key.
//!
//! A value is reached only through its [`StoredSetting`], which knows the key and
//! how the value is written, so nobody reads or writes a row by hand.

use super::Repository;
use crate::audit::SettingsAuditSource;
use crate::entities::app_settings;
use chrono::Utc;
use sea_orm::sea_query::OnConflict;
use sea_orm::{EntityTrait, Set};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::fmt::Display;
use std::str::FromStr;

/// One key of `app_settings` and the form of its value.
#[derive(Debug)]
pub struct StoredSetting<T> {
    key: &'static str,
    read: fn(&str) -> anyhow::Result<T>,
    write: fn(&T) -> anyhow::Result<String>,
    audited: fn(&T) -> Value,
}

/// A stored value that is not in the form its setting has.
#[derive(Debug, thiserror::Error)]
#[error("Uložené nastavenie {key} je poškodené: {reason}")]
pub struct UnreadableSetting {
    pub key: &'static str,
    pub reason: String,
}

impl<T: Serialize + DeserializeOwned> StoredSetting<T> {
    /// Stored as JSON.
    pub const fn json(key: &'static str) -> Self {
        Self {
            key,
            read: |raw| Ok(serde_json::from_str(raw)?),
            write: |value| Ok(serde_json::to_string(value)?),
            audited: |value| serde_json::to_value(value).unwrap_or_default(),
        }
    }
}

impl<T> StoredSetting<T>
where
    T: FromStr + Display,
    T::Err: Display,
{
    /// Stored as the plain text of the value (a code, a number).
    pub const fn text(key: &'static str) -> Self {
        Self {
            key,
            read: |raw| raw.parse().map_err(|err: T::Err| anyhow::anyhow!("{err}")),
            write: |value| Ok(value.to_string()),
            audited: |value| Value::String(value.to_string()),
        }
    }
}

impl<T> StoredSetting<T> {
    /// What the audit shows instead of the value itself (a secret in it).
    #[must_use]
    pub const fn audited_as(mut self, audited: fn(&T) -> Value) -> Self {
        self.audited = audited;
        self
    }

    pub const fn key(&self) -> &'static str {
        self.key
    }

    fn parse(&self, raw: &str) -> Result<T, UnreadableSetting> {
        (self.read)(raw).map_err(|err| UnreadableSetting {
            key: self.key,
            reason: err.to_string(),
        })
    }
}

impl Repository {
    /// The stored value, `None` when nothing was ever stored. An unreadable one
    /// is the error [`UnreadableSetting`]; the row stays as it is.
    pub async fn setting<T>(&self, setting: &StoredSetting<T>) -> anyhow::Result<Option<T>> {
        let raw = self.raw_setting(setting.key).await?;
        Ok(raw.map(|raw| setting.parse(&raw)).transpose()?)
    }

    /// Like [`Self::setting`] for a value the server can do without: an unreadable
    /// one counts as none, with a WARN.
    pub async fn setting_if_readable<T>(
        &self,
        setting: &StoredSetting<T>,
    ) -> anyhow::Result<Option<T>> {
        let raw = self.raw_setting(setting.key).await?;
        Ok(raw.and_then(|raw| match setting.parse(&raw) {
            Ok(value) => Some(value),
            Err(err) => {
                tracing::warn!(target: "presenter::settings", key = err.key, reason = %err.reason, "a stored setting is unreadable: it counts as not set");
                None
            }
        }))
    }

    pub async fn store_setting<T>(
        &self,
        setting: &StoredSetting<T>,
        value: &T,
    ) -> anyhow::Result<()> {
        self.store_raw_setting(setting.key, &(setting.write)(value)?)
            .await
    }

    /// Store the value, `apply` it to what runs, and say in the settings audit who
    /// changed it from what. Nothing waits between the store and `apply`: a request
    /// dropped later leaves no stored value that is not in force. The change is done
    /// by then, so an audit row that cannot be written is only a WARN.
    pub async fn change_setting<T, R>(
        &self,
        setting: &StoredSetting<T>,
        value: &T,
        source: SettingsAuditSource,
        actor: &str,
        apply: impl FnOnce() -> R,
    ) -> anyhow::Result<R> {
        let before = self.raw_setting(setting.key).await?;
        self.store_setting(setting, value).await?;
        let applied = apply();
        let before = before.map(|raw| match setting.parse(&raw) {
            Ok(before) => (setting.audited)(&before),
            Err(_) => Value::String("unreadable".to_string()),
        });
        let after = (setting.audited)(value);
        let recorded = self
            .record_settings_audit("app_settings", setting.key, source, actor, before, after)
            .await;
        if let Err(err) = recorded {
            tracing::warn!(target: "presenter::settings", ?err, key = setting.key, "the audit row of a stored setting could not be written (the setting itself is stored)");
        }
        Ok(applied)
    }

    async fn raw_setting(&self, key: &str) -> anyhow::Result<Option<String>> {
        let row = app_settings::Entity::find_by_id(key.to_string())
            .one(&self.db)
            .await?;
        Ok(row.map(|row| row.value))
    }

    async fn store_raw_setting(&self, key: &str, value: &str) -> anyhow::Result<()> {
        let row = app_settings::ActiveModel {
            key: Set(key.to_string()),
            value: Set(value.to_string()),
            updated_at: Set(Utc::now().into()),
        };
        app_settings::Entity::insert(row)
            .on_conflict(
                OnConflict::column(app_settings::Column::Key)
                    .update_columns([app_settings::Column::Value, app_settings::Column::UpdatedAt])
                    .to_owned(),
            )
            .exec(&self.db)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Lamp {
        colour: String,
        secret: Option<String>,
    }

    const LAMP: StoredSetting<Lamp> = StoredSetting::json("test.lamp");
    const PORT: StoredSetting<u16> = StoredSetting::text("test.port");
    /// The same key, for writing what no lamp is.
    const RAW: StoredSetting<String> = StoredSetting::text("test.lamp");

    fn lamp(colour: &str) -> Lamp {
        Lamp {
            colour: colour.to_string(),
            secret: Some("s3cret".to_string()),
        }
    }

    #[tokio::test]
    async fn a_value_is_read_as_it_was_stored() {
        let repo = Repository::connect_in_memory().await.unwrap();
        assert_eq!(repo.setting(&LAMP).await.unwrap(), None);
        repo.store_setting(&LAMP, &lamp("red")).await.unwrap();
        repo.store_setting(&LAMP, &lamp("blue")).await.unwrap();
        repo.store_setting(&PORT, &18175).await.unwrap();
        assert_eq!(repo.setting(&LAMP).await.unwrap(), Some(lamp("blue")));
        assert_eq!(repo.setting(&PORT).await.unwrap(), Some(18175));
        assert_eq!(
            repo.setting(&RAW).await.unwrap().as_deref(),
            Some(r#"{"colour":"blue","secret":"s3cret"}"#)
        );
    }

    #[tokio::test]
    async fn an_unreadable_value_is_an_error_or_counts_as_none_and_stays_stored() {
        let repo = Repository::connect_in_memory().await.unwrap();
        repo.store_setting(&RAW, &"not a lamp".to_string())
            .await
            .unwrap();
        let err = repo.setting(&LAMP).await.unwrap_err();
        assert_eq!(
            err.downcast_ref::<UnreadableSetting>().map(|err| err.key),
            Some("test.lamp")
        );
        assert_eq!(repo.setting_if_readable(&LAMP).await.unwrap(), None);
        assert_eq!(
            repo.setting(&RAW).await.unwrap().as_deref(),
            Some("not a lamp")
        );
    }

    #[tokio::test]
    async fn a_change_is_audited_with_what_was_there_before() {
        let repo = Repository::connect_in_memory().await.unwrap();
        let shown = LAMP.audited_as(|lamp| json!({ "colour": lamp.colour }));
        let by = SettingsAuditSource::HttpSetter;
        repo.store_setting(&RAW, &"s3cret and broken".to_string())
            .await
            .unwrap();
        repo.change_setting(&shown, &lamp("red"), by, "tablet", || ())
            .await
            .unwrap();
        repo.change_setting(&shown, &lamp("blue"), by, "phone", || ())
            .await
            .unwrap();
        let rows = repo
            .list_settings_audit(Some("app_settings"), Some("test.lamp"), None, 10)
            .await
            .unwrap();
        let mut told: Vec<_> = rows
            .into_iter()
            .map(|row| (row.actor, row.before_json, row.after_json))
            .collect();
        told.sort_by(|a, b| b.0.cmp(&a.0));
        assert_eq!(
            told,
            [
                (
                    "tablet".to_string(),
                    Some(json!("unreadable")),
                    json!({"colour": "red"})
                ),
                (
                    "phone".to_string(),
                    Some(json!({"colour": "red"})),
                    json!({"colour": "blue"})
                ),
            ],
            "the secret is in no row"
        );
    }

    #[tokio::test]
    async fn a_change_stands_when_its_audit_row_cannot_be_written() {
        let repo = Repository::connect_in_memory().await.unwrap();
        let conn = repo.connection();
        sea_orm::ConnectionTrait::execute_unprepared(conn, "DROP TABLE settings_audit")
            .await
            .unwrap();
        let by = SettingsAuditSource::HttpSetter;
        let applied = repo
            .change_setting(&PORT, &8080, by, "tablet", || "applied")
            .await;
        assert_eq!(applied.unwrap(), "applied");
        assert_eq!(repo.setting(&PORT).await.unwrap(), Some(8080));
    }
}
