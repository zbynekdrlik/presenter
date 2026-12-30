//! Which files of the Playback mirror get the copy that every Chromium plays
//! (#1188): one after another, the smallest first, beside the sync worker and
//! never two at a time.
//!
//! The folder's manifest says what became of each copy. Only the end of a
//! conversion writes it, under the lock of whoever else writes that folder: a
//! pass, or the uploads. When a pass brings another
//! version of the file or takes it away, its conversion is given up. A copy that
//! could not be made is tried again after the same growing pause a failed
//! download has; one that took too long only when somebody asks for it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::Utc;
use presenter_core::is_valid_drive_folder_id;
use presenter_kit::worth_a_line;

use super::manifest::{
    read_manifest, read_stored_manifest, write_manifest, ItemCopy, ManifestItem,
};
use super::plain::NoCopy;
use super::sync::remove_quietly;
use super::uploads::UPLOADED;
use super::worker::mirror_bytes;
use super::{retry_backoff, Budget, Playback};

/// A copy that is being written. The sync's pruning leaves dot files alone.
const UNFINISHED: &str = ".copy-";

/// One file that wants a copy.
struct Job {
    dir: PathBuf,
    item: ManifestItem,
}

impl Playback {
    /// Make every copy the mirror lacks. Called after each pass; while one call is
    /// still at work the next one has nothing to do.
    pub(super) async fn make_copies(&self) {
        let Some(_only) = self.sync.try_lock_copies() else {
            return;
        };
        let root = &self.root;
        for dir in folders(root).await {
            sweep_unfinished(&dir).await;
        }
        while let Some(job) = next_job(root).await {
            let unfinished = job
                .dir
                .join(format!("{UNFINISHED}{}.tmp", uuid::Uuid::new_v4()));
            let started = Instant::now();
            tracing::info!(file_id = %job.item.file_id, name = %job.item.name, "playback: making the copy without licensed codecs");
            let made = tokio::select! {
                made = self.make_copy(root, &job, &unfinished) => Some(made),
                () = self.is_gone(&job) => None,
            };
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let kept = match made {
                Some(made) => self.keep_copy(&job, &unfinished, made, elapsed_ms).await,
                None => {
                    tracing::info!(file_id = %job.item.file_id, elapsed_ms, "playback: the file is another one now, its copy is given up");
                    Ok(())
                }
            };
            remove_quietly(&unfinished).await;
            if let Err(err) = kept {
                // Not written down, so the same job would come again at once.
                tracing::warn!(dir = %job.dir.display(), error = %err, "playback: cannot record a copy — next try after the next pass");
                return;
            }
        }
    }

    /// Resolves when the mirror does not have the job's file any more.
    async fn is_gone(&self, job: &Job) {
        loop {
            let next_pass = self.sync.next_pass();
            let manifest = read_manifest(&job.dir).await.unwrap_or_default();
            if !manifest.items.iter().any(|item| item.is_same(&job.item)) {
                return;
            }
            next_pass.await;
        }
    }

    async fn make_copy(&self, root: &Path, job: &Job, to: &Path) -> Result<u64, NoCopy> {
        // The copy is about as large as its original.
        let size = job.item.size.unwrap_or_default();
        let has_room = if job.item.only_copy {
            size <= self.room_for_uploads().await
        } else {
            let budget = Budget {
                limit: self.sync.budget_limit(),
                used: mirror_bytes(root).await,
            };
            budget.has_room_for_a_copy(size)
        };
        if !has_room {
            return Err(NoCopy::NoRoom);
        }
        let from = job.dir.join(job.item.file_name());
        let converter = self.sync.converter();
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
        let _held = if self.uploads.is_list_of(&job.dir) {
            self.uploads.lock_list().await
        } else {
            self.sync.lock_pass().await
        };
        let Some(mut manifest) = read_stored_manifest(&job.dir).await? else {
            return Ok(()); // the folder is not mirrored any more
        };
        // A folder can name one file twice.
        let mut named = manifest.items.iter_mut();
        let named: Vec<_> = named.by_ref().filter(|it| it.is_same(&job.item)).collect();
        if named.is_empty() {
            return Ok(()); // another file came in this moment
        }
        let item = &job.item;
        let made = match made {
            Ok(size) => tokio::fs::rename(unfinished, job.dir.join(item.copy_name()))
                .await
                .map(|()| size)
                .map_err(|err| NoCopy::Disk(err.to_string())),
            Err(why) => Err(why),
        };
        let copy = match made {
            Ok(size) => {
                tracing::info!(file_id = %item.file_id, name = %item.name, bytes = size, elapsed_ms, "playback: copy made");
                ItemCopy::Ready { size }
            }
            Err(why) => failed(item, &why),
        };
        for item in named {
            item.copy = Some(copy.clone());
        }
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
        tracing::warn!(file_id = %item.file_id, name = %item.name, streak, error = ?why, "playback: no copy could be made");
    } else {
        tracing::debug!(file_id = %item.file_id, streak, error = ?why, "playback: again no copy could be made");
    }
    ItemCopy::Failed {
        streak,
        retry_at: (*why != NoCopy::TooLong).then(|| Utc::now() + retry_backoff(streak)),
        reason: why.to_string(),
    }
}

/// A file that wants a copy and is on the disk: first one that nothing plays
/// without it, then the smallest, so that a song does not wait for a film of two
/// hours.
async fn next_job(root: &Path) -> Option<Job> {
    let now = Utc::now();
    let mut jobs = Vec::new();
    for dir in folders(root).await {
        let Some(manifest) = read_manifest(&dir).await else {
            continue;
        };
        for item in manifest.items {
            let on_disk = async |name: String| {
                let found = tokio::fs::metadata(dir.join(name)).await;
                found.ok().map(|file| file.len())
            };
            let broken = match item.copy {
                Some(ItemCopy::Ready { size }) => on_disk(item.copy_name()).await != Some(size),
                _ => false,
            };
            if (broken || item.wants_copy(now)) && on_disk(item.file_name()).await.is_some() {
                let dir = dir.clone();
                jobs.push(Job { dir, item });
            }
        }
    }
    let turn = |job: &Job| (!job.item.only_copy, job.item.size);
    jobs.into_iter().min_by_key(turn)
}

/// The mirrored folders and the uploads, in a fixed order.
async fn folders(root: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(root).await else {
        return all;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if name == UPLOADED || is_valid_drive_folder_id(&name.to_string_lossy()) {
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
