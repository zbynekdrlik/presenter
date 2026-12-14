//! Where a summary's text comes from (#1080): the video's English captions
//! first; a video without them and a site with a Soniox key → its audio
//! (yt-dlp, audio only, small opus) → Soniox async speech-to-text. Either way
//! the result is the same timed lines the model reads.
//!
//! Measured 14.12.2026 (the ticket's finding comment): on a TED talk with
//! human subtitles, YouTube's automatic captions 12.0 % word error, Soniox
//! `stt-async-v6` 8.1 %; the 2 h 17 min talk gave the same 20 points and 25
//! verses from the audio as from its captions (174 s transcription, $0.23).

use std::path::{Path, PathBuf};

use presenter_core::talk_summary::{caption_lines, token_lines, CaptionLine, TranscriptSource};

use super::captions::{self, CaptionFailure};
use super::speech::{self, MAX_AUDIO_S};
use super::TalkConfig;

/// The text of a talk: its lines, where they came from, its title and length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TalkText {
    pub(crate) title: String,
    pub(crate) duration_s: Option<u32>,
    pub(crate) lines: Vec<CaptionLine>,
    pub(crate) source: TranscriptSource,
}

/// yt-dlp's arguments for the audio alone (pure, so a test reads them): the
/// smallest-enough non-DRC opus/AAC stream (≤ 80 kbps: as accurate as the
/// 106 kbps one, half the upload), else the best audio there is. A stream
/// that is live now is skipped (it would download until the timeout).
pub(crate) fn audio_arguments(video_id: &str, dir: &Path) -> Vec<String> {
    vec![
        "--ignore-config".into(),
        "--no-cache-dir".into(),
        "--no-playlist".into(),
        "--no-progress".into(),
        "--match-filter".into(),
        "!is_live".into(),
        "-f".into(),
        "ba[abr<=80][format_id!*=drc]/ba".into(),
        "-o".into(),
        format!("{}/%(id)s.%(ext)s", dir.display()),
        "--".into(),
        format!("https://www.youtube.com/watch?v={video_id}"),
    ]
}

/// The downloaded audio: the one finished `<id>.<ext>` file in `names`.
pub(crate) fn pick_audio(video_id: &str, names: &[String]) -> Option<String> {
    let prefix = format!("{video_id}.");
    let mut found: Vec<&String> = names
        .iter()
        .filter(|name| {
            name.starts_with(&prefix)
                && !name.ends_with(".part")
                && !name.ends_with(".ytdl")
                && !name.ends_with(".json3")
        })
        .collect();
    found.sort();
    found.first().map(|name| (*name).clone())
}

/// A failed audio download in the page's words (yt-dlp's own reason, not
/// the captions' wording of the same failure).
fn audio_failure(err: &CaptionFailure) -> String {
    match err {
        CaptionFailure::Missing => {
            "Nástroj na sťahovanie z YouTube (yt-dlp) tu nie je nainštalovaný.".into()
        }
        CaptionFailure::Timeout => "Zvuk videa sa nestiahol včas — skús znova.".into(),
        CaptionFailure::Failed(reason) => format!("Zvuk videa sa nedal stiahnuť: {reason}"),
        CaptionFailure::NoCaptions { .. } => "Zvuk videa sa nedal stiahnuť.".into(),
    }
}

/// What the page says for a talk too long for speech-to-text.
fn too_long(duration_s: u32) -> String {
    format!(
        "Video nemá anglické titulky a na prepis zvuku je pridlhé ({} min, najviac {} min).",
        duration_s / 60,
        MAX_AUDIO_S / 60
    )
}

/// The talk's text; `Err` = the Slovak reason to store.
pub(crate) async fn talk_text(
    config: &TalkConfig,
    video: &str,
    work: &Path,
) -> Result<TalkText, String> {
    match captions::fetch(&config.ytdlp, video, work, config.fetch_timeout).await {
        Ok(got) => {
            let lines = caption_lines(&got.json3).map_err(|err| {
                tracing::warn!(target: "presenter::study::talk", video, error = %err, "captions unreadable");
                "Titulky videa sa nedali prečítať.".to_string()
            })?;
            tracing::info!(target: "presenter::study::talk", video, lines = lines.len(), "text from the captions");
            Ok(TalkText {
                title: got.title,
                duration_s: got.duration_s,
                lines,
                source: TranscriptSource::Captions,
            })
        }
        Err(CaptionFailure::NoCaptions { title, duration_s }) => {
            let has_key = config.speech.key.is_some();
            tracing::info!(target: "presenter::study::talk", video, duration_s, has_key, "no English captions");
            if !has_key {
                return Err(CaptionFailure::NoCaptions { title, duration_s }.to_string());
            }
            if let Some(long) = duration_s.filter(|d| *d > MAX_AUDIO_S) {
                return Err(too_long(long));
            }
            let lines = audio_lines(config, video, work).await?;
            Ok(TalkText {
                title,
                duration_s,
                lines,
                source: TranscriptSource::Audio,
            })
        }
        Err(err) => {
            tracing::warn!(target: "presenter::study::talk", video, error = ?err, "captions not fetched");
            Err(err.to_string())
        }
    }
}

