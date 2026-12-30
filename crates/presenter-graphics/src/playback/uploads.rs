//! Files that somebody sent for Playback (#1202): one more folder of its store,
//! with the same list beside them as a mirrored folder of Drive has.
//!
//! A file comes in pieces, because one request through the tunnel may have 100 MB
//! at most and a film has more. Until all of it is here it is a dot file that no
//! list names. A piece that comes again changes nothing, so a page whose answer
//! was lost sends it once more.
//!
//! It is called by the beginning of the sha256 of its kind and content: the same
//! file sent twice lies here once, and an address never changes what it gives.
//!
//! An element holds the ids of its files. What no element of any preset names is
//! deleted after [`KEPT_UNUSED`], so that a page with an unsaved element, and a
//! database that was put back, still find it. The list of this folder is the only
//! record of the names; one that cannot be read is never written over.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context;
use chrono::{TimeDelta, Utc};
use presenter_api::stream::files::{Arrived, NewUpload};
use presenter_core::{
    PlaybackPart, PlaybackPlaylist, StreamElementProps, StreamValidationError, UPLOAD_ID_LEN,
};
use presenter_kit::{to_the_end, Refusal, Sha256InPieces};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use uuid::Uuid;

use super::manifest::{
    playable, read_stored_manifest, small_name, to_playlist, write_manifest, FileKind, ItemCopy,
    Manifest, ManifestItem,
};
use super::sync::remove_quietly;
use super::worker::{mirror_bytes, present_items};
use super::Playback;
use crate::drive::MAX_FILE_BYTES;
use crate::kinds;

/// The folder. No folder of Drive has so short an id.
pub(super) const UPLOADED: &str = "uploaded";

/// How long a file stays that no element names.
const KEPT_UNUSED: TimeDelta = TimeDelta::days(30);
/// The same when there is no room for a new one.
const KEPT_WITHOUT_ROOM: TimeDelta = TimeDelta::hours(1);
/// An upload that nobody goes on with.
const IDLE: Duration = Duration::from_secs(3600);

/// A name is only shown.
const LONGEST_NAME: usize = 200;

/// The uploads that are under way, and who may write the list.
#[derive(Clone)]
pub(super) struct Uploads {
    folder: PathBuf,
    under_way: Arc<Mutex<HashMap<Uuid, UnderWay>>>,
    list: Arc<tokio::sync::Mutex<()>>,
}

struct UnderWay {
    size: u64,
    /// One piece after another.
    upload: Arc<tokio::sync::Mutex<Upload>>,
}

struct Upload {
    name: String,
    size: u64,
    part: PlaybackPart,
    /// Where its pieces are.
    half: PathBuf,
    arrived: u64,
    /// Of what arrived.
    content: Sha256InPieces,
    /// Known since the first piece.
    kind: Option<Kind>,
    /// It is stored. Kept for a while for a page that did not hear it.
    file_id: Option<String>,
    touched: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kind {
    mime: &'static str,
    kind: FileKind,
    ext: &'static str,
}

impl Uploads {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            folder: root.join(UPLOADED),
            under_way: Arc::default(),
            list: Arc::default(),
        }
    }

    pub(super) fn is_list_of(&self, folder: &Path) -> bool {
        folder == self.folder
    }

    /// Hold while writing the list, and while storing an element that names files of it.
    pub(super) async fn lock_list(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.list.lock().await
    }

    /// Never held across an `.await`; every change is one insert or remove.
    fn under_way(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, UnderWay>> {
        let map = self.under_way.lock();
        map.unwrap_or_else(PoisonError::into_inner)
    }

    fn half_of(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{HALF}{id}"))
    }

    /// The bytes that are promised to uploads under way.
    fn promised(&self) -> u64 {
        let promised = |one: &UnderWay| match one.upload.try_lock() {
            // It is among the stored ones.
            Ok(upload) if upload.file_id.is_some() => 0,
            _ => one.size,
        };
        self.under_way().values().map(promised).sum()
    }

    fn find(&self, id: Uuid) -> anyhow::Result<Arc<tokio::sync::Mutex<Upload>>> {
        let found = self.under_way().get(&id).map(|one| Arc::clone(&one.upload));
        Ok(found.ok_or_else(broken_off)?)
    }

    /// Forget the uploads that nobody goes on with, and delete halves that belong
    /// to none, also those of a server that was stopped.
    async fn sweep(&self, idle: Duration) {
        self.under_way().retain(|id, one| {
            let is_idle = |upload: &Upload| upload.touched.elapsed() >= idle;
            // Locked: a piece is being written.
            let goes = one.upload.try_lock().is_ok_and(|upload| is_idle(&upload));
            if goes {
                tracing::info!(%id, "playback: an upload is forgotten");
            }
            !goes
        });
        let Ok(mut entries) = tokio::fs::read_dir(&self.folder).await else {
            return; // nothing was ever sent
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_prefix(HALF);
            let id = id.map(|id| id.strip_suffix(SMALL).unwrap_or(id));
            let Some(id) = id.and_then(|id| id.parse().ok()) else {
                continue;
            };
            if !self.under_way().contains_key(&id) {
                remove_quietly(&entry.path()).await;
            }
        }
    }
}

