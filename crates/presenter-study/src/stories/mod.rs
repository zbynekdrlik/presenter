//! What the AI wrote for a sheet, made at the first tap, stored, and made again
//! on "Aktualizovať" (#1089): the article of a place or a thing with its videos
//! and photos, the era scene of a chapter, what a person is known for, the
//! photo captions in Slovak (#1117) and the answers to a reader's own questions
//! (#1101).
//!
//! Before a paid call the other hall's server is asked for its copy, so nothing
//! is paid twice. Stories, captions and questions share one board, so two taps
//! never pay twice either, and one daily limit. No Bible text is ever sent:
//! names, coordinates and references only.
//!
//! Settings:
//! - `PRESENTER_STUDY_PLACES_AI`: `on` = this site makes stories (paid AI);
//!   anything else = off (the sheet shows the map base, photos and verses).
//! - `PRESENTER_STUDY_PLACES_DAILY_MAX`: paid AI calls per local day (40).
//! - `PRESENTER_STUDY_PLACES_OEMBED_URL` / `_WIKIDATA_URL` / `_COMMONS_URL`:
//!   YouTube oEmbed, Wikidata and Commons APIs (tests point them at fakes).

mod article;
mod captions;
mod links;
mod media;
mod person;
mod photo_choice;
mod questions;
mod scene;
mod subject;
#[cfg(test)]
mod tests;
mod thing;
mod written;

use std::sync::Arc;
use std::time::Duration;

use presenter_ai::{Ai, AiInUse, Limits, Question, WebSearch};
use presenter_api::study::stories::{SceneAsk, SceneStart, Story, StoryAsk};
use presenter_core::bible::place_story::{PersonStory, PlaceArticle, PlaceScene, StoryKey};
use presenter_core::bible::text_refs::ArticleLinks;
use presenter_kit::{Env, Peer, Refusal, Why};
use presenter_persistence::Repository;
use presenter_scripture::{Numbering, Scripture};
use serde_json::Value;

use self::links::{article_links, person_links};
use self::scene::SceneOf;
use self::subject::Subject;
use self::written::Request;
use crate::jobs::{local_midnight, JobBoard};
use crate::reader::numbering;
use crate::{tables, Given};

pub use self::subject::About;

const LOG_TARGET: &str = "presenter::study::places";
/// Paid AI calls per local day unless `PRESENTER_STUDY_PLACES_DAILY_MAX` says
/// otherwise (owner-approved design: 40).
const DEFAULT_DAILY_MAX: u32 = 40;
/// Stories made at once per site.
const RUNNING_AT_ONCE: usize = 2;
/// A story a restart cut off.
const CUT_OFF: &str = "Prerušil ho reštart servera.";

#[derive(Debug, Clone)]
pub struct StoriesConfig {
    pub enabled: bool,
    pub daily_max: u32,
    /// How long one AI call may take.
    pub model_timeout: Duration,
    /// The reply cap of one call.
    pub max_tokens: u32,
    /// Results per web search, and searches per article.
    pub search_results: u32,
    pub search_uses: u32,
    pub oembed_url: String,
    pub wikidata_url: String,
    pub commons_url: String,
    /// The other hall's server, asked before a paid call.
    pub peer: Option<Peer>,
    /// How long it may take to answer.
    pub peer_timeout: Duration,
}

impl StoriesConfig {
    pub(crate) fn read(env: &Env, given: &Given) -> Self {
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
            peer: given.peer.clone(),
            peer_timeout: Duration::from_secs(5),
        };
        tracing::info!(
            target: LOG_TARGET,
            enabled = config.enabled,
            daily_max = config.daily_max,
            "place stories configured"
        );
        config
    }

    fn question<'a>(&self, messages: &'a [Value], shape: Value) -> Question<'a> {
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

    fn web_question<'a>(&self, messages: &'a [Value], shape: Value) -> Question<'a> {
        Question {
            web: Some(WebSearch {
                results: self.search_results,
                uses: self.search_uses,
            }),
            ..self.question(messages, shape)
        }
    }
}

pub struct Stories {
    config: StoriesConfig,
    repository: Repository,
    scripture: Scripture,
    ai: Arc<dyn AiInUse>,
    jobs: JobBoard,
    http: reqwest::Client,
}