/// The audio downloaded into a fresh folder (removed after) and transcribed.
async fn audio_lines(
    config: &TalkConfig,
    video: &str,
    work: &Path,
) -> Result<Vec<CaptionLine>, String> {
    let dir = work.join(format!("talk-audio-{video}-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|err| format!("Dočasný priečinok sa nedal vytvoriť: {err}"))?;
    let result = download_and_transcribe(config, video, &dir).await;
    if let Err(err) = tokio::fs::remove_dir_all(&dir).await {
        tracing::warn!(target: "presenter::study::talk", dir = %dir.display(), error = %err, "audio folder not removed");
    }
    result
}

async fn download_and_transcribe(
    config: &TalkConfig,
    video: &str,
    dir: &Path,
) -> Result<Vec<CaptionLine>, String> {
    let started = std::time::Instant::now();
    let audio = download(config, video, dir).await.map_err(|err| {
        tracing::warn!(target: "presenter::study::talk", video, error = ?err, "audio not downloaded");
        audio_failure(&err)
    })?;
    let bytes = tokio::fs::metadata(&audio)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    tracing::info!(
        target: "presenter::study::talk",
        video,
        file = %audio.display(),
        bytes,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "audio downloaded"
    );
    let transcript = speech::transcribe(&config.speech, &audio)
        .await
        .map_err(|err| err.to_string())?;
    let lines = token_lines(&transcript.tokens);
    if lines.is_empty() {
        tracing::warn!(target: "presenter::study::talk", video, tokens = transcript.tokens.len(), "the transcript holds no words");
        return Err("V zvuku videa sa nenašla žiadna reč.".into());
    }
    tracing::info!(target: "presenter::study::talk", video, lines = lines.len(), "text from the audio");
    Ok(lines)
}

async fn download(config: &TalkConfig, video: &str, dir: &Path) -> Result<PathBuf, CaptionFailure> {
    captions::run_ytdlp(
        &config.ytdlp,
        audio_arguments(video, dir),
        config.audio_timeout,
    )
    .await?;
    let names = captions::file_names(dir).await;
    pick_audio(video, &names)
        .map(|name| dir.join(name))
        .ok_or_else(|| {
            CaptionFailure::Failed(
                "yt-dlp nezapísal žiadny zvuk (živé vysielanie sa prepísať nedá)".into(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_audio_run_asks_for_a_small_non_drc_stream_of_the_checked_id_only() {
        let args = audio_arguments("5Ct8xlTMhiY", Path::new("/tmp/w"));
        assert_eq!(args[0], "--ignore-config");
        assert!(args.contains(&"ba[abr<=80][format_id!*=drc]/ba".to_string()));
        assert!(!args.contains(&"--skip-download".to_string()));
        let filter = args
            .iter()
            .position(|a| a == "--match-filter")
            .map(|i| &args[i + 1]);
        assert_eq!(
            filter.map(String::as_str),
            Some("!is_live"),
            "never a live stream"
        );
        assert_eq!(args[args.len() - 2], "--");
        assert_eq!(
            args.last().map(String::as_str),
            Some("https://www.youtube.com/watch?v=5Ct8xlTMhiY")
        );
        let template = args.iter().position(|a| a == "-o").map(|i| &args[i + 1]);
        assert_eq!(template.map(String::as_str), Some("/tmp/w/%(id)s.%(ext)s"));
    }

    #[test]
    fn the_finished_audio_file_is_picked_never_a_part() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            pick_audio(
                "VIDEOID0001",
                &names(&["VIDEOID0001.webm.part", "VIDEOID0001.webm"])
            ),
            Some("VIDEOID0001.webm".into())
        );
        assert_eq!(
            pick_audio("VIDEOID0001", &names(&["VIDEOID0001.webm.part"])),
            None
        );
        assert_eq!(
            pick_audio("VIDEOID0001", &names(&["OTHERID0001.m4a"])),
            None
        );
    }

    #[test]
    fn an_audio_failure_names_yt_dlp_reason_once() {
        assert_eq!(
            audio_failure(&CaptionFailure::Failed("ERROR: 403".into())),
            "Zvuk videa sa nedal stiahnuť: ERROR: 403"
        );
        assert!(audio_failure(&CaptionFailure::Timeout).contains("nestiahol včas"));
        assert!(audio_failure(&CaptionFailure::Missing).contains("yt-dlp"));
    }

    #[test]
    fn a_talk_over_soniox_limit_is_refused_in_minutes() {
        assert_eq!(
            too_long(18_060),
            "Video nemá anglické titulky a na prepis zvuku je pridlhé (301 min, najviac 300 min)."
        );
    }
}
