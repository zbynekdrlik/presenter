//! The on-disk record of one mirrored Drive folder (#843):
//! `<stream-assets>/playback/<folder_id>/manifest.json` next to the cached
//! files `<file_id>.<ext>`. The folder of the uploaded files (#1202) has the same.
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
pub(super) const MANIFEST_FILE: &str = "manifest.json";

/// The extension of the copy that every Chromium plays (#1188,
/// [`super::plain`]), beside the original `<file_id>.mp4`.
pub(super) const COPY_EXT: &str = "plain.webm";
/// The extension of the small picture for the editor's list (#1202).
pub(super) const SMALL_EXT: &str = "small.jpg";
pub(super) const SMALL_MIME: &str = "image/jpeg";

pub(super) fn small_name(file_id: &str) -> String {
    format!("{file_id}.{SMALL_EXT}")
}

/// What a cached file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FileKind {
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
pub(super) struct ManifestItem {
    pub(super) file_id: String,
    pub(super) name: String,
    /// The MIME type from the Drive listing (served as `Content-Type`).
    pub(super) mime: String,
    pub(super) kind: FileKind,
    /// The cached file's extension (from [`playable`]).
    pub(super) ext: String,
    pub(super) size: Option<u64>,
    pub(super) last_modified: Option<String>,
    /// `None` = not made yet, or not needed ([`Self::needs_copy`]).
    #[serde(default)]
    pub(super) copy: Option<ItemCopy>,
    /// A film that no Chromium plays, with the licensed codecs or without (#1202:
    /// HEVC, as an iPhone films). Every page plays its copy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) only_copy: bool,
    /// The size of its small picture, when it has one: only an uploaded photograph
    /// or film (#1202).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) small: Option<u64>,
    /// Of an uploaded file: since when no element names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) unused_since: Option<DateTime<Utc>>,
}

/// What became of an item's copy (#1188).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum ItemCopy {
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
    pub(super) fn needs_copy(&self) -> bool {
        matches!(self.ext.as_str(), "mp4" | "m4a" | "mov")
    }

    /// `true` when a copy should be made now.
    pub(super) fn wants_copy(&self, now: DateTime<Utc>) -> bool {
        self.needs_copy()
            && match &self.copy {
                None => true,
                Some(ItemCopy::Ready { .. }) => false,
                Some(ItemCopy::Failed { retry_at, .. }) => {
                    retry_at.is_some_and(|retry_at| retry_at <= now)
                }
            }
    }

    pub(super) fn copy_name(&self) -> String {
        format!("{}.{COPY_EXT}", self.file_id)
    }

    /// What the item keeps on the disk: itself, its copy and its small picture.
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
        let small = self.small.map(|size| RetiredFile {
            ext: SMALL_EXT.to_string(),
            mime: SMALL_MIME.to_string(),
            size: Some(size),
            last_modified: None,
            ..itself.clone()
        });
        let beside = copy.into_iter().chain(small);
        std::iter::once(itself).chain(beside).collect()
    }

    pub(super) fn file_names(&self) -> Vec<String> {
        let files = self.files(DateTime::UNIX_EPOCH);
        files.iter().map(RetiredFile::file_name).collect()
    }

    /// The bytes of all of them.
    pub(super) fn bytes(&self) -> u64 {
        let files = self.files(DateTime::UNIX_EPOCH);
        files.iter().filter_map(|file| file.size).sum()
    }

    pub(super) fn copy_mime(&self) -> &'static str {
        match self.kind {
            FileKind::Audio => "audio/webm",
            FileKind::Image | FileKind::Video => "video/webm",
        }
    }

    /// The same file with the same bytes.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.file_id == other.file_id && version_token(self) == version_token(other)
    }

    /// The cached file's name: `<file_id>.<ext>`. Both parts are validated
    /// (`is_valid_drive_file_id` + the [`playable`] whitelist), so the name can
    /// never carry `/` or `..`.
    pub(super) fn file_name(&self) -> String {
        format!("{}.{}", self.file_id, self.ext)
    }
}

