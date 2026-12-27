//! The summary of a recorded talk (#1080): a YouTube link → its English
//! captions (a pinned standalone yt-dlp the deploy installs) → ONE structured
//! call through the AI backend (`presenter-ai`) → points, verses and meaning in
//! Slovak, stored in `talk_summaries` and read on the Study page.
//!
//! A summary runs in its OWN task, one at a time: a two-hour talk takes
//! longer than the Cloudflare tunnel holds a request (100 s), so the POST
//! answers with the row in `running` and the page reads it again.
//!
//! Settings (read once at start):
//! - `PRESENTER_TALK_SUMMARY`: `on` = this site runs summaries (paid AI); any
//!   other value or unset = off (PP until the owner allows paid AI there).
//! - `PRESENTER_TALK_YTDLP`: the yt-dlp binary (default `yt-dlp` next to the
//!   server's binary, as the deploy installs it; tests a fake script).
//! - the audio path of a video without captions: `speech.rs` (the Soniox key
//!   of `listen.env`, `PRESENTER_TALK_STT_MODEL`, `PRESENTER_TALK_STT_URL`).

pub(crate) mod captions;
pub(crate) mod source;
pub(crate) mod speech;
pub(crate) mod summarize;
#[cfg(test)]
pub(crate) mod test_support;

use std::path::PathBuf;
use std::time::Duration;

use crate::config::Shared;
use crate::jobs::JobBoard;
use presenter_kit::Env;

/// What the page says while the site does not run summaries.
pub(crate) const OFF: &str =
    "Zhrnutie videa tu nie je zapnuté (platená AI, zapína ju len správca).";
/// A link that is not a YouTube video.
pub(crate) const NOT_YOUTUBE: &str = "Toto nie je odkaz na video na YouTube.";
/// A summary a restart cut off.
pub(crate) const CUT_OFF: &str = "Zhrnutie prerušil reštart servera — skús znova.";
/// A `running` row no job of this server holds (its end could not be stored).
pub(crate) const ORPHANED: &str = "Zhrnutie sa nedokončilo — skús znova.";
/// At most this many summaries are started per local day (paid AI), unless
/// `PRESENTER_TALK_DAILY_MAX` says otherwise.
pub(crate) const DEFAULT_DAILY_MAX: u32 = 20;

/// The summaries' settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TalkConfig {
    pub(crate) enabled: bool,
    pub(crate) ytdlp: PathBuf,
    /// How long yt-dlp may take for the captions.
    pub(crate) fetch_timeout: Duration,
    /// How long the model may take for the summary.
    pub(crate) model_timeout: Duration,
    /// The model's reply cap.
    pub(crate) max_tokens: u32,
    /// Summaries started per local day at most (each is a paid call).
    pub(crate) daily_max: u32,
    /// How long yt-dlp may take for the audio of a video without captions.
    pub(crate) audio_timeout: Duration,
    /// Speech-to-text of a video without captions (no key = none).
    pub(crate) speech: speech::SpeechConfig,
}

impl TalkConfig {
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        let config = Self {
            enabled: env.text("PRESENTER_TALK_SUMMARY").as_deref() == Some("on"),
            ytdlp: env
                .path("PRESENTER_TALK_YTDLP")
                .unwrap_or_else(default_ytdlp),
            fetch_timeout: Duration::from_secs(180),
            model_timeout: Duration::from_secs(300),
            max_tokens: 32_000,
            daily_max: env
                .parsed("PRESENTER_TALK_DAILY_MAX")
                .unwrap_or(DEFAULT_DAILY_MAX),
            audio_timeout: Duration::from_secs(300),
            speech: speech::SpeechConfig::read(env, shared),
        };
        tracing::info!(
            target: "presenter::study::talk",
            enabled = config.enabled,
            ytdlp = %config.ytdlp.display(),
            daily_max = config.daily_max,
            audio_path = config.speech.key.is_some(),
            stt_model = %config.speech.model,
            stt_url = %config.speech.api_url,
            "talk summaries configured"
        );
        config
    }
}

/// `yt-dlp` next to the running binary (the deploy puts it there), else the
/// bare name (PATH).
fn default_ytdlp() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("yt-dlp")))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("yt-dlp"))
}

/// The summaries' service on `AppState`. One summary runs at a time, a second
/// waits and the page shows it as running. A job's key is the video.
#[derive(Debug)]
pub(crate) struct TalkSummaries {
    pub(crate) config: TalkConfig,
    pub(crate) jobs: JobBoard,
}

impl TalkSummaries {
    pub(crate) fn new(config: TalkConfig) -> Self {
        Self {
            config,
            jobs: JobBoard::new(1),
        }
    }
}

/// Why a summary cannot be started: the router's 409 / 422 / 429.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum TalkRefusal {
    #[error("{OFF}")]
    Off,
    #[error("{NOT_YOUTUBE}")]
    NotYoutube,
    #[error("Dnes už bolo urobených {0} zhrnutí (denný limit platenej AI) — skús zajtra.")]
    DailyCap(u32),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(variables: &[(&str, &str)]) -> TalkConfig {
        let env = Env::of(variables);
        TalkConfig::read(&env, &Shared::read(&env))
    }

    #[test]
    fn only_on_turns_it_on() {
        let enabled = |value| config(&[("PRESENTER_TALK_SUMMARY", value)]).enabled;
        assert!(enabled("on"));
        assert!(enabled(" on "));
        for value in ["", "off", "1", "ON!"] {
            assert!(!enabled(value), "{value:?}");
        }
        assert!(!config(&[]).enabled);
    }

    #[test]
    fn the_binary_is_the_setting_or_a_default() {
        let set = config(&[("PRESENTER_TALK_YTDLP", "/opt/x/yt-dlp")]);
        assert_eq!(set.ytdlp, PathBuf::from("/opt/x/yt-dlp"));
        let unset = config(&[("PRESENTER_TALK_YTDLP", "  ")]);
        assert!(unset.ytdlp.ends_with("yt-dlp"));
    }

    #[test]
    fn the_daily_cap_is_the_setting_or_the_default() {
        let cap = |value| config(&[("PRESENTER_TALK_DAILY_MAX", value)]).daily_max;
        assert_eq!(config(&[]).daily_max, DEFAULT_DAILY_MAX);
        assert_eq!(cap(" 3 "), 3);
        assert_eq!(cap("x"), DEFAULT_DAILY_MAX);
    }
}
