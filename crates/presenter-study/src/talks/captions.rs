//! A video's English captions through yt-dlp (#1080): manual captions when
//! the video has them, else YouTube's automatic ones, as `json3`, plus the
//! video's title and length from the same run. Only a checked video id ever
//! reaches the command line (the link the person pasted never does).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::process::Command;

use super::LOG_TARGET;

/// What yt-dlp gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Captions {
    pub(super) title: String,
    pub(super) duration_s: Option<u32>,
    pub(super) json3: String,
}

/// Why no captions came, in the words the page shows.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum CaptionFailure {
    #[error("Nástroj na titulky (yt-dlp) tu nie je nainštalovaný.")]
    Missing,
    #[error("YouTube neodpovedal včas — skús znova.")]
    Timeout,
    #[error("Video sa nedalo načítať: {0}")]
    Failed(String),
    /// No English track: the video's title and length come along (the
    /// audio path needs them); the text is what the page shows when the site
    /// has no speech-to-text key.
    #[error("Video nemá anglické titulky a prepis zvuku tu nie je nastavený.")]
    NoCaptions {
        title: String,
        duration_s: Option<u32>,
    },
}

#[derive(Deserialize)]
struct VideoInfo {
    #[serde(default)]
    title: String,
    #[serde(default)]
    duration: Option<f64>,
}

/// The arguments for one video (pure, so a test reads them).
pub(super) fn arguments(video_id: &str, dir: &Path) -> Vec<String> {
    vec![
        "--ignore-config".into(),
        "--no-cache-dir".into(),
        "--no-playlist".into(),
        "--skip-download".into(),
        "--write-subs".into(),
        "--write-auto-subs".into(),
        "--sub-langs".into(),
        "en.*".into(),
        "--sub-format".into(),
        "json3".into(),
        "--no-progress".into(),
        "--print-json".into(),
        "-o".into(),
        format!("{}/%(id)s", dir.display()),
        "--".into(),
        format!("https://www.youtube.com/watch?v={video_id}"),
    ]
}

/// The caption file to read: `<id>.en.json3` first (manual, or the automatic
/// English track), else any other English track yt-dlp wrote.
pub(super) fn pick_file(video_id: &str, names: &[String]) -> Option<String> {
    let exact = format!("{video_id}.en.json3");
    if names.contains(&exact) {
        return Some(exact);
    }
    let prefix = format!("{video_id}.en");
    let mut others: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with(&prefix) && name.ends_with(".json3"))
        .collect();
    others.sort();
    others.first().map(|name| (*name).clone())
}

/// The last line of yt-dlp's error output that says something, cut short
/// (shown on the page and logged).
pub(super) fn reason(stderr: &str) -> String {
    let line = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.starts_with("ERROR"))
        .or_else(|| stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("bez správy");
    line.chars().take(200).collect()
}

/// Run yt-dlp for `video_id` into a fresh folder under `work`, read what it
/// wrote and remove the folder.
pub(super) async fn fetch(
    ytdlp: &Path,
    video_id: &str,
    work: &Path,
    timeout: Duration,
) -> Result<Captions, CaptionFailure> {
    let dir = work.join(format!("talk-{video_id}-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|err| CaptionFailure::Failed(format!("dočasný priečinok: {err}")))?;
    let result = run(ytdlp, video_id, &dir, timeout).await;
    if let Err(err) = tokio::fs::remove_dir_all(&dir).await {
        tracing::warn!(target: LOG_TARGET, dir = %dir.display(), error = %err, "caption folder not removed");
    }
    result
}

/// One yt-dlp run with `args`, `timeout` at most (killed on drop): its
/// output, or why it gave none. A non-zero exit is a failure with the last
/// thing it said.
pub(super) async fn run_ytdlp(
    ytdlp: &Path,
    args: Vec<String>,
    timeout: Duration,
) -> Result<std::process::Output, CaptionFailure> {
    let child = Command::new(ytdlp)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                CaptionFailure::Missing
            }
            _ => CaptionFailure::Failed(err.to_string()),
        })?;
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| CaptionFailure::Timeout)?
        .map_err(|err| CaptionFailure::Failed(err.to_string()))?;
    if !output.status.success() {
        return Err(CaptionFailure::Failed(reason(&String::from_utf8_lossy(
            &output.stderr,
        ))));
    }
    Ok(output)
}

async fn run(
    ytdlp: &Path,
    video_id: &str,
    dir: &Path,
    timeout: Duration,
) -> Result<Captions, CaptionFailure> {
    let output = run_ytdlp(ytdlp, arguments(video_id, dir), timeout).await?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let info: VideoInfo = stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .ok_or_else(|| CaptionFailure::Failed("yt-dlp nevrátil údaje o videu".into()))?;
    let title = info.title.trim().to_string();
    let duration_s = info
        .duration
        .filter(|d| d.is_finite() && *d >= 0.0 && *d < f64::from(u32::MAX))
        .map(|d| d.round() as u32);
    let names = file_names(dir).await;
    let Some(file) = pick_file(video_id, &names) else {
        return Err(CaptionFailure::NoCaptions { title, duration_s });
    };
    let json3 = tokio::fs::read_to_string(dir.join(&file))
        .await
        .map_err(|err| CaptionFailure::Failed(format!("titulky sa nedali prečítať: {err}")))?;
    Ok(Captions {
        title,
        duration_s,
        json3,
    })
}

pub(super) async fn file_names(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return names;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_string());
        }
    }
    names
}

/// The folder summaries work in (the system's temporary folder).
pub(super) fn work_dir() -> PathBuf {
    std::env::temp_dir()
}

#[cfg(test)]
mod tests;