/// The mirror state of one folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Manifest {
    pub(super) folder_id: String,
    #[serde(default)]
    pub(super) items: Vec<ManifestItem>,
    /// The last SUCCESSFUL listing (even if some files failed to download).
    #[serde(default)]
    pub(super) synced_at: Option<DateTime<Utc>>,
    /// The last error (a failed listing, or files that failed to download).
    #[serde(default)]
    pub(super) last_error: Option<String>,
    #[serde(default)]
    pub(super) error_at: Option<DateTime<Utc>>,
    /// Files of the folder that the last syncs could not fetch.
    #[serde(default)]
    pub(super) failures: Vec<FileFailure>,
    /// Files that left the folder: still on disk and still SERVED for
    /// [`RETIRE_GRACE_SECS`], because an output page refetches its playlist
    /// only every 60 s and would otherwise request a pruned file (a 404 on
    /// the broadcast page).
    #[serde(default)]
    pub(super) retired: Vec<RetiredFile>,
}

/// How long a file that left the folder stays on disk and is served.
pub(super) const RETIRE_GRACE_SECS: i64 = 300;

/// A cached file that left the folder (see [`Manifest::retired`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RetiredFile {
    pub(super) file_id: String,
    pub(super) ext: String,
    pub(super) mime: String,
    pub(super) size: Option<u64>,
    /// Kept so a file that comes back can be matched without a re-download.
    #[serde(default)]
    pub(super) last_modified: Option<String>,
    pub(super) retired_at: DateTime<Utc>,
}

impl RetiredFile {
    pub(super) fn file_name(&self) -> String {
        format!("{}.{}", self.file_id, self.ext)
    }
}

/// The retired list after a sync: the previous retirees still inside their
/// grace period, plus the old items that left the new playlist (or changed
/// their cache name). A retiree that came back is not retired any more.
pub(super) fn retire(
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
pub(super) struct FileFailure {
    pub(super) file_id: String,
    pub(super) name: String,
    pub(super) streak: u32,
    pub(super) retry_at: DateTime<Utc>,
    pub(super) reason: String,
}

/// The manifest's `last_error` for its failing files: how many, and the first
/// one's name + reason. `None` when nothing fails.
pub(super) fn failure_summary(failures: &[FileFailure]) -> Option<String> {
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
pub(super) fn playable(mime: &str) -> Option<(FileKind, &'static str)> {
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
pub(super) fn needs_download(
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
pub(super) fn version_token(item: &ManifestItem) -> String {
    let key = format!(
        "{}|{}",
        item.size.unwrap_or_default(),
        item.last_modified.as_deref().unwrap_or_default()
    );
    let mut hash = presenter_kit::sha256_hex(key.as_bytes());
    hash.truncate(12);
    hash
}

/// The id-addressed URL the output page loads an item from. Empty when only its
/// copy can be played ([`PlainCopy::address`]).
pub(super) fn item_url(folder_id: &str, item: &ManifestItem) -> String {
    if item.only_copy {
        return String::new();
    }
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
pub(super) fn to_playlist(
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
                    small: item
                        .small
                        .map(|_| format!("/stream/playback/{folder_id}/{}/small", item.file_id)),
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

/// Read a folder's manifest. `None` when there is none yet; one that cannot be
/// read is logged and treated as none (the next sync rewrites it).
pub(super) async fn read_manifest(dir: &Path) -> Option<Manifest> {
    read_stored_manifest(dir).await.unwrap_or_else(|err| {
        tracing::warn!(dir = %dir.display(), error = %err, "playback: manifest unreadable");
        None
    })
}

/// The same for who must not take one that cannot be read for none.
pub(super) async fn read_stored_manifest(dir: &Path) -> std::io::Result<Option<Manifest>> {
    let bytes = match tokio::fs::read(dir.join(MANIFEST_FILE)).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Write a folder's manifest atomically: a unique tmp file, flushed to disk
/// (`sync_all`, so a power cut never leaves an empty manifest behind the
/// rename), then renamed over the old one. The tmp file is removed when the
/// write or the rename fails.
pub(super) async fn write_manifest(dir: &Path, manifest: &Manifest) -> std::io::Result<()> {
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