const HALF: &str = ".upload-";
/// After the name of a half: its small picture while it is being made.
const SMALL: &str = ".small";

impl Upload {
    async fn take(&mut self, piece: &[u8]) -> anyhow::Result<()> {
        let end = self.arrived + piece.len() as u64;
        if end > self.size {
            let detail = format!("{end} bytes of {}", self.size);
            let words = "Súbor sa počas nahrávania zmenil, nahraj ho znova";
            return Err(Refusal::unfit(words).because(detail).into());
        }
        if self.kind.is_none() {
            let kind = kind_of(piece, self.part)?;
            self.content.take(kind.ext.as_bytes());
            self.kind = Some(kind);
        }
        let mut to_write = tokio::fs::OpenOptions::new();
        let mut file = match to_write.write(true).open(&self.half).await {
            // Stopped, or swept away.
            Err(err) if err.kind() == ErrorKind::NotFound => return Err(broken_off().into()),
            file => file.context("opening an upload")?,
        };
        // What an earlier try wrote after it is written over.
        let written = async {
            file.seek(SeekFrom::Start(self.arrived)).await?;
            file.write_all(piece).await?;
            file.flush().await
        };
        match written.await {
            Err(err) if err.kind() == ErrorKind::StorageFull => {
                return Err(Refusal::unfit("Na disku servera nie je miesto").into());
            }
            written => written.context("writing an upload")?,
        }
        self.content.take(piece);
        self.arrived = end;
        Ok(())
    }

    fn how_far(&self) -> Arrived {
        Arrived {
            bytes: self.arrived,
            file_id: self.file_id.clone(),
        }
    }
}

fn broken_off() -> Refusal {
    Refusal::not_there("Nahrávanie sa prerušilo, nahraj súbor znova")
}

/// What the file is, when this part of the element plays it.
fn kind_of(beginning: &[u8], part: PlaybackPart) -> Result<Kind, Refusal> {
    let mime = kinds::mime_of(beginning);
    let is_song = mime.is_some_and(|mime| mime.starts_with("audio/"));
    let mime = match (mime, part) {
        // Many programs write a song as an MP4 without a picture; of a film the
        // music is what is heard of it.
        (Some("video/mp4"), PlaybackPart::Songs) => Some("audio/mp4"),
        (mime, _) => mime,
    };
    let known = match mime {
        // As iPhones film. Chromium plays it as it plays an MP4.
        Some("video/quicktime") => Some((FileKind::Video, "mov")),
        mime => mime.and_then(playable),
    };
    if let (Some(mime), Some((kind, ext))) = (mime, known) {
        if (kind == FileKind::Audio) == (part == PlaybackPart::Songs) {
            return Ok(Kind { mime, kind, ext });
        }
    }
    let is_heic = mime == Some("image/heic");
    let is_mkv = mime == Some("video/x-matroska");
    let words = match part {
        PlaybackPart::Pictures if is_song => "Toto je skladba, patrí do časti Hudba",
        PlaybackPart::Pictures if is_heic => {
            "Fotku vo formáte HEIC prehliadač neukáže, ulož ju ako JPEG"
        }
        PlaybackPart::Pictures if is_mkv => {
            "Film vo formáte MKV prehliadač neprehrá, ulož ho ako MP4"
        }
        PlaybackPart::Pictures => {
            "Toto nie je fotka ani film, ktorý sa dá prehrať. Fotka má byť JPEG, PNG, WebP, \
             GIF, AVIF alebo BMP, film MP4, MOV alebo WebM"
        }
        PlaybackPart::Songs => {
            "Toto nie je skladba, ktorá sa dá prehrať. Má byť MP3, M4A, OGG, WAV alebo FLAC"
        }
    };
    let detail = format!("{mime:?} for {part:?}");
    Err(Refusal::unfit(words).because(detail))
}

