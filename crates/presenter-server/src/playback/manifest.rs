//! The on-disk record of one mirrored Drive folder (#843):
//! `<stream-assets>/playback/<folder_id>/manifest.json` next to the cached
//! files `<file_id>.<ext>`.
//!
//! The manifest is the playlist: the playable items in Drive's listing order,
//! each with the size + last-modified the download HEAD reported (the change
//! detector — the listing has neither), plus when the folder was last synced
//! and the last error. A failed sync keeps the items (the last good playlist
//! keeps playing) and only records the error.

use std::path::Path;

use chrono::{DateTime, Utc};
use presenter_core::{PlainCopy, PlaybackItem, PlaybackItemKind, PlaybackPlaylist, PlaybackSong};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::drive::RemoteFile;

/// The manifest's file name inside a folder directory.
pub(crate) const MANIFEST_FILE: &str = "manifest.json";

/// The extension of the copy that every Chromium plays (#1188,
/// [`super::plain`]), beside the original `<file_id>.mp4`.
pub(crate) const COPY_EXT: &str = "plain.webm";

/// What a cached file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FileKind {
    Image,
    Video,
    /// A song (#1185).
    Audio,
}

impl FileKind {
    /// The kind of an item that is seen; `None` for a song.
    fn seen(self) -> Option<PlaybackItemKind> {
        match self {
            Self::Image => Some(PlaybackItemKind::Image),
            Self::Video => Some(PlaybackItemKind::Video),
            Self::Audio => None,
        }
    }
}

/// One cached, playable file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManifestItem {
    pub(crate) file_id: String,
    pub(crate) name: String,
    /// The MIME type from the Drive listing (served as `Content-Type`).
    pub(crate) mime: String,
    pub(crate) kind: FileKind,
    /// The cached file's extension (from [`playable`]).
    pub(crate) ext: String,
    pub(crate) size: Option<u64>,
    pub(crate) last_modified: Option<String>,
    /// `None` = not made yet, or not needed ([`Self::needs_copy`]).
    #[serde(default)]
    pub(crate) copy: Option<ItemCopy>,
}

/// What became of an item's copy (#1188).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ItemCopy {
    Ready {
        size: u64,
    },
    /// Tried again after `retry_at`, or at „Obnoviť". Without a time it would
    /// fail the same way again: only at „Obnoviť" or with a new file.
    Failed {
        streak: u32,
        retry_at: Option<DateTime<Utc>>,
        reason: String,
    },
}

impl ManifestItem {
    /// `true` for a file that only a browser with the licensed codecs plays.
    pub(crate) fn needs_copy(&self) -> bool {
        matches!(self.ext.as_str(), "mp4" | "m4a")
    }

    /// `true` when a copy should be made now.
    pub(crate) fn wants_copy(&self, now: DateTime<Utc>) -> bool {
        self.needs_copy()
            && match &self.copy {
                None => true,
                Some(ItemCopy::Ready { .. }) => false,
                Some(ItemCopy::Failed { retry_at, .. }) => {
                    retry_at.is_some_and(|retry_at| retry_at <= now)
                }
            }
    }

    pub(crate) fn copy_name(&self) -> String {
        format!("{}.{COPY_EXT}", self.file_id)
    }

    /// What the item keeps on the disk: itself and its copy.
    fn files(&self, retired_at: DateTime<Utc>) -> Vec<RetiredFile> {
        let itself = RetiredFile {
            file_id: self.file_id.clone(),
            ext: self.ext.clone(),
            mime: self.mime.clone(),
            size: self.size,
            last_modified: self.last_modified.clone(),
            retired_at,
        };
        let copy = match self.copy {
            Some(ItemCopy::Ready { size }) => Some(RetiredFile {
                ext: COPY_EXT.to_string(),
                mime: self.copy_mime().to_string(),
                size: Some(size),
                last_modified: None,
                ..itself.clone()
            }),
            _ => None,
        };
        std::iter::once(itself).chain(copy).collect()
    }

    pub(crate) fn file_names(&self) -> Vec<String> {
        let files = self.files(DateTime::UNIX_EPOCH);
        files.iter().map(RetiredFile::file_name).collect()
    }

    /// The bytes of the item and its copy.
    pub(crate) fn bytes(&self) -> u64 {
        let files = self.files(DateTime::UNIX_EPOCH);
        files.iter().filter_map(|file| file.size).sum()
    }

    pub(crate) fn copy_mime(&self) -> &'static str {
        match self.kind {
            FileKind::Audio => "audio/webm",
            FileKind::Image | FileKind::Video => "video/webm",
        }
    }

    /// The same file with the same bytes.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.file_id == other.file_id && version_token(self) == version_token(other)
    }

    /// The cached file's name: `<file_id>.<ext>`. Both parts are validated
    /// (`is_valid_drive_file_id` + the [`playable`] whitelist), so the name can
    /// never carry `/` or `..`.
    pub(crate) fn file_name(&self) -> String {
        format!("{}.{}", self.file_id, self.ext)
    }
}

