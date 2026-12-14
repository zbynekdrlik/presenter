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

pub(crate) mod captions;
pub(crate) mod summarize;
#[cfg(test)]
pub(crate) mod test_support;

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
}

impl TalkConfig {
    pub(crate) fn from_values(enabled: Option<&str>, ytdlp: Option<&str>) -> Self {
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
            max_tokens: 16_000,
        }
    }

    pub(crate) fn from_env() -> Self {
        let enabled = std::env::var("PRESENTER_TALK_SUMMARY").ok();
        let ytdlp = std::env::var("PRESENTER_TALK_YTDLP").ok();
        let config = Self::from_values(enabled.as_deref(), ytdlp.as_deref());
        tracing::info!(
            target: "presenter::study::talk",
            enabled = config.enabled,
            ytdlp = %config.ytdlp.display(),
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

/// The summaries' service on `AppState`: its settings and the lock that runs
/// one summary at a time (a second waits; the page shows it as running).
#[derive(Debug)]
pub(crate) struct TalkSummaries {
    pub(crate) config: TalkConfig,
    pub(crate) job: Arc<Mutex<()>>,
}

impl TalkSummaries {
    pub(crate) fn new(config: TalkConfig) -> Self {
        Self {
            config,
            job: Arc::new(Mutex::new(())),
        }
    }

    pub(crate) fn from_env() -> Self {
        Self::new(TalkConfig::from_env())
    }
}

/// Why a summary cannot be started: the router's 409 / 422.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum TalkRefusal {
    #[error("{OFF}")]
    Off,
    #[error("{NOT_YOUTUBE}")]
    NotYoutube,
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
}
