//! The place stories (#1089) on `AppState`: what the sheet reads (the stored
//! story of a key as a `StoryView`), a start (hand back the running or stored
//! one, else a copy from the sync peer, else the daily cap, then a paid job in
//! its own task) and the job itself.

use std::time::Instant;

use presenter_core::bible::people::PersonRecord;
use presenter_core::bible::place_story::{
    PersonStory, PlaceArticle, PlaceScene, StoryKey, StoryStatus, PROMPT_VERSION,
};
use presenter_core::bible::places::PlaceRecord;
use presenter_core::bible::things::ThingRecord;
use presenter_persistence::PlaceStoryRow;
use serde::Serialize;

use super::AppState;
use crate::ai::AiSettings;
use crate::place_story::article::make_article;
use crate::place_story::peer::{fetch_ready, PeerStory};
use crate::place_story::person::make_person;
use crate::place_story::scene::make_scene;
use crate::place_story::thing::make_thing;
use crate::place_story::{LiveGuard, StoryRefusal, CUT_OFF};

/// What the sheet reads about one story.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoryView {
    /// `missing` / `running` / `ready` / `failed` / `off`.
    pub(crate) state: &'static str,
    /// A stored story is being remade (it stays shown meanwhile).
    pub(crate) updating: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) prompt_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ready_at: Option<String>,
    /// The latest attempt's Slovak reason (a failed update keeps the body).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

impl StoryView {
    fn empty(state: &'static str) -> Self {
        Self {
            state,
            updating: false,
            body: None,
            model: None,
            prompt_version: None,
            ready_at: None,
            error: None,
        }
    }
}

/// What a story is made for.
#[derive(Debug, Clone)]
pub(crate) enum StoryRequest {
    Article {
        place: &'static PlaceRecord,
    },
    /// `chapter` in KJV numbering; `places` = (id, Slovak name, [lon, lat]).
    Scene {
        book: String,
        chapter: u16,
        places: Vec<(String, String, [f64; 2])>,
        tapped: &'static PlaceRecord,
    },
    Person {
        person: &'static PersonRecord,
    },
    Thing {
        thing: &'static ThingRecord,
    },
}

impl StoryRequest {
    pub(crate) fn key(&self) -> StoryKey {
        match self {
            Self::Article { place } => StoryKey::Article {
                place_id: place.id.clone(),
            },
            Self::Scene { book, chapter, .. } => StoryKey::Scene {
                book: book.clone(),
                chapter: *chapter,
            },
            Self::Person { person } => StoryKey::Person {
                person_id: person.id.clone(),
            },
            Self::Thing { thing } => StoryKey::Thing {
                thing_id: thing.id.clone(),
            },
        }
    }

    /// The same read on the sync peer.
    fn peer_path(&self) -> String {
        match self {
            Self::Article { place } => format!("/bible/study/places/{}/article", place.id),
            Self::Scene {
                book,
                chapter,
                tapped,
                ..
            } => format!(
                "/bible/study/places/{}/scene?book={book}&chapter={chapter}",
                tapped.id
            ),
            Self::Person { person } => format!("/bible/study/people/{}/story", person.id),
            Self::Thing { thing } => format!("/bible/study/things/{}/article", thing.id),
        }
    }
}

/// A peer's story is kept when this server can read it: a body of the key's
/// kind, of any prompt version, as a stored one is shown. The halls run
/// different releases, and a story refused is paid for again (#1115).
fn copy_fits(key: &StoryKey, body: &serde_json::Value) -> bool {
    match key {
        StoryKey::Article { .. } | StoryKey::Thing { .. } => {
            serde_json::from_value::<PlaceArticle>(body.clone()).is_ok()
        }
        StoryKey::Scene { .. } => serde_json::from_value::<PlaceScene>(body.clone()).is_ok(),
        StoryKey::Person { .. } => serde_json::from_value::<PersonStory>(body.clone()).is_ok(),
    }
}

impl AppState {
    pub(crate) fn place_stories_enabled(&self) -> bool {
        self.bible.stories.config.enabled
    }

    /// The other hall's server (`PRESENTER_SYNC_PEER_URL`).
    pub(crate) fn sync_peer_url(&self) -> Option<String> {
        self.bible.stories.config.peer_url.clone()
    }

    pub(crate) fn study_http(&self) -> &reqwest::Client {
        &self.bible.stories.http
    }

