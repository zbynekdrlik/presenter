//! yt-dlp is replaced by a small shell script that behaves like it: it reads
//! the `-o` template, writes the caption files a real run would and prints
//! the video's JSON. Never a real YouTube request.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;

use crate::talks::test_support::{fake_ytdlp, JSON3};

fn fake(dir: &Path, files: &[&str], exit: i32, stderr: &str, sleep: u32) -> PathBuf {
    fake_ytdlp(dir, files, exit, stderr, sleep, 8258.4)
}

#[tokio::test]
async fn the_english_captions_title_and_length_are_read_and_the_folder_removed() {
    let bin = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ytdlp = fake(
        bin.path(),
        &["en-orig.json3", "en.json3"],
        0,
        "WARNING: x",
        0,
    );
    let got = fetch(&ytdlp, "VIDEOID0001", work.path(), Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(got.title, "A talk");
    assert_eq!(got.duration_s, Some(8258));
    assert_eq!(got.json3, JSON3);
    assert_eq!(
        std::fs::read_dir(work.path()).unwrap().count(),
        0,
        "no folder left"
    );
}

#[tokio::test]
async fn no_caption_file_is_no_captions() {
    let bin = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ytdlp = fake(bin.path(), &[], 0, "", 0);
    let got = fetch(&ytdlp, "VIDEOID0001", work.path(), Duration::from_secs(10)).await;
    assert_eq!(
        got,
        Err(CaptionFailure::NoCaptions {
            title: "A talk".into(),
            duration_s: Some(8258),
        }),
        "the title and length come along for the audio path"
    );
}

#[tokio::test]
async fn a_failed_run_names_its_error_line() {
    let bin = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ytdlp = fake(
        bin.path(),
        &[],
        1,
        "ERROR: [youtube] VIDEOID0001: Video unavailable",
        0,
    );
    let got = fetch(&ytdlp, "VIDEOID0001", work.path(), Duration::from_secs(10)).await;
    assert_eq!(
        got,
        Err(CaptionFailure::Failed(
            "ERROR: [youtube] VIDEOID0001: Video unavailable".into()
        ))
    );
}

#[tokio::test]
async fn a_missing_binary_and_a_slow_one_are_told_apart() {
    let work = tempfile::tempdir().unwrap();
    let missing = fetch(
        Path::new("/nonexistent/yt-dlp"),
        "VIDEOID0001",
        work.path(),
        Duration::from_secs(10),
    )
    .await;
    assert_eq!(missing, Err(CaptionFailure::Missing));
    let bin = tempfile::tempdir().unwrap();
    let slow = fake(bin.path(), &["en.json3"], 0, "", 5);
    let got = fetch(
        &slow,
        "VIDEOID0001",
        work.path(),
        Duration::from_millis(300),
    )
    .await;
    assert_eq!(got, Err(CaptionFailure::Timeout));
}

#[test]
fn only_the_checked_id_reaches_the_command_line() {
    let args = arguments("5Ct8xlTMhiY", Path::new("/tmp/w"));
    assert_eq!(
        args.last().unwrap(),
        "https://www.youtube.com/watch?v=5Ct8xlTMhiY"
    );
    assert_eq!(
        args[args.len() - 2],
        "--",
        "the link can never be read as an option"
    );
    assert!(args.contains(&"--ignore-config".to_string()));
    assert!(
        args.contains(&"--no-cache-dir".to_string()),
        "nothing kept between runs"
    );
    assert!(args.contains(&"/tmp/w/%(id)s".to_string()));
}

#[test]
fn the_plain_english_track_wins() {
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        pick_file("ID", &names(&["ID.en-orig.json3", "ID.en.json3"])).as_deref(),
        Some("ID.en.json3")
    );
    assert_eq!(
        pick_file("ID", &names(&["ID.en-US.json3", "ID.en-GB.json3"])).as_deref(),
        Some("ID.en-GB.json3")
    );
    assert_eq!(
        pick_file("ID", &names(&["ID.sk.json3", "ID.live_chat.json"])),
        None
    );
}

#[test]
fn the_reason_is_the_last_error_line() {
    assert_eq!(reason("WARNING: a\nERROR: b\nnoise\n"), "ERROR: b");
    assert_eq!(reason("only this\n\n"), "only this");
    assert_eq!(reason(""), "bez správy");
    assert_eq!(reason(&"ERROR: x".repeat(100)).chars().count(), 200);
}
