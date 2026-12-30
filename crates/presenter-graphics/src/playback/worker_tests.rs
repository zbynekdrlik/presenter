//! What the elements name is fetched from a Drive (a mock) and given to the pages.

use std::time::Duration;

use chrono::{TimeDelta, Utc};
use presenter_core::{
    parse_drive_folder_url, ContentTransition, Frame, ImageFit, PlainCopy, PlaybackFiles,
    PlaybackMusic, PlaybackPlaylist, PlaybackSource, SceneKind, StreamElementProps,
};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::manifest::{read_manifest, write_manifest, ItemCopy};
use super::plain::Converter;
use super::tests::{folder, mount_file, mount_listing, CLIP, DAY_1, DAY_2, FOLDER_ID, PHOTO};
use super::{Playback, SyncTrigger, Version};
use crate::fixture::Site;

const SONG: &str = "1SynthSongDDDDDDDDDDDDDDDDDDDDDD4";

fn link() -> String {
    format!("https://drive.google.com/drive/folders/{FOLDER_ID}?usp=sharing")
}

fn from_drive(link: &str) -> PlaybackFiles {
    PlaybackFiles {
        source_url: link.to_string(),
        ..PlaybackFiles::default()
    }
}

fn element(films: &str, music: &str) -> StreamElementProps {
    playback(from_drive(films), from_drive(music))
}

/// An element that plays these.
pub(super) fn playback(files: PlaybackFiles, songs: PlaybackFiles) -> StreamElementProps {
    StreamElementProps::Playback {
        files,
        fit: ImageFit::Contain,
        frame: Frame {
            x_pct: 0.0,
            y_pct: 0.0,
            w_pct: 50.0,
            h_pct: 50.0,
        },
        opacity: 1.0,
        image_seconds: 5,
        muted: true,
        content_transition: ContentTransition::default(),
        music: PlaybackMusic {
            files: songs,
            ..PlaybackMusic::default()
        },
    }
}

struct Mirror {
    site: Site,
    drive: MockServer,
    playback: Playback,
}

impl Mirror {
    /// The folder has a photograph, a song and this film, and no element names it.
    async fn with(film: &[u8]) -> Self {
        let drive = MockServer::start().await;
        let address = drive.uri();
        let site = Site::with(&[
            ("PRESENTER_DRIVE_URL", &address),
            ("PRESENTER_DRIVE_DOWNLOAD_URL", &address),
        ])
        .await;
        let mirror = Self {
            playback: site.graphics.playback.clone(),
            drive,
            site,
        };
        mirror.drive_has(film, DAY_1).await;
        mirror
    }

    /// The same, and an element of the output "wide" plays it. One pass is over.
    async fn playing(film: &[u8]) -> Self {
        let mirror = Self::with(film).await;
        mirror.is_named(&link(), "").await;
        mirror.pass().await;
        mirror
    }

    async fn drive_has(&self, film: &[u8], changed: &str) {
        self.drive.reset().await;
        let files = [
            (PHOTO, "image/png", "photo.png"),
            (SONG, "audio/mpeg", "song.mp3"),
            (CLIP, "video/mp4", "clip.mp4"),
        ];
        mount_listing(&self.drive, &files).await;
        mount_file(&self.drive, PHOTO, "image/png", b"png-photo-bytes", changed).await;
        mount_file(&self.drive, SONG, "audio/mpeg", b"song-bytes", changed).await;
        mount_file(&self.drive, CLIP, "video/mp4", film, changed).await;
    }

    async fn is_named(&self, films: &str, music: &str) {
        let scene = self.site.scene("wide", "Base", SceneKind::Base).await;
        self.site.element(scene, element(films, music)).await;
    }

    async fn pass(&self) {
        self.playback.look_into_drive(SyncTrigger::Periodic).await;
    }

    /// The pass that „Obnoviť" asks for.
    async fn forced_pass(&self) {
        self.playback.look_into_drive(SyncTrigger::Forced).await;
    }

    async fn list(&self) -> PlaybackPlaylist {
        self.playback.playlist(&folder()).await
    }

    /// With its type.
    async fn bytes(&self, file: &str, copy: bool) -> Option<(String, Vec<u8>)> {
        let copy = if copy { Version::Copy } else { Version::Itself };
        let file = self.playback.file(FOLDER_ID, file, copy).await?;
        Some((file.mime, std::fs::read(file.path).unwrap()))
    }

