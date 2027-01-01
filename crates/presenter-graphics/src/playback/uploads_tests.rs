//! What somebody sends is kept whole, once, and as long as an element names it.

use std::path::PathBuf;
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use presenter_api::stream::files::{Arrived, NewUpload};
use presenter_core::{
    PlainCopy, PlaybackFiles, PlaybackPart, PlaybackPlaylist, PlaybackSource, SceneKind,
};
use presenter_kit::{left_after, Refusal, Why};
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::manifest::{read_manifest, write_manifest, FileKind, ItemCopy, Manifest, ManifestItem};
use super::uploads::UPLOADED;
use super::worker::mirror_bytes;
use super::worker_tests::playback;
use super::{SyncTrigger, Version};
use crate::fixture::Site;

const GB: u64 = 1024 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n a photograph";

fn fixture(name: &str) -> Vec<u8> {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fixtures/playback"
    );
    std::fs::read(PathBuf::from(folder).join(name)).expect("a file of the browser tests")
}

fn new(name: &str, size: u64, part: PlaybackPart) -> NewUpload {
    NewUpload {
        name: name.to_string(),
        size,
        part,
    }
}

fn why<T: std::fmt::Debug>(answer: anyhow::Result<T>) -> (Why, String) {
    let err = answer.expect_err("a refusal");
    let refusal = err.downcast::<Refusal>().expect("a refusal");
    (refusal.why, refusal.words)
}

impl Site {
    async fn begins(&self, name: &str, size: usize, part: PlaybackPart) -> Uuid {
        self.asks(new(name, size as u64, part)).await.expect("yes")
    }

    async fn asks(&self, new: NewUpload) -> anyhow::Result<Uuid> {
        let id = Uuid::new_v4();
        self.graphics.playback.begin_upload(id, new).await?;
        Ok(id)
    }

    async fn piece(&self, id: Uuid, from: usize, piece: &[u8]) -> anyhow::Result<Arrived> {
        let playback = &self.graphics.playback;
        playback
            .piece_of_upload(id, from as u64, piece.to_vec())
            .await
    }

    async fn upload(&self, name: &str, bytes: &[u8], part: PlaybackPart) -> anyhow::Result<String> {
        let id = self.begins(name, bytes.len(), part).await;
        let arrived = self.piece(id, 0, bytes).await?;
        assert_eq!(arrived.bytes, bytes.len() as u64);
        Ok(arrived.file_id.expect("the file"))
    }

    async fn photograph(&self, name: &str) -> String {
        let bytes = [PNG, name.as_bytes()].concat();
        let sent = self.upload(name, &bytes, PlaybackPart::Pictures).await;
        sent.expect("a photograph")
    }

    async fn uploaded(&self, ids: &[&String]) -> PlaybackPlaylist {
        let ids = ids.iter().map(|id| id.as_str());
        let list = self.graphics.playback.uploaded(ids).await;
        list.expect("the list")
    }

    /// The name and the content of each of these files that is still here.
    async fn names(&self, ids: &[&String]) -> Vec<String> {
        let list = self.uploaded(ids).await;
        list.items.into_iter().map(|item| item.name).collect()
    }

    async fn bytes(&self, id: &str) -> Option<(String, Vec<u8>)> {
        let file = self
            .graphics
            .playback
            .file(UPLOADED, id, Version::Itself)
            .await?;
        Some((file.mime, std::fs::read(file.path).unwrap()))
    }