impl Stories {
    pub(crate) fn new(
        config: StoriesConfig,
        repository: Repository,
        scripture: Scripture,
        ai: Arc<dyn AiInUse>,
    ) -> Self {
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
            repository,
            scripture,
            ai,
            jobs: JobBoard::new(RUNNING_AT_ONCE),
            http,
        }
    }

    /// The stored article, its Bible references as links of `translation` (#1100).
    pub async fn article(
        &self,
        about: About<'_>,
        translation: Option<&str>,
    ) -> anyhow::Result<Story<PlaceArticle>> {
        let story = self.stored(&Subject::of(about)?.article()).await?;
        self.linked(story, translation, article_links).await
    }

    /// Have it written, or again (`update`); answers at once with its state.
    pub async fn write_article(
        self: &Arc<Self>,
        about: About<'_>,
        ask: &StoryAsk,
    ) -> anyhow::Result<Story<PlaceArticle>> {
        let request = Request::Article(Subject::of(about)?);
        let story = self.start(request, ask.update).await?;
        let translation = ask.translation.as_deref();
        self.linked(story, translation, article_links).await
    }

    /// What the person is known for (#1102).
    pub async fn person(
        &self,
        id: &str,
        translation: Option<&str>,
    ) -> anyhow::Result<Story<PersonStory>> {
        let story = self.stored(&person_key(&tables::person(id)?.id)).await?;
        self.linked(story, translation, person_links).await
    }

    pub async fn write_person(
        self: &Arc<Self>,
        id: &str,
        ask: &StoryAsk,
    ) -> anyhow::Result<Story<PersonStory>> {
        let person = tables::person(id)?;
        if person.verses().is_empty() {
            // Known by a relative only ("the wife of Lot"): nothing to write from.
            return Err(Refusal::not_there("O tejto osobe nie je čo napísať").into());
        }
        let story = self.start(Request::Person(person), ask.update).await?;
        let translation = ask.translation.as_deref();
        self.linked(story, translation, person_links).await
    }

    /// The land in the time of the chapter being read. Stored under the KJV's
    /// number of the chapter, so every translation shows the same one.
    pub async fn scene(&self, place: &str, ask: &SceneAsk) -> anyhow::Result<Story<PlaceScene>> {
        tables::place(place)?;
        let (book, chapter) = self.kjv_chapter(ask).await?;
        self.stored(&StoryKey::Scene { book, chapter }).await
    }

    pub async fn write_scene(
        self: &Arc<Self>,
        place: &str,
        ask: &SceneStart,
    ) -> anyhow::Result<Story<PlaceScene>> {
        let tapped = tables::place(place)?;
        let (book, chapter) = self.kjv_chapter(&ask.scene).await?;
        let scene = SceneOf {
            book,
            chapter,
            tapped,
        };
        self.start(Request::Scene(scene), ask.update).await
    }

    async fn linked<T>(
        &self,
        mut story: Story<T>,
        translation: Option<&str>,
        links: fn(&T, Option<&Numbering>) -> ArticleLinks,
    ) -> anyhow::Result<Story<T>> {
        story.links = Some(match &story.body {
            Some(body) => {
                let numbering = numbering(&self.scripture, translation).await?;
                links(body, numbering.as_deref())
            }
            None => ArticleLinks::default(),
        });
        Ok(story)
    }

    /// Refused where the site makes no stories.
    fn on(&self) -> Result<(), Refusal> {
        let words = "AI tu nie je zapnutá — zobrazujem len mapu, fotky a verše.";
        let off = || Refusal::new(Why::Off, words);
        self.config.enabled.then_some(()).ok_or_else(off)
    }

    /// The AI for one more paid call; refused where the site makes no stories
    /// and past the day's limit.
    async fn paid_ai(&self) -> anyhow::Result<Ai> {
        self.on()?;
        let ai = self.ai.now().await?;
        let daily_max = self.config.daily_max;
        let used = self.repository.count_place_ai_calls_since(local_midnight());
        let used = used.await?;
        if used >= u64::from(daily_max) {
            tracing::warn!(target: LOG_TARGET, used, "daily cap reached");
            let words = format!(
                "Dnes už bolo použitých {daily_max} AI volaní pre miesta (denný limit) — skús zajtra."
            );
            return Err(Refusal::new(Why::Spent, words).into());
        }
        Ok(ai)
    }

    /// At start: what a restart cut off has failed.
    pub(crate) async fn close_cut_off(&self) {
        let questions = self.repository.fail_running_place_questions(CUT_OFF).await;
        let stories = self.repository.fail_running_place_stories(CUT_OFF).await;
        for (what, closed) in [("questions", questions), ("stories", stories)] {
            match closed {
                Ok(0) => {}
                Ok(count) => {
                    tracing::warn!(target: LOG_TARGET, what, count, "cut off by a restart");
                }
                Err(err) => {
                    tracing::warn!(target: LOG_TARGET, what, ?err, "cut off by a restart and not closed");
                }
            }
        }
    }
}

fn person_key(id: &str) -> StoryKey {
    StoryKey::Person {
        person_id: id.to_string(),
    }
}
