//! #1089: what the study reader's place sheet tells about a place, made by
//! the AI at the first tap, stored, and remade on "Aktualizovať": the era
//! SCENE of a chapter (`scene.rs`) and the ARTICLE of a place (`article.rs`,
//! one call with OpenRouter's web search, then its videos and photos checked
//! and gathered in `media.rs`). Before a paid call the site asks its sync
//! peer for a stored copy (`peer.rs`, the #1051 pattern).
//!
//! Settings (read once at start):
//! - `PRESENTER_STUDY_PLACES_AI`: `on` = this site makes stories (paid AI);
//!   anything else = off (the sheet shows the map base, photos and verses).
//! - `PRESENTER_STUDY_PLACES_DAILY_MAX`: paid AI calls per local day (40).
//! - `PRESENTER_STUDY_PLACES_OEMBED_URL` / `_WIKIDATA_URL` / `_COMMONS_URL`:
//!   YouTube oEmbed, Wikidata and Commons APIs (tests point them at fakes).

pub(crate) mod article;
pub(crate) mod captions;
pub(crate) mod media;
pub(crate) mod peer;
pub(crate) mod person;
pub(crate) mod photo_choice;
pub(crate) mod question;
pub(crate) mod scene;
#[cfg(test)]
mod tests;
pub(crate) mod thing;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, Semaphore};

/// Paid AI calls per local day unless `PRESENTER_STUDY_PLACES_DAILY_MAX` says
/// otherwise (owner-approved design: 40).
pub(crate) const DEFAULT_DAILY_MAX: u32 = 40;
/// Stories made at once per site.
pub(crate) const RUNNING_AT_ONCE: usize = 2;

/// What the sheet says while the site does not make stories.
pub(crate) const OFF: &str = "AI tu nie je zapnutá — zobrazujem len mapu, fotky a verše.";
/// A story a restart cut off.
pub(crate) const CUT_OFF: &str = "Prerušil ho reštart servera.";

/// The stories' settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaceStoryConfig {
    pub(crate) enabled: bool,
    pub(crate) daily_max: u32,
    /// How long one AI call may take.
    pub(crate) model_timeout: Duration,
    /// The reply cap of one call.
    pub(crate) max_tokens: u32,
    /// Results per web search, and searches per article.
    pub(crate) search_results: u32,
    pub(crate) search_uses: u32,
    pub(crate) oembed_url: String,
    pub(crate) wikidata_url: String,
    pub(crate) commons_url: String,
    /// The other site (`PRESENTER_SYNC_PEER_URL`), asked before a paid call.
    pub(crate) peer_url: Option<String>,
    /// How long the sync peer may take to answer.
    pub(crate) peer_timeout: Duration,
}

impl PlaceStoryConfig {
    /// The settings from `lookup(name)` (the environment in production).
    pub(crate) fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let text = |name: &str, default: &str| {
            lookup(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| default.to_string())
        };
        Self {
            enabled: lookup("PRESENTER_STUDY_PLACES_AI").map(|v| v.trim().to_string())
                == Some("on".to_string()),
            daily_max: lookup("PRESENTER_STUDY_PLACES_DAILY_MAX")
                .and_then(|raw| raw.trim().parse().ok())
                .unwrap_or(DEFAULT_DAILY_MAX),
            model_timeout: Duration::from_secs(180),
            max_tokens: 12_000,
            search_results: 6,
            search_uses: 3,
            oembed_url: text(
                "PRESENTER_STUDY_PLACES_OEMBED_URL",
                "https://www.youtube.com/oembed",
            ),
            wikidata_url: text(
                "PRESENTER_STUDY_PLACES_WIKIDATA_URL",
                "https://www.wikidata.org/w/api.php",
            ),
            commons_url: text(
                "PRESENTER_STUDY_PLACES_COMMONS_URL",
                "https://commons.wikimedia.org/w/api.php",
            ),
            peer_url: lookup("PRESENTER_SYNC_PEER_URL")
                .map(|url| url.trim().trim_end_matches('/').to_string())
                .filter(|url| !url.is_empty()),
            peer_timeout: Duration::from_secs(5),
        }
    }

    pub(crate) fn from_env() -> Self {
        let config = Self::from_lookup(|name| std::env::var(name).ok());
        tracing::info!(
            target: "presenter::study::places",
            enabled = config.enabled,
            daily_max = config.daily_max,
            "place stories configured"
        );
        config
    }
}

/// The stories' service on `AppState`: its settings, the lock a start
/// decides under (look up, peer, count, begin: two taps never start two
/// paid runs of one key), the jobs that may run at once and the keys a job
/// of THIS server holds.
#[derive(Debug)]
pub(crate) struct PlaceStories {
    pub(crate) config: PlaceStoryConfig,
    pub(crate) start: Mutex<()>,
    pub(crate) jobs: Arc<Semaphore>,
    pub(crate) http: reqwest::Client,
    /// Holders per key: a job ending while the next one (an update) starts
    /// must not let go of the new one's mark.
    live: Arc<std::sync::Mutex<HashMap<String, usize>>>,
}

impl PlaceStories {
    pub(crate) fn new(config: PlaceStoryConfig) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!(
                "Presenter/",
                env!("CARGO_PKG_VERSION"),
                " (church Bible study reader)"
            ))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            config,
            start: Mutex::new(()),
            jobs: Arc::new(Semaphore::new(RUNNING_AT_ONCE)),
            http,
            live: Arc::new(std::sync::Mutex::new(HashMap::new())),
        }
    }

    pub(crate) fn from_env() -> Self {
        Self::new(PlaceStoryConfig::from_env())
    }

    fn live_set(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A job of this server holds the story `key` (its stored text).
    pub(crate) fn is_live(&self, key: &str) -> bool {
        self.live_set().get(key).is_some_and(|holders| *holders > 0)
    }

    /// Hold `key` until the returned guard drops (the job's end, a panic or
    /// an abort alike).
    pub(crate) fn hold(&self, key: &str) -> LiveGuard {
        *self.live_set().entry(key.to_string()).or_insert(0) += 1;
        LiveGuard {
            live: self.live.clone(),
            key: key.to_string(),
        }
    }
}

/// Holds a story as live; dropping it lets go.
#[derive(Debug)]
pub(crate) struct LiveGuard {
    live: Arc<std::sync::Mutex<HashMap<String, usize>>>,
    key: String,
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        let mut live = self
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(holders) = live.get_mut(&self.key) {
            *holders = holders.saturating_sub(1);
            if *holders == 0 {
                live.remove(&self.key);
            }
        }
    }
}

/// Why a story cannot be started: the router's 409 / 429.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum StoryRefusal {
    #[error("{OFF}")]
    Off,
    #[error("Dnes už bolo použitých {0} AI volaní pre miesta (denný limit) — skús zajtra.")]
    DailyCap(u32),
}
