//! Which files of the Playback mirror get the copy that every Chromium plays
//! (#1188): one after another, beside the sync worker and never two at a time.
//!
//! The mirror's manifest says what became of each copy. Only the end of a
//! conversion writes it, under the lock of a pass: a pass that ran meanwhile may
//! have brought a new version of the file, and then the finished copy is thrown
//! away. A copy that could not be made is tried again after the same growing
//! pause a failed download has.

use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::Utc;
use presenter_core::is_valid_drive_folder_id;
use presenter_kit::worth_a_line;

use super::stream_playback::mirror_bytes;
use super::AppState;
use crate::playback::manifest::{
    read_manifest, version_token, write_manifest, ItemCopy, ManifestItem,
};
use crate::playback::plain::NoCopy;
use crate::playback::retry_backoff;
use crate::playback::sync::remove_quietly;

/// A copy that is being written. The sync's pruning leaves dot files alone.
const UNFINISHED: &str = ".copy-";
const MIB: u64 = 1024 * 1024;

/// One file that wants a copy.
struct Job {
    dir: PathBuf,
    item: ManifestItem,
}

impl AppState {
    /// Make every copy the mirror lacks. Called after each pass; while one call is
    /// still at work the next one has nothing to do.
    pub(crate) async fn make_playback_copies(&self) {
        let Some(_only) = self.playback.try_lock_copies() else {
            return;
        };
        let root = self.playback_dir();
        for dir in folders(&root).await {
            sweep_unfinished(&dir).await;
        }
        while let Some(job) = next_job(&root).await {
            let unfinished = job
                .dir
                .join(format!("{UNFINISHED}{}.tmp", uuid::Uuid::new_v4()));
            let started = Instant::now();
            tracing::info!(file_id = %job.item.file_id, name = %job.item.name, "playback: making the copy without licensed codecs");
            let made = self.make_copy(&root, &job, &unfinished).await;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let kept = self.keep_copy(&job, &unfinished, made, elapsed_ms).await;
            remove_quietly(&unfinished).await;
            if let Err(err) = kept {
                // Not written down, so the same job would come again at once.
                tracing::warn!(dir = %job.dir.display(), error = %err, "playback: cannot record a copy — next try after the next pass");
                return;
            }
        }
    }

    async fn make_copy(&self, root: &Path, job: &Job, to: &Path) -> Result<u64, NoCopy> {
        let limit = self.playback.budget_limit();
        // The copy is about as large as its original.
        let wanted = mirror_bytes(root)
            .await
            .saturating_add(job.item.size.unwrap_or_default());
        if wanted > limit {
            return Err(NoCopy::NoRoom {
                limit_mib: limit / MIB,
            });
        }
        let from = job.dir.join(job.item.file_name());
        let converter = self.playback.converter();
        converter.make(&from, to, job.item.kind).await
    }

    /// Put the finished copy beside its original and write down what became of it.
    async fn keep_copy(
        &self,
        job: &Job,
        unfinished: &Path,
        made: Result<u64, NoCopy>,
        elapsed_ms: u64,
    ) -> std::io::Result<()> {
        let _pass = self.playback.lock_pass().await;
        let Some(mut manifest) = read_manifest(&job.dir).await else {
            return Ok(()); // the folder is not mirrored any more
        };
        let version = version_token(&job.item);
        let Some(item) = manifest
            .items
            .iter_mut()
            .find(|item| item.file_id == job.item.file_id && version_token(item) == version)
        else {
            tracing::info!(file_id = %job.item.file_id, "playback: the file changed while its copy was made");
            return Ok(());
        };
        let made = match made {
            Ok(size) => tokio::fs::rename(unfinished, job.dir.join(item.copy_name()))
                .await
                .map(|()| size)
                .map_err(|err| NoCopy::Disk(err.to_string())),
            Err(why) => Err(why),
        };
        item.copy = Some(match made {
            Ok(size) => {
                tracing::info!(file_id = %item.file_id, name = %item.name, bytes = size, elapsed_ms, "playback: copy made");
                ItemCopy::Ready { size }
            }
            Err(why) => failed(item, &why),
        });
        write_manifest(&job.dir, &manifest).await
    }
}

fn failed(item: &ManifestItem, why: &NoCopy) -> ItemCopy {
    let before = match &item.copy {
        Some(ItemCopy::Failed { streak, .. }) => *streak,
        _ => 0,
    };
    let streak = before.saturating_add(1);
    if worth_a_line(streak) {
        tracing::warn!(file_id = %item.file_id, name = %item.name, streak, error = %why, "playback: no copy could be made");
    } else {
        tracing::debug!(file_id = %item.file_id, streak, error = %why, "playback: again no copy could be made");
    }
    ItemCopy::Failed {
        streak,
        retry_at: Utc::now() + retry_backoff(streak),
        reason: why.to_string(),
    }
}

/// The first file that wants a copy and is on the disk.
async fn next_job(root: &Path) -> Option<Job> {
    let now = Utc::now();
    for dir in folders(root).await {
        let Some(manifest) = read_manifest(&dir).await else {
            continue;
        };
        for item in manifest.items {
            let is_there = async |name: String| {
                let found = tokio::fs::try_exists(dir.join(name)).await;
                found.unwrap_or(false)
            };
            let lost = matches!(item.copy, Some(ItemCopy::Ready { .. }))
                && !is_there(item.copy_name()).await;
            if (lost || item.wants_copy(now)) && is_there(item.file_name()).await {
                return Some(Job { dir, item });
            }
        }
    }
    None
}

/// The mirrored folders, in a fixed order.
async fn folders(root: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(root).await else {
        return all;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if is_valid_drive_folder_id(&entry.file_name().to_string_lossy()) {
            all.push(entry.path());
        }
    }
    all.sort();
    all
}

/// Remove what a server that was stopped in the middle left behind.
async fn sweep_unfinished(dir: &Path) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if entry.file_name().to_string_lossy().starts_with(UNFINISHED) {
            remove_quietly(&entry.path()).await;
        }
    }
}
