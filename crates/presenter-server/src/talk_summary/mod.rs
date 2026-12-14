//! The summary of a recorded talk (#1080): a YouTube link → its English
//! captions (a pinned standalone yt-dlp the deploy installs) → ONE structured
//! call through the AI backend (`ai::client`) → points, verses and meaning in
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

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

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
    #[cfg(test)]
    pub(crate) fn from_values(enabled: Option<&str>, ytdlp: Option<&str>) -> Self {
        Self::with_daily_max(enabled, ytdlp, None)
    }

    #[cfg(test)]
    pub(crate) fn with_daily_max(
        enabled: Option<&str>,
        ytdlp: Option<&str>,
        daily_max: Option<&str>,
    ) -> Self {
        Self::with_speech(
            enabled,
            ytdlp,
            daily_max,
            speech::SpeechConfig::from_lookup(|_| None),
        )
    }

    fn with_speech(
        enabled: Option<&str>,
        ytdlp: Option<&str>,
        daily_max: Option<&str>,
        speech: speech::SpeechConfig,
    ) -> Self {
        let ytdlp = ytdlp
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_ytdlp);
        Self {
            enabled: enabled.map(str::trim) == Some("on"),
            ytdlp,
            fetch_timeout: Duration::from_secs(180),
            model_timeout: Duration::from_secs(300),
            max_tokens: 32_000,
            daily_max: daily_max
                .and_then(|raw| raw.trim().parse().ok())
                .unwrap_or(DEFAULT_DAILY_MAX),
            audio_timeout: Duration::from_secs(300),
            speech,
        }
    }

    pub(crate) fn from_env() -> Self {
        let enabled = std::env::var("PRESENTER_TALK_SUMMARY").ok();
        let ytdlp = std::env::var("PRESENTER_TALK_YTDLP").ok();
        let daily = std::env::var("PRESENTER_TALK_DAILY_MAX").ok();
        let speech = speech::SpeechConfig::from_lookup(|name| std::env::var(name).ok());
        let config = Self::with_speech(
            enabled.as_deref(),
            ytdlp.as_deref(),
            daily.as_deref(),
            speech,
        );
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

/// The summaries' service on `AppState`: its settings, the lock that runs
/// one summary at a time (a second waits; the page shows it as running), the
/// lock a start decides under (look up, count, create: two taps never start
/// two paid runs) and the summaries a job of THIS server holds.
#[derive(Debug)]
pub(crate) struct TalkSummaries {
    pub(crate) config: TalkConfig,
    pub(crate) job: Arc<Mutex<()>>,
    pub(crate) start: Mutex<()>,
    live: Arc<std::sync::Mutex<HashSet<i64>>>,
}

impl TalkSummaries {
    pub(crate) fn new(config: TalkConfig) -> Self {
        Self {
            config,
            job: Arc::new(Mutex::new(())),
            start: Mutex::new(()),
            live: Arc::new(std::sync::Mutex::new(HashSet::new())),
        }
    }

    fn live_set(&self) -> std::sync::MutexGuard<'_, HashSet<i64>> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A job of this server holds summary `id`.
    pub(crate) fn is_live(&self, id: i64) -> bool {
        self.live_set().contains(&id)
    }

    /// Mark `id` held until the returned guard drops (the job's end, a
    /// panic or an abort alike).
    pub(crate) fn hold(&self, id: i64) -> LiveGuard {
        self.live_set().insert(id);
        LiveGuard {
            live: self.live.clone(),
            id,
        }
    }

    pub(crate) fn from_env() -> Self {
        Self::new(TalkConfig::from_env())
    }
}

/// Holds a summary as live; dropping it lets go.
#[derive(Debug)]
pub(crate) struct LiveGuard {
    live: Arc<std::sync::Mutex<HashSet<i64>>>,
    id: i64,
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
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

    #[test]
    fn only_on_turns_it_on() {
        assert!(TalkConfig::from_values(Some("on"), None).enabled);
        assert!(TalkConfig::from_values(Some(" on "), None).enabled);
        for value in [None, Some(""), Some("off"), Some("1"), Some("ON!")] {
            assert!(!TalkConfig::from_values(value, None).enabled, "{value:?}");
        }
    }

    #[test]
    fn the_binary_is_the_setting_or_a_default() {
        let set = TalkConfig::from_values(None, Some("/opt/x/yt-dlp"));
        assert_eq!(set.ytdlp, PathBuf::from("/opt/x/yt-dlp"));
        let unset = TalkConfig::from_values(None, Some("  "));
        assert!(unset.ytdlp.ends_with("yt-dlp"));
    }

    #[test]
    fn the_daily_cap_is_the_setting_or_the_default() {
        assert_eq!(
            TalkConfig::from_values(None, None).daily_max,
            DEFAULT_DAILY_MAX
        );
        assert_eq!(
            TalkConfig::with_daily_max(None, None, Some(" 3 ")).daily_max,
            3
        );
        assert_eq!(
            TalkConfig::with_daily_max(None, None, Some("x")).daily_max,
            DEFAULT_DAILY_MAX
        );
    }

    #[test]
    fn a_summary_is_live_while_its_guard_lives() {
        let talk = TalkSummaries::new(TalkConfig::from_values(Some("on"), None));
        let guard = talk.hold(7);
        assert!(talk.is_live(7));
        assert!(!talk.is_live(8));
        drop(guard);
        assert!(!talk.is_live(7));
    }
}
