//! The background worker of the Drive mirror (#843): which folders the elements
//! name, when they are read, and what the pages are given of them. The worker owns
//! every write into the mirrored folders; the routes only read.

use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use chrono::Utc;
use presenter_core::{
    is_valid_drive_file_id, is_valid_drive_folder_id, parse_drive_folder_url, DriveFolder,
    PlaybackFiles, PlaybackPlaylist, PlaybackSource, StreamElementProps,
};
use presenter_kit::{ticker, worth_a_line};
use tokio::sync::watch;

use super::manifest::{
    read_manifest, small_name, to_playlist, write_manifest, ItemCopy, Manifest, ManifestItem,
    SMALL_MIME,
};
use super::sync::sync_folder;
use super::uploads::UPLOADED;
use super::{
    should_prune_unreferenced, should_sync, Budget, Mirrored, Playback, SyncTrigger, Version,
    SYNC_INTERVAL, TRIGGER_DEBOUNCE,
};

impl Playback {
    /// A pass at once, then every 5 min, after a change of the scenes and on a
    /// refresh (bursts debounced). `changes` is only a number, so nothing is
    /// queued while a pass spends minutes with a download.
    pub(crate) async fn keep_mirroring(self, mut changes: watch::Receiver<u64>) {
        let mut ticker = ticker(SYNC_INTERVAL);
        loop {
            let trigger = tokio::select! {
                _ = ticker.tick() => SyncTrigger::Periodic,
                () = self.sync.nudged() => SyncTrigger::Forced,
                changed = changes.changed() => match changed {
                    Ok(()) => SyncTrigger::ConfigChanged,
                    Err(_) => break,
                },
            };
            if trigger != SyncTrigger::Periodic {
                tokio::time::sleep(TRIGGER_DEBOUNCE).await;
                // The pass below covers the changes of the debounce window.
                changes.mark_unchanged();
            }
            self.look_into_drive(trigger).await;
            // Minutes of work: beside the next passes, not before them.
            let copies = self.clone();
            tokio::spawn(async move { copies.make_copies().await });
        }
    }

    /// One sync pass: every referenced folder (plus folders a refresh asked
    /// for), one at a time; then the mirrors no element uses any more are
    /// pruned (after a grace period).
    pub(super) async fn look_into_drive(&self, trigger: SyncTrigger) {
        let _pass = self.sync.lock_pass().await;
        let started = Instant::now();
        // Marks set BEFORE this pass (a refresh); one set while it runs belongs
        // to the next pass, which the refresh's nudge queues.
        let marked_before = self.sync.pending_snapshot();
        let (mut folders, complete) = self.referenced_playback_folders().await;
        for extra in self.sync.take_extras() {
            if !folders.iter().any(|f| f.id == extra.id) {
                folders.push(extra);
            }
        }
        let root = &self.root;
        let now = Utc::now();
        let mut due = Vec::new();
        for folder in &folders {
            let manifest = read_manifest(&root.join(&folder.id)).await;
            if should_sync(trigger, manifest.as_ref(), now) {
                due.push(folder.clone());
            }
        }
        self.sync.mark_pending(due.iter().map(|f| f.id.clone()));
        let mut budget = Budget {
            limit: self.sync.budget_limit(),
            used: mirror_bytes(root).await,
        };
        if !due.is_empty() {
            tracing::info!(
                trigger = trigger.as_str(),
                folders = folders.len(),
                due = due.len(),
                mirror_mib = budget.used / (1024 * 1024),
                budget_mib = budget.limit / (1024 * 1024),
                "playback: sync pass started"
            );
        }
        let force = trigger == SyncTrigger::Forced;
        for folder in &due {
            self.sync_playback_folder(root, folder, force, &mut budget)
                .await;
            self.sync.clear_pending(&folder.id);
        }
        if trigger == SyncTrigger::Forced {
            // A refresh mark this pass could not serve (its element was deleted
            // meanwhile) must not show "syncing" forever.
            for id in marked_before
                .iter()
                .filter(|id| !due.iter().any(|f| &f.id == *id))
            {
                self.sync.clear_pending(id);
            }
        }
        if complete {
            let keep: HashSet<String> = folders.iter().map(|f| f.id.clone()).collect();
            prune_unreferenced(root, &keep).await;
        }
        self.tidy_uploads().await;
        self.sync.tell_pass();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if due.is_empty() {
            tracing::debug!(
                trigger = trigger.as_str(),
                folders = folders.len(),
                elapsed_ms,
                "playback: nothing to sync"
            );
        } else {
            tracing::info!(
                trigger = trigger.as_str(),
                due = due.len(),
                elapsed_ms,
                "playback: sync pass finished"
            );
        }
    }

