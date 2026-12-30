//! How a story comes to be: the stored one is handed back, else the other
//! hall's copy is kept, else a paid job writes it in its own task.

use std::sync::Arc;
use std::time::{Duration, Instant};

use presenter_ai::Ai;
use presenter_api::address;
use presenter_api::study::sheets::Reader;
use presenter_api::study::stories::{
    ReadPersonStory, ReadPlaceArticle, ReadScene, ReadThingArticle, SceneAsk, Story, StoryState,
};
use presenter_core::bible::people::PersonRecord;
use presenter_core::bible::place_story::{StoryKey, StoryStatus, PROMPT_VERSION};
use presenter_kit::Peer;
use presenter_persistence::PlaceStoryRow;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use super::article::make_article;
use super::person::make_person;
use super::scene::{make_scene, SceneOf};
use super::subject::Subject;
use super::thing::make_thing;
use super::{person_key, Stories, CUT_OFF, LOG_TARGET};
use crate::jobs::Watch;

/// What a story is made for.
#[derive(Debug, Clone)]
pub(super) enum Request {
    Article(Subject),
    Scene(SceneOf),
    Person(&'static PersonRecord),
}

impl Request {
    fn key(&self) -> StoryKey {
        match self {
            Self::Article(subject) => subject.article(),
            Self::Scene(scene) => StoryKey::Scene {
                book: scene.book.clone(),
                chapter: scene.chapter,
            },
            Self::Person(person) => person_key(&person.id),
        }
    }

    /// The address the page reads it at, here and at the other hall.
    pub(super) fn address(&self) -> Result<String, serde_json::Error> {
        // Its links are of no use here: they are found at every read.
        let reader = Reader::default();
        match self {
            Self::Article(Subject::Place(place)) => address::<ReadPlaceArticle>(&place.id, &reader),
            Self::Article(Subject::Thing(thing)) => address::<ReadThingArticle>(&thing.id, &reader),
            Self::Scene(scene) => {
                let ask = SceneAsk {
                    book: scene.book.clone(),
                    chapter: scene.chapter,
                    translation: None,
                };
                address::<ReadScene>(&scene.tapped.id, &ask)
            }
            Self::Person(person) => address::<ReadPersonStory>(&person.id, &reader),
        }
    }
}

/// What is taken over from the other hall's answer. Not the whole [`Story`]:
/// the halls run different releases, and what a newer one says about the rest
/// is no reason to pay for the story again (#1115).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Theirs {
    pub(super) body: Option<Value>,
    pub(super) model: Option<String>,
    pub(super) prompt_version: Option<u32>,
    pub(super) ready_at: Option<String>,
}

/// The story another server of ours has ready at `address`.
pub(super) async fn ready_there(peer: &Peer, address: &str, within: Duration) -> Option<Theirs> {
    let story: Theirs = peer.ask(address, within).await?;
    let ready = story.body.as_ref().is_some_and(Value::is_object) && story.ready_at.is_some();
    ready.then_some(story)
}

/// The stored body, when this release still reads its shape.
fn read_body<T: DeserializeOwned>(row: &PlaceStoryRow) -> Option<T> {
    serde_json::from_str(row.body.as_deref()?)
        .inspect_err(|err| {
            let key = row.key.as_text();
            tracing::warn!(target: LOG_TARGET, %key, %err, "stored story not readable");
        })
        .ok()
}

impl Stories {
    /// The story as the page reads it, without its links.
    pub(super) async fn stored<T: DeserializeOwned>(
        &self,
        key: &StoryKey,
    ) -> anyhow::Result<Story<T>> {
        let watch = self.jobs.watch();
        let row = self.repository.place_story(key).await?;
        Ok(self.present(row, &watch))
    }

    fn present<T: DeserializeOwned>(
        &self,
        row: Option<PlaceStoryRow>,
        watch: &Watch<'_>,
    ) -> Story<T> {
        let Some(row) = row else {
            let may_come = self.config.enabled || self.config.peer.is_some();
            return Story::unwritten(if may_come {
                StoryState::Missing
            } else {
                StoryState::Off
            });
        };
        let has_job = watch.has_job(&row.key.as_text());
        let body = read_body(&row);
        // A try that failed keeps the story it was to replace.
        let kept = if body.is_some() {
            StoryState::Ready
        } else {
            StoryState::Failed
        };
        let (state, updating, error) = match (row.status, has_job, body.is_some()) {
            (StoryStatus::Running, true, true) => (StoryState::Ready, true, None),
            (StoryStatus::Running, true, false) => (StoryState::Running, false, None),
            (StoryStatus::Running, false, _) => (kept, false, Some(CUT_OFF.to_string())),
            (StoryStatus::Ready, _, true) => (StoryState::Ready, false, None),
            (StoryStatus::Ready, _, false) | (StoryStatus::Failed, _, _) => {
                (kept, false, row.error.clone())
            }
        };
        Story {
            state,
            updating,
            body,
            model: row.model,
            prompt_version: row.prompt_version,
            ready_at: row.ready_at,
            error,
            links: None,
        }
    }

