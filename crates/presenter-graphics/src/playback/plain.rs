//! The copy of a film or a song that every Chromium plays (#1188), and the small
//! picture of a photograph or a film for the editor's list (#1202).
//!
//! OBS builds its browser with the licensed codecs; the usual builds of
//! Chromium, which vswitcher and streamer bring, have neither H.264 nor AAC.
//! `ffmpeg` makes a `webm` (VP9 with Opus) beside the original; the page takes
//! the one its browser plays (`presenter_core::PlainCopy`).
//!
//! It is a process of its own, because the files are other people's: a broken
//! one can end that process, never the service. The service's limit of the
//! processor (`CPUQuota`, three cores) counts both together, and `nice` does not
//! help against a limit; so the program gets one thread. When memory runs out,
//! the kernel ends the program and not the service.
//!
//! This part knows nothing of folders. What gets a copy, and when a failed one
//! is tried again, says `copies.rs`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use thiserror::Error;
use tokio::process::{Child, Command};

use super::manifest::FileKind;

/// One thread makes about 20 pictures a second, so this is a film of four hours.
/// A program that stands still ends here too.
const LIMIT: Duration = Duration::from_secs(6 * 3600);

/// The picture as large as a screen at most: a plain Chromium decodes VP9 on the
/// processor. `realtime` with 7 costs a sixth of `good` with 3 and looks the
/// same (measured on 1080p: SSIM 0.993 both, the file 11 % larger).
const FILM: [&str; 22] = [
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
    "realtime",
    "-cpu-used",
    "7",
    "-c:a",
    "libopus",
    "-b:a",
    "160k",
];
/// The first sound track; an `m4a` often brings the picture of its album too.
const SONG: [&str; 7] = ["-map", "0:a:0", "-vn", "-c:a", "libopus", "-b:a", "192k"];

/// A few of them fill the row of a telephone. The likeliest of the first second,
/// because films begin in the dark.
const SMALL: [&str; 10] = [
    "-map",
    "0:v:0",
    "-vf",
    "thumbnail=30,scale=w='min(iw,240)':h=-2",
    "-frames:v",
    "1",
    "-c:v",
    "mjpeg",
    "-q:v",
    "5",
];
/// Somebody waits for it.
const SMALL_LIMIT: Duration = Duration::from_secs(20);

/// Why there is no copy, as the editor says it. The details are for the log.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(super) enum NoCopy {
    #[error("na počítači chýba program na prevod (ffmpeg)")]
    NoProgram,
    #[error("súbor sa nedá previesť")]
    Refused(String),
    #[error("prevod trval príliš dlho")]
    TooLong,
    #[error("na kópiu nie je miesto")]
    NoRoom,
    #[error("kópia sa nedá uložiť")]
    Disk(String),
}

/// The program that converts.
#[derive(Debug, Clone)]
pub(super) struct Converter {
    program: PathBuf,
    limit: Duration,
}

impl Default for Converter {
    fn default() -> Self {
        Self::of("ffmpeg")
    }
}

impl Converter {
    pub(super) fn of(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            limit: LIMIT,
        }
    }

    #[cfg(test)]
    pub(super) fn within(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// Make the copy of `from` at `to`; answers its size.
    pub(super) async fn make(&self, from: &Path, to: &Path, kind: FileKind) -> Result<u64, NoCopy> {
        let how: &[&str] = match kind {
            FileKind::Audio => &SONG,
            FileKind::Image | FileKind::Video => &FILM,
        };
        self.run(from, how, "webm", to, self.limit).await
    }

    /// The same for the small picture.
    pub(super) async fn make_small(&self, from: &Path, to: &Path) -> Result<u64, NoCopy> {
        let limit = self.limit.min(SMALL_LIMIT);
        self.run(from, &SMALL, "mjpeg", to, limit).await
    }

    /// What is made is safe on the disk. The program ends when nobody waits for it
    /// any more.
    async fn run(
        &self,
        from: &Path,
        how: &[&str],
        format: &str,
        to: &Path,
        limit: Duration,
    ) -> Result<u64, NoCopy> {
        let program = Command::new("nice")
            .args(["-n", "19"])
            .arg(&self.program)
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(from)
            .args(how)
            .args(["-map_metadata", "-1", "-threads", "1", "-f", format])
            .arg(to)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| NoCopy::Refused(err.to_string()))?;
        first_to_go(&program).await;
        let work = program.wait_with_output();
        let done = match tokio::time::timeout(limit, work).await {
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
        match flushed(to).await {
            Ok(0) => Err(NoCopy::Refused("an empty copy".to_string())),
            Ok(size) => Ok(size),
            Err(err) => Err(NoCopy::Disk(err.to_string())),
        }
    }
}

/// When memory runs out, the kernel ends this program first.
async fn first_to_go(program: &Child) {
    let Some(id) = program.id() else {
        return;
    };
    let score = format!("/proc/{id}/oom_score_adj");
    if let Err(err) = tokio::fs::write(&score, "1000").await {
        tracing::debug!(error = %err, "playback: the converter is not the first to go");
    }
}

/// The file's size, once it is really on the disk.
async fn flushed(path: &Path) -> std::io::Result<u64> {
    let file = tokio::fs::File::open(path).await?;
    file.sync_all().await?;
    Ok(file.metadata().await?.len())
}

/// The last thing the program said, short enough for a line of the log.
fn last_line(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().rev().find(|line| !line.trim().is_empty());
    line.unwrap_or("no reason")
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
    async fn a_photograph_and_a_film_get_a_small_picture() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["red.png", "clip.mp4", "iphone.mov"] {
            let to = dir.path().join(format!("{name}.jpg"));
            let made = Converter::default().make_small(&fixture(name), &to).await;
            let size = made.unwrap_or_else(|why| panic!("{name}: {why}"));
            let picture = std::fs::read(&to).expect("the picture");
            assert_eq!(size, picture.len() as u64, "{name}");
            assert_eq!(
                crate::kinds::mime_of(&picture),
                Some("image/jpeg"),
                "{name}"
            );
        }
        let song = fixture("low.mp3");
        let none = dir.path().join("none.jpg");
        let none = Converter::default().make_small(&song, &none).await;
        assert!(matches!(none, Err(NoCopy::Refused(_))));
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