    /// Sync one folder and log the outcome (#484 gate on repeated failures).
    async fn sync_playback_folder(
        &self,
        root: &Path,
        folder: &DriveFolder,
        force: bool,
        budget: &mut Budget,
    ) {
        let dir = root.join(&folder.id);
        let started = Instant::now();
        match sync_folder(self.sync.client(), &dir, folder, force, budget).await {
            Ok((_, report)) => {
                let ended = self.sync.record_success(&folder.id);
                if ended > 0 {
                    tracing::info!(folder = %folder.id, failures = ended, "playback: folder sync recovered");
                }
                tracing::info!(
                    folder = %folder.id,
                    listed = report.listed,
                    items = report.items,
                    downloaded = report.downloaded,
                    kept = report.kept,
                    skipped = report.skipped,
                    failed = report.failed,
                    backed_off = report.backed_off,
                    pruned = report.pruned,
                    bytes = report.bytes,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    "playback: folder synced"
                );
            }
            Err(err) => {
                let streak = self.sync.record_failure(&folder.id);
                if worth_a_line(streak) {
                    tracing::warn!(folder = %folder.id, streak, error = %err, "playback: folder sync failed — the last good playlist keeps playing");
                } else {
                    tracing::debug!(folder = %folder.id, streak, error = %err, "playback: folder sync failed again");
                }
                record_sync_error(&dir, &folder.id, &err.to_string()).await;
            }
        }
    }

    /// The Drive folders named by playback elements of every scene, in every
    /// preset (#1022: a preset that is not on air keeps its mirror, so a
    /// switch plays at once). One per id; a `resourcekey` from any element
    /// naming it is kept. `complete` is `false` when the elements, or one of
    /// them, could not be read — the pass then prunes nothing, so a DB hiccup
    /// never deletes a mirror.
    async fn referenced_playback_folders(&self) -> (Vec<DriveFolder>, bool) {
        let elements = match self.repository.playback_elements().await {
            Ok(elements) => elements,
            Err(err) => {
                tracing::warn!(error = %err, "playback: cannot read the stream elements");
                return (Vec::new(), false);
            }
        };
        let mut folders: Vec<DriveFolder> = Vec::new();
        for props in elements.iter().flatten() {
            if let StreamElementProps::Playback { files, music, .. } = props {
                add_folder(&mut folders, files);
                add_folder(&mut folders, &music.files);
            }
        }
        (folders, elements.iter().all(Option::is_some))
    }

    /// The playlist of `folder` as cached right now (files missing on disk are
    /// left out, so the output never requests a 404).
    pub async fn playlist(&self, folder: &DriveFolder) -> PlaybackPlaylist {
        let dir = self.root.join(&folder.id);
        let manifest = read_manifest(&dir).await;
        let items = match manifest.as_ref() {
            Some(manifest) => present_items(&dir, &manifest.items).await,
            None => Vec::new(),
        };
        let syncing = self.sync.is_pending(&folder.id);
        to_playlist(&folder.id, manifest.as_ref(), &items, syncing)
    }

    /// The cached file + its MIME type for `/stream/playback/{folder}/{file}`,
    /// or what is beside it. `None` also for what is no id: no text of a client
    /// becomes a part of a path.
    pub async fn file(&self, folder_id: &str, file_id: &str, version: Version) -> Option<Mirrored> {
        let is_folder = folder_id == UPLOADED || is_valid_drive_folder_id(folder_id);
        if !is_folder || !is_valid_drive_file_id(file_id) {
            return None;
        }
        let dir = self.root.join(folder_id);
        let manifest = read_manifest(&dir).await?;
        let mirrored = |name: String, mime: &str| Mirrored {
            path: dir.join(name),
            mime: mime.to_string(),
        };
        if let Some(item) = manifest.items.iter().find(|item| item.file_id == file_id) {
            match (version, &item.copy) {
                (Version::Itself, _) => {
                    return Some(mirrored(item.file_name(), &item.mime));
                }
                (Version::Copy, Some(ItemCopy::Ready { .. })) => {
                    return Some(mirrored(item.copy_name(), item.copy_mime()));
                }
                (Version::Small, _) if item.small.is_some() => {
                    return Some(mirrored(small_name(file_id), SMALL_MIME));
                }
                // The copy of the version before is among the retired files.
                _ => {}
            }
        }
        // A file that just left the folder is still served for its grace
        // period: an output's playlist can be up to 60 s old.
        let retired = manifest
            .retired
            .iter()
            .find(|retired| retired.file_id == file_id && Version::of(&retired.ext) == version)?;
        Some(mirrored(retired.file_name(), &retired.mime))
    }