    /// The stored story of `key` as the sheet reads it.
    pub(crate) async fn place_story_view(&self, key: &StoryKey) -> anyhow::Result<StoryView> {
        let row = self.repository().place_story(key).await?;
        Ok(self.present_story(row))
    }

    fn present_story(&self, row: Option<PlaceStoryRow>) -> StoryView {
        let Some(row) = row else {
            let state =
                if self.place_stories_enabled() || self.bible.stories.config.peer_url.is_some() {
                    "missing"
                } else {
                    "off"
                };
            return StoryView::empty(state);
        };
        let live = self.bible.stories.is_live(&row.key.as_text());
        let body = row
            .body
            .as_deref()
            .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok());
        let (state, updating, error) = match (row.status, live, body.is_some()) {
            (StoryStatus::Running, true, true) => ("ready", true, None),
            (StoryStatus::Running, true, false) => ("running", false, None),
            (StoryStatus::Running, false, has_body) => {
                let state = if has_body { "ready" } else { "failed" };
                (state, false, Some(CUT_OFF.to_string()))
            }
            (StoryStatus::Ready, _, true) => ("ready", false, None),
            (StoryStatus::Ready, _, false) => ("failed", false, row.error.clone()),
            (StoryStatus::Failed, _, has_body) => {
                let state = if has_body { "ready" } else { "failed" };
                (state, false, row.error.clone())
            }
        };
        StoryView {
            state,
            updating,
            body,
            model: row.model,
            prompt_version: row.prompt_version,
            ready_at: row.ready_at,
            error,
        }
    }

    /// At start (never in validate mode): stories a restart cut off fail.
    pub async fn close_cut_off_place_stories(&self, mode: super::startup_mode::StartupMode) {
        if !mode.starts_integrations() {
            return;
        }
        match self
            .repository()
            .fail_running_place_questions(CUT_OFF)
            .await
        {
            Ok(0) => {}
            Ok(count) => {
                tracing::warn!(target: "presenter::study::places", count, "place questions cut off by a restart")
            }
            Err(err) => {
                tracing::warn!(target: "presenter::study::places", ?err, "cut-off place questions not closed")
            }
        }
        match self.repository().fail_running_place_stories(CUT_OFF).await {
            Ok(0) => {}
            Ok(count) => {
                tracing::warn!(target: "presenter::study::places", count, "place stories cut off by a restart")
            }
            Err(err) => {
                tracing::warn!(target: "presenter::study::places", ?err, "cut-off place stories not closed")
            }
        }
    }

    /// Start `request`'s story, or hand back the one a job makes now, the
    /// stored one (unless `update`) or the sync peer's copy (unless
    /// `update`). Decided under one lock, so two taps never pay twice for one
    /// key. `settings` = the AI backend the job uses (`None` = not needed:
    /// this site makes no stories).
    pub(crate) async fn start_place_story(
        &self,
        request: StoryRequest,
        update: bool,
        settings: Option<AiSettings>,
    ) -> anyhow::Result<StoryView> {
        let stories = self.bible.stories.clone();
        let key = request.key();
        let text = key.as_text();
        let _deciding = stories.start.lock().await;
        let stored = self.repository().place_story(&key).await?;
        if let Some(row) = &stored {
            let running = row.status == StoryStatus::Running && stories.is_live(&text);
            if running || (!update && row.body.is_some()) {
                tracing::info!(target: "presenter::study::places", key = %text, running, "place story handed back");
                return Ok(self.present_story(stored));
            }
        }
        if !update {
            if let Some(copied) = self.copy_from_peer(&request, &key).await {
                return Ok(copied);
            }
        }
        let settings = match settings {
            Some(settings) if self.place_stories_enabled() => settings,
            _ => return Err(StoryRefusal::Off.into()),
        };
        self.within_daily_cap().await?;
        // Live BEFORE the row says running: a read in between never sees a
        // cut-off job (the guard lets go if the writes fail).
        let guard = stories.hold(&text);
        let row = self.repository().begin_place_story(&key).await?;
        self.repository().record_place_ai_call(&key).await?;
        tracing::info!(target: "presenter::study::places", key = %text, update, "place story started");
        let state = self.clone();
        tokio::spawn(async move { state.run_place_story(request, settings, guard).await });
        Ok(self.present_story(Some(row)))
    }

    /// One more paid call fits into the day (stories and questions together).
    pub(super) async fn within_daily_cap(&self) -> anyhow::Result<()> {
        let daily_max = self.bible.stories.config.daily_max;
        let used = self
            .repository()
            .count_place_ai_calls_since(super::talk_summary::local_midnight())
            .await?;
        if used >= u64::from(daily_max) {
            tracing::warn!(target: "presenter::study::places", used, "daily cap reached");
            return Err(StoryRefusal::DailyCap(daily_max).into());
        }
        Ok(())
    }

    /// The sync peer's stored copy, kept with its model and date.
    async fn copy_from_peer(&self, request: &StoryRequest, key: &StoryKey) -> Option<StoryView> {
        let config = &self.bible.stories.config;
        let base = config.peer_url.as_deref()?;
        let PeerStory {
            body,
            model,
            prompt_version,
            ready_at,
        } = fetch_ready(
            &self.bible.stories.http,
            base,
            &request.peer_path(),
            config.peer_timeout,
        )
        .await?;
        if !copy_fits(key, &body) {
            tracing::warn!(target: "presenter::study::places", key = %key.as_text(), ?prompt_version, "peer story not copied: another shape");
            return None;
        }
        let row = PlaceStoryRow {
            key: key.clone(),
            status: StoryStatus::Ready,
            body: Some(body.to_string()),
            model,
            prompt_version,
            ready_at,
            started_at: chrono::Utc::now().to_rfc3339(),
            error: None,
        };
        if let Err(err) = self.repository().store_copied_place_story(key, &row).await {
            tracing::warn!(target: "presenter::study::places", key = %key.as_text(), ?err, "peer copy not stored");
            return None;
        }
        tracing::info!(target: "presenter::study::places", key = %key.as_text(), "place story copied from the peer (no paid call)");
        self.place_story_view(key).await.ok()
    }

    /// The job: at most `RUNNING_AT_ONCE` at a time; its end is always stored
    /// (ready, or failed with the body kept).
    async fn run_place_story(&self, request: StoryRequest, settings: AiSettings, _live: LiveGuard) {
        let jobs = self.bible.stories.jobs.clone();
        let Ok(_turn) = jobs.acquire_owned().await else {
            return;
        };
        let key = request.key();
        let started = Instant::now();
        let outcome = self.make_place_story(&request, &settings).await;
        let stored = match &outcome {
            Ok(body) => {
                self.repository()
                    .finish_place_story(&key, body, &settings.model, PROMPT_VERSION)
                    .await
            }
            Err(reason) => self.repository().fail_place_story(&key, reason).await,
        };
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let text = key.as_text();
        match (&outcome, stored) {
            (Ok(_), Ok(())) => {
                tracing::info!(target: "presenter::study::places", key = %text, ms, "place story ready")
            }
            (Err(reason), Ok(())) => {
                tracing::warn!(target: "presenter::study::places", key = %text, reason = %reason, ms, "place story failed")
            }
            (_, Err(err)) => {
                tracing::error!(target: "presenter::study::places", key = %text, error = %err, "place story end not stored")
            }
        }
    }

    /// The story's JSON, or the Slovak reason to store.
    async fn make_place_story(
        &self,
        request: &StoryRequest,
        settings: &AiSettings,
    ) -> Result<String, String> {
        let stories = &self.bible.stories;
        let body = match request {
            StoryRequest::Article { place } => {
                let article = self.ai_told(make_article(stories, settings, place).await)?;
                serde_json::to_string(&article)
            }
            StoryRequest::Scene {
                book,
                chapter,
                places,
                tapped,
            } => {
                let (scene, _drops) = self.ai_told(
                    make_scene(stories, settings, (book, *chapter), places, &tapped.name).await,
                )?;
                serde_json::to_string(&scene)
            }
            StoryRequest::Person { person } => {
                let story = self.ai_told(make_person(stories, settings, person).await)?;
                serde_json::to_string(&story)
            }
            StoryRequest::Thing { thing } => {
                let article = self.ai_told(make_thing(stories, settings, thing).await)?;
                serde_json::to_string(&article)
            }
        };
        body.map_err(|err| format!("Príbeh miesta sa nedal uložiť: {err}"))
    }

    #[cfg(test)]
    pub(crate) fn set_test_place_stories(&mut self, stories: crate::place_story::PlaceStories) {
        self.bible.stories = std::sync::Arc::new(stories);
    }
}