/// `1,5 GB`, `350 MB`
fn size_in_words(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes < 1000 * MB {
        return format!("{} MB", bytes.div_ceil(MB));
    }
    let tenths = (bytes * 10).div_ceil(1024 * MB);
    match tenths % 10 {
        0 => format!("{} GB", tenths / 10),
        rest => format!("{},{rest} GB", tenths / 10),
    }
}

impl Playback {
    /// A file will come; its pieces name `id`. Asked for once more, the upload is
    /// still the same.
    ///
    /// # Errors
    /// [`Refusal`]: an empty file, one that is too large, no room for it.
    pub async fn begin_upload(&self, id: Uuid, new: NewUpload) -> anyhow::Result<()> {
        // Others may be deleted for it, and the list must learn of that.
        let playback = self.clone();
        to_the_end(async move { playback.begin(id, new).await }).await
    }

    async fn begin(&self, id: Uuid, new: NewUpload) -> anyhow::Result<()> {
        if self.uploads.under_way().contains_key(&id) {
            return Ok(());
        }
        if new.size == 0 {
            return Err(Refusal::unfit("Súbor je prázdny").into());
        }
        if new.size > MAX_FILE_BYTES {
            let (size, most) = (size_in_words(new.size), size_in_words(MAX_FILE_BYTES));
            let words = format!("Súbor má {size}, najviac môže mať {most}");
            return Err(Refusal::unfit(words).into());
        }
        let mut room = self.room_for_uploads().await;
        if new.size > room {
            match self.sort_out_uploads(new.size - room).await {
                Ok(made) => room += made,
                Err(err) => tracing::warn!(%err, "playback: no room was made for an upload"),
            }
        }
        if new.size > room {
            let size = size_in_words(new.size);
            let words = match room / (1024 * 1024) {
                0 => format!("Súbor má {size} a na serveri už nie je miesto"),
                _ => format!(
                    "Súbor má {size} a na serveri je miesto už len na {}",
                    size_in_words(room)
                ),
            };
            return Err(Refusal::unfit(words).into());
        }
        let half = self.uploads.half_of(id);
        tracing::info!(%id, name = %new.name, size = new.size, part = ?new.part, "playback: an upload begins");
        let upload = Upload {
            name: new.name.trim().chars().take(LONGEST_NAME).collect(),
            size: new.size,
            part: new.part,
            half: half.clone(),
            arrived: 0,
            content: Sha256InPieces::default(),
            kind: None,
            file_id: None,
            touched: Instant::now(),
        };
        let upload = Arc::new(tokio::sync::Mutex::new(upload));
        // A piece waits until there is a file for it.
        let _held = Arc::clone(&upload).lock_owned().await;
        match self.uploads.under_way().entry(id) {
            Entry::Occupied(_) => return Ok(()),
            // Before its file: a half that belongs to nobody is swept away.
            Entry::Vacant(place) => place.insert(UnderWay {
                size: new.size,
                upload,
            }),
        };
        let made = async {
            tokio::fs::create_dir_all(&self.uploads.folder).await?;
            tokio::fs::File::create(&half).await
        };
        if let Err(err) = made.await {
            self.uploads.under_way().remove(&id);
            return Err(err).context("a file for an upload");
        }
        Ok(())
    }

    /// The piece that begins at the byte `from`. One that is not the next is left
    /// alone; the answer says which is.
    ///
    /// # Errors
    /// [`Refusal`]: no such upload, or a file that Playback does not play.
    pub async fn piece_of_upload(
        &self,
        id: Uuid,
        from: u64,
        piece: impl AsRef<[u8]> + Send + Sync + 'static,
    ) -> anyhow::Result<Arrived> {
        let upload = self.uploads.find(id)?;
        let playback = self.clone();
        to_the_end(async move {
            let mut upload = upload.lock().await;
            upload.touched = Instant::now();
            if from == upload.arrived && !piece.as_ref().is_empty() {
                if let Err(err) = upload.take(piece.as_ref()).await {
                    tracing::info!(%id, name = %upload.name, %err, "playback: a piece of an upload is not taken");
                    if err.is::<Refusal>() {
                        playback.uploads.under_way().remove(&id);
                        remove_quietly(&upload.half).await;
                    }
                    return Err(err);
                }
            }
            if upload.arrived == upload.size && upload.file_id.is_none() {
                playback.store_upload(&mut upload).await?;
            }
            Ok(upload.how_far())
        })
        .await
    }