    /// What became of the film's copy.
    async fn copy(&self) -> PlainCopy {
        self.list().await.items[1].copy.clone()
    }
}

/// The film of the browser tests: H.264 with AAC.
fn film() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fixtures/playback/film.mp4"
    );
    std::fs::read(path).expect("film.mp4")
}

#[tokio::test]
async fn a_folder_that_an_element_names_is_mirrored() {
    let mirror = Mirror::with(b"film").await;
    mirror.is_named(&link(), "").await;
    let before = mirror.list().await;
    assert!(before.items.is_empty() && before.synced_at.is_none());

    mirror.pass().await;

    let list = mirror.list().await;
    assert_eq!(list.folder_id, FOLDER_ID);
    let names: Vec<_> = list.items.iter().map(|item| &*item.name).collect();
    assert_eq!(names, ["photo.png", "clip.mp4"]);
    // The song stands apart: nothing that is seen may be a song.
    let songs: Vec<_> = list.songs.iter().map(|song| &*song.name).collect();
    assert_eq!(songs, ["song.mp3"]);
    assert!(list.synced_at.is_some() && list.error.is_none() && !list.syncing);
    for (file, mime, bytes) in [
        (PHOTO, "image/png", b"png-photo-bytes".as_slice()),
        (SONG, "audio/mpeg", b"song-bytes"),
        (CLIP, "video/mp4", b"film"),
    ] {
        let expected = Some((mime.to_string(), bytes.to_vec()));
        assert_eq!(mirror.bytes(file, false).await, expected);
    }
}

/// #1185: also a folder that only the music names.
#[tokio::test]
async fn a_folder_of_music_is_mirrored() {
    let mirror = Mirror::with(b"film").await;
    mirror.is_named("", &link()).await;
    mirror.pass().await;
    assert_eq!(mirror.list().await.songs.len(), 1);
}

/// #1202: the link stays with the element when uploaded files play instead, and
/// nobody looks into its folder.
#[tokio::test]
async fn a_folder_that_does_not_play_is_not_mirrored() {
    let mirror = Mirror::with(b"film").await;
    let rests = PlaybackFiles {
        source: PlaybackSource::Uploaded,
        ..from_drive(&link())
    };
    let scene = mirror.site.scene("wide", "Base", SceneKind::Base).await;
    let element = playback(rests.clone(), rests);
    mirror.site.element(scene, element).await;
    mirror.pass().await;
    let asked = mirror.drive.received_requests().await;
    assert_eq!(asked.map(|asked| asked.len()), Some(0));
}

#[tokio::test]
async fn only_a_file_of_the_list_is_given_out() {
    let mirror = Mirror::playing(b"film").await;
    for (folder, file) in [
        (FOLDER_ID, "1SynthFolderBBBBBBBBBBBBBBBBBBBB2"),
        // No ids of Drive.
        (FOLDER_ID, "nope"),
        (FOLDER_ID, "manifest.json"),
        (FOLDER_ID, "../../presenter.db"),
        ("short", CLIP),
        ("..", CLIP),
    ] {
        let given = mirror.playback.file(folder, file, Version::Itself).await;
        assert!(given.is_none(), "{folder}/{file}");
    }
}