/// The mirror state of one folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub(crate) folder_id: String,
    #[serde(default)]
    pub(crate) items: Vec<ManifestItem>,
    /// The last SUCCESSFUL listing (even if some files failed to download).
    #[serde(default)]
    pub(crate) synced_at: Option<DateTime<Utc>>,
    /// The last error (a failed listing, or files that failed to download).
    #[serde(default)]
    pub(crate) last_error: Option<String>,
    #[serde(default)]
    pub(crate) error_at: Option<DateTime<Utc>>,
    /// Files of the folder that the last syncs could not fetch.
    #[serde(default)]
    pub(crate) failures: Vec<FileFailure>,
    /// Files that left the folder: still on disk and still SERVED for
    /// [`RETIRE_GRACE_SECS`], because an output page refetches its playlist
    /// only every 60 s and would otherwise request a pruned file (a 404 on
    /// the broadcast page).
    #[serde(default)]
    pub(crate) retired: Vec<RetiredFile>,
}

/// How long a file that left the folder stays on disk and is served.
pub(crate) const RETIRE_GRACE_SECS: i64 = 300;

/// A cached file that left the folder (see [`Manifest::retired`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RetiredFile {
    pub(crate) file_id: String,
    pub(crate) ext: String,
    pub(crate) mime: String,
    pub(crate) size: Option<u64>,
    /// Kept so a file that comes back can be matched without a re-download.
    #[serde(default)]
    pub(crate) last_modified: Option<String>,
    pub(crate) retired_at: DateTime<Utc>,
}

impl RetiredFile {
    pub(crate) fn file_name(&self) -> String {
        format!("{}.{}", self.file_id, self.ext)
    }
}

/// The retired list after a sync: the previous retirees still inside their
/// grace period, plus the old items that left the new playlist (or changed
/// their cache name). A retiree that came back is not retired any more.
pub(crate) fn retire(
    old: &Manifest,
    items: &[ManifestItem],
    now: DateTime<Utc>,
) -> Vec<RetiredFile> {
    let current: Vec<String> = items.iter().flat_map(ManifestItem::file_names).collect();
    let still_in_grace = old
        .retired
        .iter()
        .filter(|r| (now - r.retired_at).num_seconds() < RETIRE_GRACE_SECS)
        .filter(|r| !current.contains(&r.file_name()))
        .cloned();
    let newly_retired = old
        .items
        .iter()
        .flat_map(|item| item.files(now))
        .filter(|file| !current.contains(&file.file_name()));
    let mut seen = std::collections::HashSet::new();
    still_in_grace
        .chain(newly_retired)
        .filter(|retired| seen.insert(retired.file_name()))
        .collect()
}

/// A file that keeps failing (HEAD or download): how many syncs in a row
/// failed, when it is tried again (exponential backoff — a file that always
/// fails is neither re-fetched nor logged on every pass) and why, in Slovak
/// for the editor's status line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileFailure {
    pub(crate) file_id: String,
    pub(crate) name: String,
    pub(crate) streak: u32,
    pub(crate) retry_at: DateTime<Utc>,
    pub(crate) reason: String,
}

/// The manifest's `last_error` for its failing files: how many, and the first
/// one's name + reason. `None` when nothing fails.
pub(crate) fn failure_summary(failures: &[FileFailure]) -> Option<String> {
    let first = failures.first()?;
    Some(format!(
        "{} súbor(ov) sa nepodarilo stiahnuť — {}: {}",
        failures.len(),
        first.name,
        first.reason
    ))
}