    /// All of it is here: into the list, and under its name.
    async fn store_upload(&self, upload: &mut Upload) -> anyhow::Result<()> {
        let Some(kind) = upload.kind else {
            return Err(broken_off().into()); // it has no byte
        };
        let film = matches!(kind.ext, "mp4" | "mov");
        let only_copy = film && !kinds::is_film_for_chromium(&upload.half).await?;
        let whole = tokio::fs::File::open(&upload.half).await?;
        whole.sync_all().await.context("an upload to the disk")?;
        let mut file_id = upload.content.hex();
        file_id.truncate(UPLOAD_ID_LEN);
        let small = match kind.kind {
            FileKind::Audio => None,
            FileKind::Image | FileKind::Video => self.small_picture(&upload.half, &file_id).await,
        };

        let folder = &self.uploads.folder;
        let list = self.uploads.lock_list().await;
        let mut manifest = self.list_of_uploads().await?;
        let before = manifest.items.iter().position(|it| it.file_id == file_id);
        let before = before.map(|at| manifest.items.remove(at));
        let item = ManifestItem {
            file_id: file_id.clone(),
            name: upload.name.clone(),
            mime: kind.mime.to_string(),
            kind: kind.kind,
            ext: kind.ext.to_string(),
            size: Some(upload.size),
            last_modified: None,
            // One that failed is tried again: somebody sent the file once more.
            copy: before
                .and_then(|before| before.copy)
                .filter(|copy| matches!(copy, ItemCopy::Ready { .. })),
            only_copy,
            small,
            unused_since: None,
        };
        let path = folder.join(item.file_name());
        // The list first: a file that no list names would stay for ever.
        manifest.items.push(item);
        let stored = write_manifest(folder, &manifest).await;
        stored.context("the list of the uploads")?;
        let named = tokio::fs::rename(&upload.half, &path).await;
        named.context("naming an upload")?;
        drop(list);

        tracing::info!(%file_id, name = %upload.name, bytes = upload.size, mime = kind.mime, only_copy, "playback: a file was uploaded");
        upload.file_id = Some(file_id);
        let copies = self.clone();
        tokio::spawn(async move { copies.make_copies().await });
        Ok(())
    }

    /// Its size. Without one the editor shows only the name.
    async fn small_picture(&self, of: &Path, file_id: &str) -> Option<u64> {
        let half = of.with_extension(&SMALL[1..]);
        let to = self.uploads.folder.join(small_name(file_id));
        let made = self.sync.converter().make_small(of, &half).await;
        let kept = match made {
            Ok(size) => tokio::fs::rename(&half, to).await.map(|()| size),
            Err(why) => Err(std::io::Error::other(why)),
        };
        if let Err(error) = &kept {
            tracing::warn!(%file_id, ?error, "playback: an uploaded file has no small picture");
            remove_quietly(&half).await;
        }
        kept.ok()
    }

    /// It will not be finished. What is stored already stays.
    pub async fn stop_upload(&self, id: Uuid) {
        let Some(one) = self.uploads.under_way().remove(&id) else {
            return;
        };
        // After the piece that is being written.
        let upload = one.upload.lock().await;
        if upload.file_id.is_none() {
            tracing::info!(%id, name = %upload.name, arrived = upload.arrived, "playback: an upload was stopped");
            remove_quietly(&upload.half).await;
        }
    }

    /// Those of the uploaded files that are here, in the order of `ids`; one that is
    /// named twice twice.
    ///
    /// # Errors
    /// The list cannot be read.
    pub async fn uploaded(
        &self,
        ids: impl Iterator<Item = &str>,
    ) -> anyhow::Result<PlaybackPlaylist> {
        let manifest = self.list_of_uploads().await?;
        let named = |id: &str| manifest.items.iter().find(|item| item.file_id == id);
        let items: Vec<_> = ids.filter_map(named).cloned().collect();
        let items = present_items(&self.uploads.folder, &items).await;
        Ok(to_playlist(UPLOADED, None, &items, false))
    }

    async fn list_of_uploads(&self) -> anyhow::Result<Manifest> {
        let stored = read_stored_manifest(&self.uploads.folder).await;
        let stored = stored.context("the list of the uploads cannot be read")?;
        Ok(stored.unwrap_or_else(|| Manifest {
            folder_id: UPLOADED.to_string(),
            ..Manifest::default()
        }))
    }

    pub(super) async fn room_for_uploads(&self) -> u64 {
        let used = mirror_bytes(&self.root).await;
        let limit = self.sync.budget_limit();
        limit.saturating_sub(used.saturating_add(self.uploads.promised()))
    }