    /// „Obnoviť": queue a full pass now. `extra` (the editor's link) is synced
    /// even before a saved element names it. The folders show `syncing` at
    /// once.
    pub async fn refresh(&self, extra: Option<DriveFolder>) {
        let mut ids = Vec::new();
        if let Some(folder) = extra {
            ids.push(folder.id.clone());
            self.sync.add_extra(folder);
        }
        let (folders, _) = self.referenced_playback_folders().await;
        ids.extend(folders.into_iter().map(|f| f.id));
        tracing::info!(folders = ids.len(), "playback: refresh requested");
        self.sync.mark_pending(ids);
        self.sync.nudge();
    }
}

/// Add the folder that is played (skipping empty / unparseable links; the first
/// `resourcekey` seen for an id wins).
fn add_folder(folders: &mut Vec<DriveFolder>, files: &PlaybackFiles) {
    if files.source != PlaybackSource::Drive || files.source_url.trim().is_empty() {
        return;
    }
    let folder = match parse_drive_folder_url(&files.source_url) {
        Ok(folder) => folder,
        Err(err) => {
            tracing::debug!(error = %err, "playback: element link is not a Drive folder");
            return;
        }
    };
    match folders.iter_mut().find(|f| f.id == folder.id) {
        Some(existing) => {
            if existing.resource_key.is_none() {
                existing.resource_key = folder.resource_key;
            }
        }
        None => folders.push(folder),
    }
}

/// Cached bytes of the whole mirror (every folder's manifest sizes) — the
/// starting point of a pass's byte budget.
pub(super) async fn mirror_bytes(root: &Path) -> u64 {
    let Ok(mut entries) = tokio::fs::read_dir(root).await else {
        return 0;
    };
    let mut total: u64 = 0;
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !entry.file_type().await.is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if let Some(manifest) = read_manifest(&entry.path()).await {
            let playing = manifest
                .items
                .iter()
                .map(ManifestItem::bytes)
                .fold(0, u64::saturating_add);
            let retired = manifest
                .retired
                .iter()
                .filter_map(|r| r.size)
                .fold(0, u64::saturating_add);
            total = total.saturating_add(playing).saturating_add(retired);
        }
    }
    total
}

/// The manifest items whose cached file exists. A missing file is logged at
/// DEBUG only: every playlist GET (each output every 60 s, the editor every
/// 2 s) passes here, and the next sync sees the file missing and downloads it
/// again with an INFO line (#484 log-flood rule).
pub(super) async fn present_items(dir: &Path, items: &[ManifestItem]) -> Vec<ManifestItem> {
    let mut present = Vec::with_capacity(items.len());
    for item in items {
        if tokio::fs::metadata(dir.join(item.file_name()))
            .await
            .is_ok()
        {
            present.push(item.clone());
        } else {
            tracing::debug!(dir = %dir.display(), file = %item.file_name(), "playback: cached file missing — left out of the playlist");
        }
    }
    present
}

/// Record a failed sync in the folder's manifest; the items stay.
async fn record_sync_error(dir: &Path, folder_id: &str, message: &str) {
    let mut manifest = read_manifest(dir).await.unwrap_or_else(|| Manifest {
        folder_id: folder_id.to_string(),
        ..Manifest::default()
    });
    manifest.last_error = Some(message.to_string());
    manifest.error_at = Some(Utc::now());
    if let Err(err) = write_manifest(dir, &manifest).await {
        tracing::warn!(dir = %dir.display(), error = %err, "playback: cannot record the sync error");
    }
}

/// Delete the mirror of every folder no element (and no recent refresh)
/// names, once its grace period is over.
async fn prune_unreferenced(root: &Path, keep: &HashSet<String>) {
    let mut entries = match tokio::fs::read_dir(root).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
        Err(err) => {
            tracing::warn!(dir = %root.display(), error = %err, "playback: cannot list the mirror root");
            return;
        }
    };
    let now = Utc::now();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if keep.contains(&name) || !is_valid_drive_folder_id(&name) {
            continue;
        }
        let is_dir = entry.file_type().await.is_ok_and(|t| t.is_dir());
        if !is_dir {
            continue;
        }
        let manifest = read_manifest(&entry.path()).await;
        if !should_prune_unreferenced(manifest.as_ref(), now) {
            continue;
        }
        match tokio::fs::remove_dir_all(entry.path()).await {
            Ok(()) => {
                tracing::info!(folder = %name, "playback: removed the mirror of a folder no element uses");
            }
            Err(err) => {
                tracing::warn!(folder = %name, error = %err, "playback: cannot remove an unused mirror");
            }
        }
    }
}