/// A new output shows its folder at once, and not after the five minutes.
#[tokio::test]
async fn a_new_element_wakes_the_worker() {
    let mirror = Mirror::with(b"film").await;
    let changes = mirror.site.graphics.changes.follow();
    let worker = tokio::spawn(mirror.playback.clone().keep_mirroring(changes));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(mirror.list().await.synced_at.is_none(), "nobody names it");

    mirror.is_named(&link(), "").await;
    for _ in 0..100 {
        if mirror.list().await.synced_at.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(mirror.list().await.items.len(), 2);
    worker.abort();
}

/// #1188: the film gets a copy, a new version of the film a new one, and the
/// picture and the `mp3` need none.
#[tokio::test]
async fn a_film_gets_a_copy_for_a_browser_without_the_licensed_codecs() {
    let mirror = Mirror::playing(&film()).await;
    let list = mirror.list().await;
    assert_eq!(list.items[0].copy, PlainCopy::NotNeeded);
    assert_eq!(list.songs[0].copy, PlainCopy::NotNeeded);
    assert_eq!(list.items[1].copy, PlainCopy::Making);
    assert_eq!(mirror.bytes(CLIP, true).await, None);

    mirror.playback.make_copies().await;

    assert!(matches!(mirror.copy().await, PlainCopy::Ready { .. }));
    let (mime, first) = mirror.bytes(CLIP, true).await.unwrap();
    assert_eq!(mime, "video/webm");
    assert_eq!(first[..4], [0x1a, 0x45, 0xdf, 0xa3], "a webm");
    // The original is still there for OBS.
    assert_eq!(mirror.bytes(CLIP, false).await.unwrap().1, film());

    // A pass that finds nothing new keeps the copy.
    mirror.forced_pass().await;
    assert!(matches!(mirror.copy().await, PlainCopy::Ready { .. }));

    // A new version: its copy is to be made, and a page with the list of a
    // minute ago is still served.
    mirror.drive_has(&film(), DAY_2).await;
    mirror.pass().await;
    assert_eq!(mirror.copy().await, PlainCopy::Making);
    assert_eq!(mirror.bytes(CLIP, true).await.unwrap().1, first);
}

/// #1188: what cannot be converted stays as it is, says why, and is tried again
/// at „Obnoviť", not at every pass.
#[tokio::test]
async fn a_copy_that_cannot_be_made_says_why() {
    let mirror = Mirror::playing(b"these letters are no film").await;
    let nothing = Converter::of("/nowhere/ffmpeg");
    mirror.playback.sync.convert_with(nothing);
    mirror.playback.make_copies().await;

    let reason = "na počítači chýba program na prevod (ffmpeg)".to_string();
    assert_eq!(mirror.copy().await, PlainCopy::Failed { reason });
    assert_eq!(mirror.list().await.error, None, "the film itself is there");

    mirror.pass().await;
    assert!(matches!(mirror.copy().await, PlainCopy::Failed { .. }));
    mirror.forced_pass().await;
    assert_eq!(mirror.copy().await, PlainCopy::Making);
}

/// A program that never ends, in place of `ffmpeg`.
fn endless(dir: &tempfile::TempDir) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.path().join("endless");
    std::fs::write(&program, "#!/bin/sh\nexec sleep 600\n").expect("write");
    let may_run = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&program, may_run).expect("chmod");
    program
}

/// #1188: a film that is replaced while it is converted would hold up every
/// other copy for nothing.
#[tokio::test]
async fn a_copy_of_a_film_that_is_gone_is_given_up() {
    let mirror = Mirror::playing(b"film").await;
    let endless = Converter::of(endless(&mirror.site.folder));
    mirror.playback.sync.convert_with(endless);
    let at_work = tokio::spawn({
        let playback = mirror.playback.clone();
        async move { playback.make_copies().await }
    });
    // Give it a moment to begin; a pass that finds the same film changes nothing.
    tokio::time::sleep(Duration::from_millis(300)).await;
    mirror.pass().await;
    assert!(!at_work.is_finished());

    mirror.drive.reset().await; // Drive has no such folder any more: still the last film
    mirror.pass().await;
    assert!(!at_work.is_finished());
    mirror.site.graphics.outputs.delete("wide").await.unwrap();
    std::fs::remove_dir_all(mirror.playback.root.join(FOLDER_ID)).expect("remove the mirror");
    mirror.pass().await;
    let ended = tokio::time::timeout(Duration::from_secs(10), at_work).await;
    ended.expect("the program was ended").expect("no panic");
}

/// #1188: a film that takes too long would take as long at every try.
#[tokio::test]
async fn a_film_that_takes_too_long_is_not_tried_again_by_itself() {
    let mirror = Mirror::playing(b"film").await;
    let hasty = Converter::of(endless(&mirror.site.folder)).within(Duration::from_millis(200));
    mirror.playback.sync.convert_with(hasty);
    mirror.playback.make_copies().await;

    let manifest = read_manifest(&mirror.playback.root.join(FOLDER_ID)).await;
    let clip = &manifest.expect("manifest").items[2];
    assert!(matches!(clip.copy, Some(ItemCopy::Failed { .. })));
    assert!(!clip.wants_copy(Utc::now() + TimeDelta::days(3650)));
    // Somebody asks for it: once more.
    mirror.forced_pass().await;
    assert_eq!(mirror.copy().await, PlainCopy::Making);
}

