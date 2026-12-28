//! Cross-instance song identity (#555). One canonical implementation used by the
//! importer (from the `.pro` UUID), the create path, the LWW apply path, and the
//! backfill migration — so two instances derive identical `sync_id`s with zero
//! coordination. NEVER change the namespace or the name format without a data
//! migration: it would re-pair every existing song.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::slide::Slide;

/// Which song and from when, also of those in the bin: what the halls compare.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongMark {
    /// The same song in both halls.
    pub sync_id: String,
    pub library_name: String,
    /// The library itself, whatever its name is now (#647). `None` comes from a
    /// server that does not send it yet.
    #[serde(default)]
    pub library_sync_id: Option<String>,
    pub name: String,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

/// One whole song, as one hall gives it to the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongCopy {
    pub sync_id: String,
    pub library_name: String,
    /// See [`SongMark::library_sync_id`].
    #[serde(default)]
    pub library_sync_id: Option<String>,
    pub name: String,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
    pub slides: Vec<Slide>,
}

/// Which library and from when, also of those in the bin (#578): a deleted one
/// must not simply be missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryMark {
    pub sync_id: String,
    pub name: String,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

/// Fixed project namespace for song sync ids. A stable random UUID — do not change.
pub const SYNC_ID_NAMESPACE: Uuid = Uuid::from_u128(0x9f1c7a2e_5b34_4d8e_9a11_6c2f0b7d4e15);

/// Deterministic `sync_id` for a song that has no `.pro` UUID: UUIDv5 over
/// `"<library_name>/<name>"`. Both sites compute this identically for the same
/// repertoire, so existing identical songs pair up automatically.
pub fn sync_id_for_name(library_name: &str, name: &str) -> String {
    let key = format!("{library_name}/{name}");
    Uuid::new_v5(&SYNC_ID_NAMESPACE, key.as_bytes()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_inputs_same_id() {
        assert_eq!(
            sync_id_for_name("Songs", "Amazing Grace"),
            sync_id_for_name("Songs", "Amazing Grace"),
        );
    }

    #[test]
    fn different_library_or_name_differs() {
        let base = sync_id_for_name("Songs", "Amazing Grace");
        assert_ne!(base, sync_id_for_name("Hymns", "Amazing Grace"));
        assert_ne!(base, sync_id_for_name("Songs", "Amazing Grace 2"));
    }
}