    /// What became of the copy of this file.
    async fn copy_of(&self, id: &String) -> PlainCopy {
        for _ in 0..200 {
            let copy = self.uploaded(&[id]).await.items.remove(0).copy;
            if copy != PlainCopy::Making {
                return copy;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        PlainCopy::Making
    }

    fn uploads(&self) -> PathBuf {
        self.graphics.playback.root.join(UPLOADED)
    }

    /// The uploads that are not whole.
    fn halves(&self) -> usize {
        let files = std::fs::read_dir(self.uploads()).expect("the folder");
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.starts_with(".upload-")).count()
    }

    async fn pass(&self) {
        let playback = &self.graphics.playback;
        playback.look_into_drive(SyncTrigger::Periodic).await;
    }

    async fn list_on_disk(&self) -> Manifest {
        read_manifest(&self.uploads()).await.expect("a list")
    }

    /// Nobody has named this file for so long. Under the list's lock, as the server
    /// writes it: a copy that is done in that moment would put the old list back.
    async fn unused_for(&self, id: &str, time: TimeDelta) {
        let _list = self.graphics.playback.uploads.lock_list().await;
        let mut list = self.list_on_disk().await;
        let item = list.items.iter_mut().find(|item| item.file_id == id);
        item.expect("the file").unused_since = Some(Utc::now() - time);
        write_manifest(&self.uploads(), &list).await.expect("write");
    }
}

#[tokio::test]
async fn a_file_that_comes_in_pieces_is_whole() {
    let site = Site::new().await;
    let film = fixture("clip.mp4");
    let id = site
        .begins(" deti.mp4 ", film.len(), PlaybackPart::Pictures)
        .await;
    let mut from = 0;
    for piece in film.chunks(4000) {
        assert_eq!(site.halves(), 1);
        let arrived = site.piece(id, from, piece).await.unwrap();
        from += piece.len();
        assert_eq!(arrived.bytes, from as u64);
        assert_eq!(arrived.file_id.is_some(), from == film.len(), "at {from}");
    }
    assert_eq!(site.halves(), 0);

    // Whose last answer was lost asks once more.
    let last = site.piece(id, from - 1000, b"any").await.unwrap();
    let file = last.file_id.expect("the file");
    let list = site.uploaded(&[&file]).await;
    assert_eq!(list.items[0].name, "deti.mp4");
    assert_eq!(list.items[0].file_id, file);
    let address = format!("/stream/playback/uploaded/{file}?v=");
    assert!(list.items[0].url.starts_with(&address));
    assert_eq!(site.bytes(&file).await, Some(("video/mp4".into(), film)));
}

#[tokio::test]
async fn a_piece_that_is_not_the_next_changes_nothing() {
    let site = Site::new().await;
    let song = fixture("low.mp3");
    let id = site.begins("low", song.len(), PlaybackPart::Songs).await;
    let next = |arrived: anyhow::Result<Arrived>| arrived.unwrap().bytes;
    assert_eq!(next(site.piece(id, 5000, &song[5000..]).await), 0);
    assert_eq!(next(site.piece(id, 0, &song[..3000]).await), 3000);
    assert_eq!(next(site.piece(id, 0, b"something else").await), 3000);
    assert_eq!(next(site.piece(id, 3000, b"").await), 3000);
    let done = site.piece(id, 3000, &song[3000..]).await.unwrap();
    let file = done.file_id.expect("the file");
    assert_eq!(site.bytes(&file).await, Some(("audio/mpeg".into(), song)));
}

/// A page that leaves in the middle of a piece comes back with the same piece.
#[tokio::test]
async fn who_leaves_at_any_moment_goes_on_with_the_same_piece() {
    let photo = [PNG, &[7; 5000]].concat();
    for times in 0..200 {
        let site = Site::new().await;
        let id = site.begins("a", photo.len(), PlaybackPart::Pictures).await;
        site.piece(id, 0, &photo[..2000]).await.unwrap();
        let last = left_after(times, site.piece(id, 2000, &photo[2000..])).await;
        let whole = last.is_some();
        let again = site.piece(id, 2000, &photo[2000..]).await.unwrap();
        let file = again.file_id.expect("the file");
        assert_eq!(site.bytes(&file).await.unwrap().1, photo, "after {times}");
        if whole {
            return;
        }
    }
    panic!("never finished");
}

#[tokio::test]
async fn the_same_file_is_here_once_and_a_film_may_also_be_music() {
    let site = Site::new().await;
    let film = fixture("film.mp4");
    let first = site.upload("a", &film, PlaybackPart::Pictures).await;
    let again = site.upload("b", &film, PlaybackPart::Pictures).await;
    let first = first.unwrap();
    assert_eq!(first, again.unwrap());
    assert_eq!(site.names(&[&first]).await, ["b"], "as it was sent last");
    let song = site.upload("c", &film, PlaybackPart::Songs).await.unwrap();
    assert_ne!(first, song);

    let list = site.uploaded(&[&song, &first]).await;
    let songs: Vec<_> = list.songs.iter().map(|song| &*song.name).collect();
    assert_eq!((list.items.len(), songs), (1, vec!["c"]));
    assert_eq!(site.bytes(&song).await.unwrap().0, "audio/mp4");
    assert_eq!(site.list_on_disk().await.items.len(), 2);
}

#[tokio::test]
async fn the_list_has_the_order_that_is_asked_for() {
    let site = Site::new().await;
    let (a, b) = (site.photograph("a").await, site.photograph("b").await);
    let gone = "0123456789abcdef".to_string();
    assert_eq!(site.names(&[&b, &a, &gone, &b]).await, ["b", "a", "b"]);
    std::fs::remove_file(site.uploads().join(format!("{a}.png"))).unwrap();
    assert_eq!(site.names(&[&b, &a]).await, ["b"]);
}

#[tokio::test]
async fn what_cannot_be_played_is_refused_and_forgotten() {
    let site = Site::new().await;
    let heic = b"\0\0\0\x14ftypheic\0\0\0\0mif1".as_slice();
    for (bytes, part, words) in [
        (heic, PlaybackPart::Pictures, "ulož ju ako JPEG"),
        (
            &fixture("low.mp3"),
            PlaybackPart::Pictures,
            "patrí do časti Hudba",
        ),
        (PNG, PlaybackPart::Songs, "Toto nie je skladba"),
        (heic, PlaybackPart::Songs, "Toto nie je skladba"),
        (
            b"<svg onload=''>",
            PlaybackPart::Pictures,
            "Toto nie je fotka ani film",
        ),
        (
            b"\x1a\x45\xdf\xa3..matroska",
            PlaybackPart::Pictures,
            "ulož ho ako MP4",
        ),
    ] {
        let id = site.begins("a", bytes.len(), part).await;
        let (why, said) = why(site.piece(id, 0, bytes).await);
        assert_eq!(why, Why::Unfit);
        assert!(said.contains(words), "{said}");
        assert_eq!(site.halves(), 0);
        let (why, _) = self::why(site.piece(id, 0, bytes).await);
        assert_eq!(why, Why::NotThere);
    }
}

#[tokio::test]
async fn a_file_that_grew_meanwhile_is_refused() {
    let site = Site::new().await;
    let id = site.begins("a", 12, PlaybackPart::Pictures).await;
    let (why, _) = why(site.piece(id, 0, PNG).await);
    assert_eq!((why, site.halves()), (Why::Unfit, 0));
}

#[tokio::test]
async fn only_as_much_comes_as_there_is_room_for() {
    let site = Site::with(&[("PRESENTER_PLAYBACK_MAX_GB", "1")]).await;
    let playback = &site.graphics.playback;
    let ask = |size| site.asks(new("a", size, PlaybackPart::Pictures));
    assert_eq!(why(ask(0).await).1, "Súbor je prázdny");
    let too_large = "Súbor má 2,1 GB, najviac môže mať 2 GB";
    assert_eq!(why(ask(2 * GB + 1).await).1, too_large);
    let no_room = "Súbor má 1,5 GB a na serveri je miesto už len na 1 GB";
    assert_eq!(why(ask(3 * GB / 2).await).1, no_room);

    // What was promised to one upload is not there for another one.
    let first = ask(GB).await.unwrap();
    let nothing = "Súbor má 1 MB a na serveri už nie je miesto";
    assert_eq!(why(ask(1).await).1, nothing);
    // Asking again, because the answer was lost, is no other one.
    let again = new("a", GB, PlaybackPart::Pictures);
    playback.begin_upload(first, again.clone()).await.unwrap();
    site.piece(first, 0, PNG).await.unwrap();
    playback.begin_upload(first, again).await.unwrap();
    let next = site.piece(first, 0, PNG).await.unwrap();
    assert_eq!(next.bytes, PNG.len() as u64);
    playback.stop_upload(first).await;
    assert_eq!(site.halves(), 0);
    let whole = ask(GB).await.unwrap();
    playback.stop_upload(whole).await;

    // What is stored takes its room once.
    site.photograph("photo").await;
    let used = mirror_bytes(&playback.root).await;
    assert!(used > 0);
    assert_eq!(playback.room_for_uploads().await, GB - used);
}

#[tokio::test]
async fn a_stopped_upload_is_gone_and_a_finished_one_stays() {
    let site = Site::new().await;
    let id = site.begins("a", 100, PlaybackPart::Pictures).await;
    site.piece(id, 0, PNG).await.unwrap();
    site.graphics.playback.stop_upload(id).await;
    assert_eq!(site.halves(), 0);
    let again = site.piece(id, PNG.len() as u64 as usize, b"more").await;
    assert_eq!(why(again).0, Why::NotThere);

    let id = site.begins("b", PNG.len(), PlaybackPart::Pictures).await;
    let file = site.piece(id, 0, PNG).await.unwrap().file_id.unwrap();
    site.graphics.playback.stop_upload(id).await;
    assert_eq!(site.names(&[&file]).await, ["b"]);
}

/// Also of a server that was stopped in the middle.
#[tokio::test]
async fn halves_that_belong_to_nobody_are_swept_away() {
    let site = Site::new().await;
    let id = site.begins("a", 100, PlaybackPart::Pictures).await;
    let file = |id: Uuid, end: &str| site.uploads().join(format!(".upload-{id}{end}"));
    let nobody = Uuid::new_v4();
    // Of the other one the small picture is just being made.
    for left in [file(nobody, ""), file(nobody, ".small"), file(id, ".small")] {
        std::fs::write(left, b"half").unwrap();
    }
    site.pass().await;
    assert_eq!(site.halves(), 2);
    assert!(file(id, "").exists() && file(id, ".small").exists());
    assert!(site.piece(id, 0, PNG).await.is_ok());
}

#[tokio::test]
async fn a_file_stays_as_long_as_an_element_names_it() {
    let site = Site::new().await;
    let photo = site.photograph("photo").await;
    let other = site.photograph("other").await;
    let low = fixture("low.mp3");
    let song = site.upload("low", &low, PlaybackPart::Songs).await.unwrap();
    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    // Drive plays now, and the photograph waits.
    let files = PlaybackFiles {
        uploaded: vec![photo.clone()],
        ..PlaybackFiles::default()
    };
    let songs = PlaybackFiles {
        source: PlaybackSource::Uploaded,
        uploaded: vec![song.clone()],
        ..PlaybackFiles::default()
    };
    site.element(scene, playback(files, songs)).await;
    let month = TimeDelta::days(31);
    site.unused_for(&photo, month).await;
    site.unused_for(&song, month).await;

    site.pass().await;
    let since = async || {
        let list = site.list_on_disk().await.items;
        let since = list.iter().map(|item| item.unused_since.is_some());
        since.collect::<Vec<_>>()
    };
    assert_eq!(since().await, [false, true, false], "only the other one");
    site.unused_for(&other, TimeDelta::days(29)).await;
    site.pass().await;
    assert_eq!(site.names(&[&other]).await, ["other"]);
    site.unused_for(&other, month).await;
    site.pass().await;
    assert_eq!(site.names(&[&photo, &other]).await, ["photo"]);
    assert!(!site.uploads().join(format!("{other}.png")).exists());
}

#[tokio::test]
async fn what_nobody_uses_makes_room_for_a_new_file() {
    let site = Site::with(&[("PRESENTER_PLAYBACK_MAX_GB", "1")]).await;
    let file = |id: char, hours: i64| ManifestItem {
        file_id: id.to_string().repeat(16),
        name: id.to_string(),
        mime: "video/webm".to_string(),
        kind: FileKind::Video,
        ext: "webm".to_string(),
        size: Some(GB / 4),
        last_modified: None,
        copy: None,
        only_copy: false,
        small: None,
        unused_since: Some(Utc::now() - TimeDelta::hours(hours)),
    };
    let list = Manifest {
        folder_id: UPLOADED.to_string(),
        // The last one could be in an element that is not saved yet.
        items: vec![file('a', 2), file('b', 9), file('c', 3), file('d', 0)],
        ..Manifest::default()
    };
    write_manifest(&site.uploads(), &list).await.unwrap();
    let ask = |size| site.asks(new("a", size, PlaybackPart::Pictures));
    let left = async || {
        let items = site.list_on_disk().await.items;
        items.into_iter().map(|item| item.name).collect::<String>()
    };
    let no_room = why(ask(GB).await).1;
    assert_eq!(
        no_room,
        "Súbor má 1 GB a na serveri je miesto už len na 768 MB"
    );
    assert_eq!(left().await, "abcd", "it would not be enough");
    ask(GB / 4 + 1).await.expect("room");
    assert_eq!(left().await, "ad", "the longest unused went");
}

#[tokio::test]
async fn an_element_can_name_only_files_that_are_here() {
    let site = Site::new().await;
    let (photo, song) = (site.photograph("a").await, fixture("low.mp3"));
    let song = site.upload("s", &song, PlaybackPart::Songs).await.unwrap();
    let of = |ids: &[&str]| PlaybackFiles {
        uploaded: ids.iter().map(ToString::to_string).collect(),
        ..PlaybackFiles::default()
    };
    let gone = "0123456789abcdef";
    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    let scenes = &site.graphics.scenes;
    for wrong in [
        playback(of(&[&photo, gone]), of(&[&song])),
        playback(of(&[&photo]), of(&[gone])),
    ] {
        let (why, words) = why(scenes.add_element(scene, wrong).await);
        assert_eq!(why, Why::Unfit);
        assert_eq!(
            words,
            "Jeden z nahratých súborov tu nie je, nahraj ho znova"
        );
    }
    let element = playback(of(&[&photo]), of(&[&song]));
    let element = site.element(scene, element).await;
    let more = playback(of(&[&photo, gone]), of(&[&song]));
    assert_eq!(why(scenes.edit_element(element, more).await).0, Why::Unfit);

    // What it named already does not stand in the way of its other values.
    std::fs::remove_file(site.uploads().join("manifest.json")).unwrap();
    let twice = playback(of(&[&photo, &photo]), of(&[]));
    assert!(scenes.edit_element(element, twice).await.is_ok());
}

/// It may name any of them, or a folder of Drive.
#[tokio::test]
async fn nothing_is_deleted_while_an_element_cannot_be_read() {
    let site = Site::new().await;
    let photo = site.photograph("photo").await;
    let folder = site
        .graphics
        .playback
        .root
        .join("1SynthFolderBBBBBBBBBBBBBBBBBBBB2");
    std::fs::create_dir_all(&folder).unwrap();
    let scene = site.scene("wide", "Base", SceneKind::Base).await;
    let none = || playback(PlaybackFiles::default(), PlaybackFiles::default());
    let element = site.element(scene, none()).await;
    let raw = "UPDATE stream_elements SET props = '{\"kind\":\"later\"}'";
    let database = site.repository.connection();
    database.execute_unprepared(raw).await.unwrap();
    site.unused_for(&photo, TimeDelta::days(31)).await;
    site.pass().await;
    assert_eq!(site.names(&[&photo]).await, ["photo"]);
    assert!(folder.exists());

    let edited = site.graphics.scenes.edit_element(element, none()).await;
    edited.unwrap();
    site.pass().await;
    assert_eq!(site.names(&[&photo]).await, Vec::<String>::new());
    assert!(!folder.exists());
}

/// It is the only record of the names.
#[tokio::test]
async fn a_list_that_cannot_be_read_is_not_written_over() {
    let site = Site::new().await;
    let photo = site.photograph("photo").await;
    let list = site.uploads().join("manifest.json");
    std::fs::write(&list, b"{ broken").unwrap();
    let id = site.begins("b", PNG.len(), PlaybackPart::Pictures).await;
    assert!(site.piece(id, 0, PNG).await.is_err());
    site.pass().await;
    let read = site.graphics.playback.uploaded([&*photo].into_iter());
    assert!(read.await.is_err(), "not the same as no files");
    assert_eq!(std::fs::read(&list).unwrap(), b"{ broken");
    assert!(site.uploads().join(format!("{photo}.png")).exists());

    // Somebody repairs it, and the same upload goes on.
    std::fs::remove_file(&list).unwrap();
    let whole = site.piece(id, 0, PNG).await.unwrap();
    assert!(whole.file_id.is_some());
}

/// As an iPhone films: Chromium plays only its sound.
#[tokio::test]
async fn a_film_from_an_iphone_plays_from_its_copy() {
    let site = Site::with(&[("PRESENTER_PLAYBACK_MAX_GB", "1")]).await;
    // More than the half that is there for copies without which a film plays too.
    let large = ManifestItem {
        file_id: "a".repeat(16),
        name: "large".to_string(),
        mime: "video/webm".to_string(),
        kind: FileKind::Video,
        ext: "webm".to_string(),
        size: Some(GB / 4 * 3),
        last_modified: None,
        copy: None,
        only_copy: false,
        small: None,
        unused_since: None,
    };
    let list = Manifest {
        folder_id: UPLOADED.to_string(),
        items: vec![large],
        ..Manifest::default()
    };
    write_manifest(&site.uploads(), &list).await.unwrap();
    let film = fixture("iphone.mov");
    let file = site.upload("IMG_0001.MOV", &film, PlaybackPart::Pictures);
    let file = file.await.unwrap();
    let item = async || site.uploaded(&[&file]).await.items.remove(0);
    let before = item().await;
    assert_eq!(before.url, "");
    if before.copy == PlainCopy::Making {
        assert_eq!(before.copy.address(&before.url, true), None);
    }
    let after = site.copy_of(&file).await;
    for has_codecs in [true, false] {
        let plays = after.address("", has_codecs).expect("a copy");
        assert!(plays.contains("/copy?v="), "{plays}");
    }
    let copy = site
        .graphics
        .playback
        .file(UPLOADED, &file, Version::Copy)
        .await;
    assert_eq!(copy.expect("a copy").mime, "video/webm");
}

/// Somebody sends it once more because it does not play everywhere.
#[tokio::test]
async fn a_file_that_comes_again_gets_another_try_of_its_copy() {
    let site = Site::new().await;
    let film = fixture("clip.mp4");
    let sent = site.upload("film", &film, PlaybackPart::Pictures).await;
    let file = sent.unwrap();
    let is_ready = |copy: &PlainCopy| matches!(copy, PlainCopy::Ready { .. });
    assert!(is_ready(&site.copy_of(&file).await));

    let mut list = site.list_on_disk().await;
    list.items[0].copy = Some(ItemCopy::Failed {
        streak: 1,
        retry_at: None,
        reason: "too long".to_string(),
    });
    write_manifest(&site.uploads(), &list).await.unwrap();
    site.pass().await;
    let failed = site.copy_of(&file).await;
    assert!(matches!(failed, PlainCopy::Failed { .. }), "{failed:?}");

    let again = site.upload("film", &film, PlaybackPart::Pictures).await;
    assert_eq!(again.unwrap(), file);
    assert!(is_ready(&site.copy_of(&file).await));
}

#[tokio::test]
async fn a_list_of_many_shows_small_pictures() {
    let site = Site::new().await;
    let (red, clip) = (fixture("red.png"), fixture("clip.mp4"));
    let photo = site.upload("red", &red, PlaybackPart::Pictures).await;
    let film = site.upload("clip", &clip, PlaybackPart::Pictures).await;
    let (photo, film) = (photo.unwrap(), film.unwrap());
    // It has the bytes of a photograph only at its beginning.
    let broken = site.photograph("broken").await;

    let list = site.uploaded(&[&photo, &film, &broken]).await.items;
    for (id, item) in [&photo, &film].into_iter().zip(&list) {
        let address = format!("/stream/playback/uploaded/{id}/small");
        assert_eq!(item.small.as_deref(), Some(&*address));
        let small = site.graphics.playback.file(UPLOADED, id, Version::Small);
        let small = small.await.expect("the small one");
        assert_eq!(small.mime, "image/jpeg");
        let bytes = std::fs::read(small.path).expect("its file");
        assert_eq!(crate::kinds::mime_of(&bytes), Some("image/jpeg"));
    }
    assert_eq!(list[2].small, None);
    let none = site
        .graphics
        .playback
        .file(UPLOADED, &broken, Version::Small);
    assert!(none.await.is_none());
    assert_eq!(site.halves(), 0);

    // They go together.
    site.unused_for(&photo, TimeDelta::days(31)).await;
    site.pass().await;
    let names = std::fs::read_dir(site.uploads()).unwrap();
    let names = names.map(|file| file.unwrap().file_name().into_string().unwrap());
    assert!(!names.into_iter().any(|name| name.starts_with(&photo)));
}
