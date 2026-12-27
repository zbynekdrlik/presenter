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

use std::time::Duration;

use crate::config::Shared;
use crate::jobs::JobBoard;
use presenter_ai::{Limits, Question, WebSearch};
use presenter_kit::Env;
use serde_json::Value;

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
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        let config = Self {
            enabled: env.text("PRESENTER_STUDY_PLACES_AI").as_deref() == Some("on"),
            daily_max: env
                .parsed("PRESENTER_STUDY_PLACES_DAILY_MAX")
                .unwrap_or(DEFAULT_DAILY_MAX),
            model_timeout: Duration::from_secs(180),
            max_tokens: 12_000,
            search_results: 6,
            search_uses: 3,
            oembed_url: env.text_or(
                "PRESENTER_STUDY_PLACES_OEMBED_URL",
                "https://www.youtube.com/oembed",
            ),
            wikidata_url: env.text_or(
                "PRESENTER_STUDY_PLACES_WIKIDATA_URL",
                "https://www.wikidata.org/w/api.php",
            ),
            commons_url: env.text_or(
                "PRESENTER_STUDY_PLACES_COMMONS_URL",
                "https://commons.wikimedia.org/w/api.php",
            ),
            peer_url: shared.sync_peer_url.clone(),
            peer_timeout: Duration::from_secs(5),
        };
        tracing::info!(
            target: "presenter::study::places",
            enabled = config.enabled,
            daily_max = config.daily_max,
            "place stories configured"
        );
        config
    }
}

impl PlaceStoryConfig {
    pub(crate) fn question<'a>(&self, messages: &'a [Value], shape: Value) -> Question<'a> {
        Question {
            messages,
            shape,
            web: None,
            limits: Limits {
                max_tokens: self.max_tokens,
                timeout: self.model_timeout,
            },
        }
    }

    pub(crate) fn web_question<'a>(&self, messages: &'a [Value], shape: Value) -> Question<'a> {
        Question {
            web: Some(WebSearch {
                results: self.search_results,
                uses: self.search_uses,
            }),
            ..self.question(messages, shape)
        }
    }
}

/// The stories' service on `AppState`. Stories, captions and questions share
/// one board and one daily limit.
#[derive(Debug)]
pub(crate) struct PlaceStories {
    pub(crate) config: PlaceStoryConfig,
    pub(crate) jobs: JobBoard,
    pub(crate) http: reqwest::Client,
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
            jobs: JobBoard::new(RUNNING_AT_ONCE),
            http,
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