    /// Start `request`'s story, or hand back the one a job makes now, the
    /// stored one or the other hall's copy (neither of the two with `update`).
    /// Decided under one lock, so two taps never pay twice for one key.
    pub(super) async fn start<T: DeserializeOwned>(
        self: &Arc<Self>,
        request: Request,
        update: bool,
    ) -> anyhow::Result<Story<T>> {
        let key = request.key();
        let text = key.as_text();
        let deciding = self.jobs.decide().await;
        let watch = self.jobs.watch();
        let stored = self.repository.place_story(&key).await?;
        if let Some(row) = &stored {
            let running = row.status == StoryStatus::Running && watch.has_job(&text);
            if running || (!update && row.body.is_some()) {
                tracing::info!(target: LOG_TARGET, key = %text, running, "place story handed back");
                return Ok(self.present(stored, &watch));
            }
        }
        if !update {
            if let Some(copied) = self.copied(&request, &key).await? {
                return Ok(copied);
            }
        }
        let ai = self.paid_ai().await?;
        let job = deciding.hold(&text);
        let row = self.repository.begin_place_story(&key).await?;
        self.repository.record_place_ai_call(&key).await?;
        tracing::info!(target: LOG_TARGET, key = %text, update, "place story started");
        let me = Arc::clone(self);
        job.run(async move { me.write(request, ai).await });
        Ok(self.present(Some(row), &watch))
    }

    /// The other hall's copy, kept with its model and date when this server can
    /// read it: a body of the key's kind, of any prompt version. The halls run
    /// different releases, and a story refused is paid for again (#1115).
    async fn copied<T: DeserializeOwned>(
        &self,
        request: &Request,
        key: &StoryKey,
    ) -> anyhow::Result<Option<Story<T>>> {
        let Some(peer) = &self.config.peer else {
            return Ok(None);
        };
        let theirs = ready_there(peer, &request.address()?, self.config.peer_timeout).await;
        let Some(theirs) = theirs else {
            return Ok(None);
        };
        let text = key.as_text();
        // Stored as it came: a newer release may have put more into it.
        let body = theirs.body.unwrap_or_default();
        if let Err(err) = T::deserialize(&body) {
            tracing::warn!(target: LOG_TARGET, key = %text, prompt_version = ?theirs.prompt_version, %err, "peer story not copied: another shape");
            return Ok(None);
        }
        let row = PlaceStoryRow {
            key: key.clone(),
            status: StoryStatus::Ready,
            body: Some(body.to_string()),
            model: theirs.model,
            prompt_version: theirs.prompt_version,
            ready_at: theirs.ready_at,
            started_at: chrono::Utc::now().to_rfc3339(),
            error: None,
        };
        if let Err(err) = self.repository.store_copied_place_story(key, &row).await {
            tracing::warn!(target: LOG_TARGET, key = %text, ?err, "peer copy not stored");
            return Ok(None);
        }
        tracing::info!(target: LOG_TARGET, key = %text, "place story copied from the peer (no paid call)");
        self.stored(key).await.map(Some)
    }

    /// The job. Its end is always stored (ready, or failed with the body kept).
    async fn write(&self, request: Request, ai: Ai) {
        let key = request.key();
        let started = Instant::now();
        let outcome = self.body(&request, &ai).await;
        let stored = match &outcome {
            Ok(body) => {
                self.repository
                    .finish_place_story(&key, body, ai.model(), PROMPT_VERSION)
                    .await
            }
            Err(reason) => self.repository.fail_place_story(&key, reason).await,
        };
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let text = key.as_text();
        match (&outcome, stored) {
            (Ok(_), Ok(())) => {
                tracing::info!(target: LOG_TARGET, key = %text, ms, "place story ready");
            }
            (Err(reason), Ok(())) => {
                tracing::warn!(target: LOG_TARGET, key = %text, reason = %reason, ms, "place story failed");
            }
            (_, Err(err)) => {
                tracing::error!(target: LOG_TARGET, key = %text, error = %err, "place story end not stored");
            }
        }
    }

    /// The story's JSON, or the Slovak reason to store.
    async fn body(&self, request: &Request, ai: &Ai) -> Result<String, String> {
        let body = match request {
            Request::Article(Subject::Place(place)) => {
                serde_json::to_string(&make_article(self, ai, place).await?)
            }
            Request::Article(Subject::Thing(thing)) => {
                serde_json::to_string(&make_thing(self, ai, thing).await?)
            }
            Request::Scene(scene) => serde_json::to_string(&make_scene(self, ai, scene).await?),
            Request::Person(person) => serde_json::to_string(&make_person(self, ai, person).await?),
        };
        body.map_err(|err| format!("Príbeh miesta sa nedal uložiť: {err}"))
    }
}