    /// The part of a pass that is about the uploads.
    pub(super) async fn tidy_uploads(&self) {
        self.uploads.sweep(IDLE).await;
        if let Err(err) = self.sort_out_uploads(0).await {
            tracing::warn!(%err, "playback: the uploaded files were not looked through");
        }
    }

    /// Write down which files no element names, and delete those that nobody named
    /// for long; when `missing` bytes are needed, also others, the longest unused
    /// first, but none when all of them would not be enough. Gives how much room
    /// can be made in this way.
    async fn sort_out_uploads(&self, missing: u64) -> anyhow::Result<u64> {
        let _list = self.uploads.lock_list().await;
        let mut manifest = self.list_of_uploads().await?;
        if manifest.items.is_empty() {
            return Ok(0);
        }
        let named = self.uploads_in_use().await?;
        let before = manifest.items.clone();
        let now = Utc::now();
        for item in &mut manifest.items {
            if named.contains(&item.file_id) {
                item.unused_since = None;
            } else {
                item.unused_since.get_or_insert(now);
            }
        }
        let unused = manifest.items.iter();
        let unused = unused.filter_map(|item| Some((item.unused_since?, item)));
        let mut unused: Vec<_> = unused.collect();
        unused.sort_by_key(|(since, _)| *since);
        let may_go = unused.iter();
        let may_go = may_go.filter(|(since, _)| now - *since >= KEPT_WITHOUT_ROOM);
        let could_be_freed: u64 = may_go.map(|(_, item)| item.bytes()).sum();
        let missing = if missing <= could_be_freed {
            missing
        } else {
            0
        };
        let mut freed = 0_u64;
        let mut gone = HashSet::new();
        for (since, item) in unused {
            let kept = if freed < missing {
                KEPT_WITHOUT_ROOM
            } else {
                KEPT_UNUSED
            };
            if now - since < kept {
                continue;
            }
            freed = freed.saturating_add(item.bytes());
            tracing::info!(file_id = %item.file_id, name = %item.name, %since, missing, "playback: an uploaded file that nothing uses is deleted");
            // The files first: one that no list names would stay for ever.
            for file in item.file_names() {
                remove_quietly(&self.uploads.folder.join(file)).await;
            }
            gone.insert(item.file_id.clone());
        }
        manifest.items.retain(|item| !gone.contains(&item.file_id));
        if manifest.items != before {
            write_manifest(&self.uploads.folder, &manifest).await?;
        }
        Ok(could_be_freed)
    }

    /// In every scene of every preset, also where Drive plays now. An element that
    /// cannot be read may name any of them.
    async fn uploads_in_use(&self) -> anyhow::Result<HashSet<String>> {
        let elements = self.repository.playback_elements().await?;
        let mut named = HashSet::new();
        for props in elements {
            let props = props.context("an element of Playback cannot be read")?;
            named.extend(uploads_of(&props).cloned());
        }
        Ok(named)
    }

    /// An element is about to be stored: what it names anew must be here. Hold the
    /// answer until it is stored, so that none of it is deleted in between.
    ///
    /// # Errors
    /// [`Refusal`]: one of the files is not here.
    pub(crate) async fn keep_for(
        &self,
        props: &StreamElementProps,
        element: Option<i64>,
    ) -> anyhow::Result<Option<tokio::sync::OwnedMutexGuard<()>>> {
        if uploads_of(props).next().is_none() {
            return Ok(None);
        }
        let stored = match element {
            Some(element) => self.repository.stream_element_props(element).await?,
            None => None,
        };
        let before: HashSet<&String> = stored.iter().flat_map(uploads_of).collect();
        let mut new = uploads_of(props).filter(|id| !before.contains(id));
        let list = Arc::clone(&self.uploads.list).lock_owned().await;
        let manifest = self.list_of_uploads().await?;
        let is_here = |id: &String| manifest.items.iter().any(|item| item.file_id == *id);
        match new.find(|id| !is_here(id)) {
            Some(id) => {
                let words = StreamValidationError::NoUpload { id: id.clone() }.to_string();
                Err(Refusal::unfit(words).because(id).into())
            }
            None => Ok(Some(list)),
        }
    }
}

/// Of the photographs and of the music, whichever source plays now.
fn uploads_of(props: &StreamElementProps) -> impl Iterator<Item = &String> {
    let files = match props {
        StreamElementProps::Playback { files, music, .. } => vec![files, &music.files],
        _ => Vec::new(),
    };
    files.into_iter().flat_map(|files| &files.uploaded)
}