/// The item kind + cache extension of a playable MIME type, `None` for anything
/// the output page cannot play. Images are the formats every Chromium (OBS CEF
/// included) renders — not `image/*` wholesale: `image/heic` (iPhone photos)
/// does not render, and an `image/svg+xml` served from our origin could run
/// script when opened directly. Videos are `mp4` (H.264 in OBS) and `webm`;
/// `video/quicktime` does not play in Chromium (#843 research). Songs are what
/// it plays without a picture (#1185).
pub(crate) fn playable(mime: &str) -> Option<(FileKind, &'static str)> {
    let kind_ext = match mime {
        "image/jpeg" | "image/jpg" | "image/pjpeg" => (FileKind::Image, "jpg"),
        "image/png" => (FileKind::Image, "png"),
        "image/webp" => (FileKind::Image, "webp"),
        "image/gif" => (FileKind::Image, "gif"),
        "image/avif" => (FileKind::Image, "avif"),
        "image/bmp" => (FileKind::Image, "bmp"),
        "video/mp4" => (FileKind::Video, "mp4"),
        "video/webm" => (FileKind::Video, "webm"),
        "audio/mpeg" | "audio/mp3" => (FileKind::Audio, "mp3"),
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => (FileKind::Audio, "m4a"),
        "audio/ogg" => (FileKind::Audio, "ogg"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => (FileKind::Audio, "wav"),
        "audio/flac" | "audio/x-flac" => (FileKind::Audio, "flac"),
        _ => return None,
    };
    Some(kind_ext)
}

/// `true` when a cached file must be (re)downloaded: it is missing on disk,
/// the manifest has no record of it, or the HEAD reports a different size or
/// last-modified. A field the HEAD did not report is not compared.
pub(crate) fn needs_download(
    old: Option<&ManifestItem>,
    remote: &RemoteFile,
    cached: bool,
) -> bool {
    let Some(old) = old.filter(|_| cached) else {
        return true;
    };
    let size_changed = remote.size.is_some() && remote.size != old.size;
    let modified_changed =
        remote.last_modified.is_some() && remote.last_modified != old.last_modified;
    size_changed || modified_changed
}

/// A short cache-busting token for an item's URL (`?v=`): changes whenever the
/// cached bytes change (size or last-modified), so the output page's browser
/// cache never serves an old version of a replaced file.
pub(crate) fn version_token(item: &ManifestItem) -> String {
    let key = format!(
        "{}|{}",
        item.size.unwrap_or_default(),
        item.last_modified.as_deref().unwrap_or_default()
    );
    let mut hash = crate::state::stream_assets::sha256_hex(key.as_bytes());
    hash.truncate(12);
    hash
}

/// The id-addressed URL the output page loads an item from.
pub(crate) fn item_url(folder_id: &str, item: &ManifestItem) -> String {
    format!(
        "/stream/playback/{folder_id}/{}?v={}",
        item.file_id,
        version_token(item)
    )
}

/// What the API says of an item's copy.
fn copy_of(folder_id: &str, item: &ManifestItem) -> PlainCopy {
    if !item.needs_copy() {
        return PlainCopy::NotNeeded;
    }
    match &item.copy {
        None => PlainCopy::Making,
        Some(ItemCopy::Ready { .. }) => PlainCopy::Ready {
            url: format!(
                "/stream/playback/{folder_id}/{}/copy?v={}",
                item.file_id,
                version_token(item)
            ),
        },
        Some(ItemCopy::Failed { reason, .. }) => PlainCopy::Failed {
            reason: reason.clone(),
        },
    }
}

/// The API playlist of a folder (`items` = the given, already filtered list).
pub(crate) fn to_playlist(
    folder_id: &str,
    manifest: Option<&Manifest>,
    items: &[ManifestItem],
    syncing: bool,
) -> PlaybackPlaylist {
    PlaybackPlaylist {
        folder_id: folder_id.to_string(),
        items: items
            .iter()
            .filter_map(|item| {
                Some(PlaybackItem {
                    file_id: item.file_id.clone(),
                    kind: item.kind.seen()?,
                    name: item.name.clone(),
                    url: item_url(folder_id, item),
                    copy: copy_of(folder_id, item),
                })
            })
            .collect(),
        songs: items
            .iter()
            .filter(|item| item.kind == FileKind::Audio)
            .map(|item| PlaybackSong {
                file_id: item.file_id.clone(),
                name: item.name.clone(),
                url: item_url(folder_id, item),
                copy: copy_of(folder_id, item),
            })
            .collect(),
        synced_at: manifest.and_then(|m| m.synced_at),
        error: manifest.and_then(|m| m.last_error.clone()),
        syncing,
    }
}

/// Read a folder's manifest. `None` when there is none yet; a corrupt manifest
/// is logged and treated as none (the next sync rewrites it).
pub(crate) async fn read_manifest(dir: &Path) -> Option<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "playback: manifest unreadable");
            return None;
        }
    };
    match serde_json::from_slice::<Manifest>(&bytes) {
        Ok(manifest) => Some(manifest),
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "playback: manifest corrupt — resyncing");
            None
        }
    }
}

/// Write a folder's manifest atomically: a unique tmp file, flushed to disk
/// (`sync_all`, so a power cut never leaves an empty manifest behind the
/// rename), then renamed over the old one. The tmp file is removed when the
/// write or the rename fails.
pub(crate) async fn write_manifest(dir: &Path, manifest: &Manifest) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(manifest).map_err(std::io::Error::other)?;
    tokio::fs::create_dir_all(dir).await?;
    let tmp = dir.join(format!(".manifest-{}.tmp", uuid::Uuid::new_v4()));
    let result = match write_synced(&tmp, &json).await {
        Ok(()) => tokio::fs::rename(&tmp, dir.join(MANIFEST_FILE)).await,
        Err(err) => Err(err),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    result
}

async fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = tokio::fs::File::create(path).await?;
    file.write_all(bytes).await?;
    file.sync_all().await
}
