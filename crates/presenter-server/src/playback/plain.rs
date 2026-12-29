//! The copy of a film or a song that every Chromium plays (#1188).
//!
//! OBS builds its browser with the licensed codecs; the usual builds of
//! Chromium, which vswitcher and streamer bring, have neither H.264 nor AAC.
//! `ffmpeg` makes a `webm` (VP9 with Opus) beside the original; the page takes
//! the one its browser plays (`presenter_core::PlainCopy`).
//!
//! It is a process of its own, because the files are other people's: a broken
//! one can end that process, never the service. It has the lowest priority and
//! two threads, so nobody notices it during a service; it may take its time.
//!
//! This part knows nothing of folders. What gets a copy, and when a failed one
//! is tried again, says `state/stream_copies.rs`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use thiserror::Error;
use tokio::process::Command;

use super::manifest::FileKind;

/// No film of a church takes this long; a converter that stands still ends here.
const LIMIT: Duration = Duration::from_secs(6 * 3600);

/// The picture as large as a screen at most: a plain Chromium decodes VP9 on the
/// processor.
const FILM: [&str; 24] = [
    "-map",
    "0:v:0",
    "-map",
    "0:a:0?",
    "-vf",
    "scale=w='min(iw,1920)':h=-2",
    "-pix_fmt",
    "yuv420p",
    "-c:v",
    "libvpx-vp9",
    "-crf",
    "28",
    "-b:v",
    "0",
    "-deadline",
    "good",
    "-cpu-used",
    "3",
    "-row-mt",
    "1",
    "-c:a",
    "libopus",
    "-b:a",
    "160k",
];
/// The first sound track; an `m4a` often brings the picture of its album too.
const SONG: [&str; 7] = ["-map", "0:a:0", "-vn", "-c:a", "libopus", "-b:a", "192k"];

/// Why there is no copy, as the editor says it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum NoCopy {
    #[error("na počítači chýba program ffmpeg")]
    NoProgram,
    #[error("súbor sa nedá previesť ({0})")]
    Refused(String),
    #[error("prevod trval príliš dlho")]
    TooLong,
    #[error("na kópiu nie je miesto (limit {limit_mib} MiB)")]
    NoRoom { limit_mib: u64 },
    #[error("kópia sa nedá uložiť ({0})")]
    Disk(String),
}

/// The program that converts.
#[derive(Debug, Clone)]
pub(crate) struct Converter {
    program: PathBuf,
}

impl Default for Converter {
    fn default() -> Self {
        Self::of("ffmpeg")
    }
}

impl Converter {
    pub(crate) fn of(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// Make the copy of `from` at `to`; answers its size.
    pub(crate) async fn make(&self, from: &Path, to: &Path, kind: FileKind) -> Result<u64, NoCopy> {
        let what: &[&str] = match kind {
            FileKind::Audio => &SONG,
            FileKind::Image | FileKind::Video => &FILM,
        };
        let work = Command::new("nice")
            .args(["-n", "19"])
            .arg(&self.program)
            .args(["-nostdin", "-v", "error", "-y", "-threads", "2", "-i"])
            .arg(from)
            .args(what)
            .args(["-map_metadata", "-1", "-threads", "2", "-f", "webm"])
            .arg(to)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output();
        let done = match tokio::time::timeout(LIMIT, work).await {
            Err(_) => return Err(NoCopy::TooLong),
            Ok(Err(err)) => return Err(NoCopy::Refused(err.to_string())),
            Ok(Ok(done)) => done,
        };
        if !done.status.success() {
            // `nice` answers 127 when there is no such program.
            return Err(match done.status.code() {
                Some(127) => NoCopy::NoProgram,
                _ => NoCopy::Refused(last_line(&done.stderr)),
            });
        }
        match tokio::fs::metadata(to).await {
            Ok(made) if made.len() > 0 => Ok(made.len()),
            Ok(_) => Err(NoCopy::Refused("prázdna kópia".to_string())),
            Err(err) => Err(NoCopy::Disk(err.to_string())),
        }
    }
}

/// The last thing the program said, short enough for the editor's line.
fn last_line(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().rev().find(|line| !line.trim().is_empty());
    line.unwrap_or("bez dôvodu")
        .trim()
        .chars()
        .take(160)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/e2e/fixtures/playback")
            .join(name)
    }

    /// The real program: a film with sound, one without, and a song.
    #[tokio::test]
    async fn a_film_and_a_song_get_a_copy_that_needs_no_licensed_codec() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (name, kind, codecs) in [
            ("film.mp4", FileKind::Video, vec!["vp9", "opus"]),
            ("clip.mp4", FileKind::Video, vec!["vp9"]),
            ("song.m4a", FileKind::Audio, vec!["opus"]),
        ] {
            let to = dir.path().join(format!("{name}.webm"));
            let made = Converter::default().make(&fixture(name), &to, kind).await;
            let size = made.unwrap_or_else(|why| panic!("{name}: {why}"));
            assert_eq!(size, std::fs::metadata(&to).expect("copy").len(), "{name}");
            let looked = std::process::Command::new("ffprobe")
                .args(["-v", "error", "-show_entries", "stream=codec_name"])
                .args(["-of", "csv=p=0"])
                .arg(&to)
                .output()
                .expect("ffprobe");
            let said = String::from_utf8_lossy(&looked.stdout).into_owned();
            let found: Vec<&str> = said.lines().map(str::trim).collect();
            assert_eq!(found, codecs, "{name}");
        }
    }

    #[tokio::test]
    async fn a_file_that_is_no_film_and_a_missing_program_say_why() {
        let dir = tempfile::tempdir().expect("tempdir");
        let from = dir.path().join("broken.mp4");
        std::fs::write(&from, b"no film at all").expect("write");
        let to = dir.path().join("copy.webm");
        let ffmpeg = Converter::default();
        let broken = ffmpeg.make(&from, &to, FileKind::Video).await;
        let why = broken.expect_err("no film");
        assert!(matches!(&why, NoCopy::Refused(said) if !said.is_empty()));
        // What the program said is for the log, not for the editor.
        assert_eq!(why.to_string(), "súbor sa nedá previesť");

        let nobody = Converter::of("/nowhere/ffmpeg");
        let missing = nobody.make(&from, &to, FileKind::Video).await;
        assert_eq!(missing, Err(NoCopy::NoProgram));
    }
}