/// #1188: a copy that a power cut left half written is made again, and a film
/// that the folder names twice gets its copy once.
#[tokio::test]
async fn a_broken_copy_is_made_again_and_a_film_named_twice_once() {
    let mirror = Mirror::playing(&film()).await;
    let folder = mirror.playback.root.join(FOLDER_ID);
    let mut manifest = read_manifest(&folder).await.expect("manifest");
    manifest.items.push(manifest.items[2].clone());
    write_manifest(&folder, &manifest).await.expect("write");
    let copies = mirror.playback.make_copies();
    let made = tokio::time::timeout(Duration::from_secs(60), copies).await;
    made.expect("not again and again");
    let items = read_manifest(&folder).await.expect("manifest").items;
    assert_eq!(items[2].copy, items[3].copy);
    let Some(ItemCopy::Ready { size }) = items[2].copy else {
        panic!("no copy: {:?}", items[2].copy);
    };

    let copy = folder.join(items[2].copy_name());
    std::fs::write(&copy, b"half").expect("write");
    mirror.playback.make_copies().await;
    assert_eq!(std::fs::metadata(&copy).expect("copy").len(), size);
}

/// An output whose list is up to a minute old still asks for it.
#[tokio::test]
async fn a_file_that_left_the_folder_is_still_given_out_for_a_while() {
    let mirror = Mirror::playing(b"film").await;
    mirror.drive.reset().await;
    mount_listing(&mirror.drive, &[(CLIP, "video/mp4", "clip.mp4")]).await;
    mount_file(&mirror.drive, CLIP, "video/mp4", b"film", DAY_1).await;
    mirror.pass().await;

    let list = mirror.list().await;
    let names: Vec<_> = list.items.iter().map(|item| &*item.name).collect();
    assert_eq!(names, ["clip.mp4"]);
    let photo = mirror.bytes(PHOTO, false).await.unwrap();
    assert_eq!(photo.1, b"png-photo-bytes");
}

/// Also of a folder that no stored element names yet: the editor shows it first.
#[tokio::test]
async fn a_refresh_shows_that_it_goes_on_until_its_pass_is_over() {
    let mirror = Mirror::with(b"film").await;
    let named = parse_drive_folder_url(&link()).unwrap();
    mirror.playback.refresh(Some(named)).await;
    assert!(mirror.list().await.syncing);
    mirror.forced_pass().await;
    let list = mirror.list().await;
    assert!(!list.syncing);
    assert_eq!(list.items.len(), 2);
}

#[tokio::test]
async fn a_refresh_whose_element_is_gone_does_not_go_on_for_ever() {
    let mirror = Mirror::playing(b"film").await;
    mirror.playback.refresh(None).await;
    assert!(mirror.list().await.syncing, "every folder that is named");
    mirror.site.graphics.outputs.delete("wide").await.unwrap();
    mirror.forced_pass().await;
    assert!(!mirror.list().await.syncing);
}

#[tokio::test]
async fn a_failed_pass_is_said_and_the_files_keep_playing() {
    let mirror = Mirror::playing(b"film").await;
    // The folder is not shared any more.
    mirror.drive.reset().await;
    Mock::given(method("GET"))
        .and(path("/embeddedfolderview"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&mirror.drive)
        .await;
    mirror.pass().await;

    let list = mirror.list().await;
    assert_eq!(list.items.len(), 2, "the last good list stays");
    let error = list.error.unwrap_or_default();
    assert!(error.contains("nie je verejný"), "{error}");
}

#[tokio::test]
async fn a_mirror_that_nobody_names_is_removed_after_its_time() {
    let mirror = Mirror::with(b"film").await;
    let write = |id: &str, hours_ago: i64| {
        let dir = mirror.playback.root.join(id);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let synced = Utc::now() - TimeDelta::hours(hours_ago);
        let manifest = json!({ "folderId": id, "items": [], "syncedAt": synced });
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).expect("manifest");
        dir
    };
    let stale = write("1StaleFolderXXXXXXXXXXXXXXXXXXXX1", 48);
    let recent = write("1RecentFolderXXXXXXXXXXXXXXXXXXX2", 1);

    mirror.pass().await;

    assert!(!stale.exists(), "unused for 2 days: removed");
    assert!(recent.exists(), "synced an hour ago: kept");
}
