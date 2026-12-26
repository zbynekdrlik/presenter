//! A place's photo captions and video titles in Slovak (#1117) on `AppState`:
//! the texts the sheet shows for the place or the thing, what is stored of them, and a
//! start (the sync peer's copies, then one paid job for the rest, under the
//! place stories' lock, daily cap and job limit). The stored article is never
//! touched: a translation belongs to its source text.

use std::collections::BTreeMap;

use presenter_core::bible::place_story::{
    translatable, usable_slovak, CaptionTexts, PlaceArticle, StoryKey,
};
use presenter_core::bible::places::{PlacePhoto, PlaceRecord};
use presenter_core::bible::things::ThingRecord;

use super::AppState;
use crate::ai::AiSettings;
use crate::place_story::captions::translate_texts;
use crate::place_story::peer::fetch_json;
use crate::place_story::{LiveGuard, StoryRefusal};

/// A text the AI left without an answer is asked about again after this long:
/// a broken answer must not take a paid call at every opening of the place.
const ASK_AGAIN: chrono::Duration = chrono::Duration::hours(1);

/// Whose photos and videos the texts belong to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CaptionSubject {
    Place(&'static PlaceRecord),
    /// #1129
    Thing(&'static ThingRecord),
}

impl CaptionSubject {
    /// `a0a52ec` / `thing:cedar`, for the paid call's row and the log.
    pub(crate) fn id(self) -> String {
        match self {
            Self::Place(place) => place.id.clone(),
            Self::Thing(_) => self.article().as_text(),
        }
    }

    fn live_key(self) -> String {
        format!("captions:{}", self.id())
    }

    fn article(self) -> StoryKey {
        match self {
            Self::Place(place) => StoryKey::Article {
                place_id: place.id.clone(),
            },
            Self::Thing(thing) => StoryKey::Thing {
                thing_id: thing.id.clone(),
            },
        }
    }

    /// Slovak and English.
    pub(crate) fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Place(place) => (&place.name, &place.english),
            Self::Thing(thing) => (&thing.name, &thing.english),
        }
    }

    /// The photos of our own table.
    fn table(self) -> &'static [PlacePhoto] {
        match self {
            Self::Place(place) => &place.photos,
            Self::Thing(_) => &[],
        }
    }

    /// The same read on the sync peer.
    fn peer_path(self) -> String {
        match self {
            Self::Place(place) => format!("/bible/study/places/{}/captions", place.id),
            Self::Thing(thing) => format!("/bible/study/things/{}/captions", thing.id),
        }
    }
}

/// The texts of a place: what is known in Slovak and what may be asked for.
struct Known {
    /// A job of this server translates them now.
    running: bool,
    texts: BTreeMap<String, String>,
    unknown: Vec<String>,
}

impl AppState {
    /// The captions and titles the sheet may show for `subject`, each once.
    async fn place_texts(&self, subject: CaptionSubject) -> anyhow::Result<Vec<String>> {
        let article = self
            .repository()
            .place_story(&subject.article())
            .await?
            .and_then(|row| row.body)
            .and_then(|body| serde_json::from_str::<PlaceArticle>(&body).ok());
        let photos = article.iter().flat_map(|a| &a.photos);
        let videos = article.iter().flat_map(|a| &a.videos);
        let mut texts: Vec<String> = Vec::new();
        let table: &[PlacePhoto] = subject.table();
        for raw in table
            .iter()
            .map(|photo| photo.caption.as_str())
            .chain(photos.map(|photo| photo.caption.as_str()))
            .chain(videos.map(|video| video.title.as_str()))
        {
            if let Some(text) = translatable(raw) {
                if !texts.iter().any(|known| known == text) {
                    texts.push(text.to_string());
                }
            }
        }
        Ok(texts)
    }

    async fn known_captions(&self, subject: CaptionSubject) -> anyhow::Result<Known> {
        // Before the texts: a job ending in between has stored its own by then.
        let running = self.bible.stories.is_live(&subject.live_key());
        let sources = self.place_texts(subject).await?;
        let mut held = self.repository().text_translations(&sources).await?;
        let now = chrono::Utc::now();
        let mut known = Known {
            running,
            texts: BTreeMap::new(),
            unknown: Vec::new(),
        };
        for source in sources {
            match held.remove(&source) {
                Some(row) => match row.slovak {
                    Some(slovak) => {
                        known.texts.insert(source, slovak);
                    }
                    None if now.signed_duration_since(row.at) >= ASK_AGAIN => {
                        known.unknown.push(source);
                    }
                    None => {}
                },
                None => known.unknown.push(source),
            }
        }
        Ok(known)
    }

    fn present_captions(&self, known: Known) -> CaptionTexts {
        let config = &self.bible.stories.config;
        let may_come = config.enabled || config.peer_url.is_some();
        CaptionTexts {
            running: known.running,
            missing: !known.running && may_come && !known.unknown.is_empty(),
            texts: known.texts,
        }
    }

    /// The subject's texts as the sheet reads them.
    pub(crate) async fn place_captions(
        &self,
        subject: CaptionSubject,
    ) -> anyhow::Result<CaptionTexts> {
        Ok(self.present_captions(self.known_captions(subject).await?))
    }

    /// Bring the texts not known yet: the peer's copies, then a paid job.
    /// Where neither may be asked (AI off, the day's cap) the sheet simply
    /// gets what there is: a photo without its caption in Slovak is no error.
    pub(crate) async fn start_place_captions(
        &self,
        subject: CaptionSubject,
        settings: Option<AiSettings>,
    ) -> anyhow::Result<CaptionTexts> {
        let stories = self.bible.stories.clone();
        let _deciding = stories.start.lock().await;
        let mut known = self.known_captions(subject).await?;
        if known.running || known.unknown.is_empty() {
            return Ok(self.present_captions(known));
        }
        if self.copy_captions(subject, &known.unknown).await {
            known = self.known_captions(subject).await?;
        }
        let settings = settings.filter(|_| self.place_stories_enabled());
        let paid = match settings {
            Some(settings) if !known.unknown.is_empty() => match self.within_daily_cap().await {
                Ok(()) => Some(settings),
                Err(err) if err.is::<StoryRefusal>() => None,
                Err(err) => return Err(err),
            },
            _ => None,
        };
        let Some(settings) = paid else {
            return Ok(CaptionTexts {
                missing: false,
                ..self.present_captions(known)
            });
        };
        self.repository()
            .record_place_captions_call(&subject.id())
            .await?;
        let guard = stories.hold(&subject.live_key());
        known.running = true;
        let texts = known.unknown.clone();
        tracing::info!(target: "presenter::study::places", subject = %subject.id(), texts = texts.len(), "place captions started");
        let state = self.clone();
        tokio::spawn(async move {
            state
                .run_place_captions(subject, texts, settings, guard)
                .await;
        });
        Ok(self.present_captions(known))
    }

    /// Keep the sync peer's translations of `unknown`; whether there were any.
    async fn copy_captions(&self, subject: CaptionSubject, unknown: &[String]) -> bool {
        let config = &self.bible.stories.config;
        let Some(base) = config.peer_url.as_deref() else {
            return false;
        };
        let path = subject.peer_path();
        let http = &self.bible.stories.http;
        let theirs = fetch_json::<CaptionTexts>(http, base, &path, config.peer_timeout).await;
        let copied: BTreeMap<String, String> = theirs
            .map(|view| view.texts)
            .unwrap_or_default()
            .into_iter()
            .filter(|(source, _)| unknown.contains(source))
            .filter_map(|(source, slovak)| Some((source, usable_slovak(&slovak)?)))
            .collect();
        if copied.is_empty() {
            return false;
        }
        let stored = self
            .repository()
            .store_text_translations(&copied, None)
            .await;
        if let Err(err) = stored {
            tracing::warn!(target: "presenter::study::places", subject = %subject.id(), ?err, "peer captions not stored");
            return false;
        }
        tracing::info!(target: "presenter::study::places", subject = %subject.id(), copied = copied.len(), "place captions copied from the peer (no paid call)");
        true
    }

    async fn run_place_captions(
        &self,
        subject: CaptionSubject,
        texts: Vec<String>,
        settings: AiSettings,
        _live: LiveGuard,
    ) {
        let stories = self.bible.stories.clone();
        let Ok(_turn) = stories.jobs.clone().acquire_owned().await else {
            return;
        };
        let found = translate_texts(&stories, &settings, subject, &texts)
            .await
            .inspect_err(|err| {
                tracing::warn!(target: "presenter::study::places", subject = %subject.id(), ?err, "place captions failed");
            });
        // The sheet shows no error for these texts (#1117); an empty account
        // still reaches the AI status.
        let found = self.ai_told(found).unwrap_or_default();
        let unanswered: Vec<String> = texts
            .into_iter()
            .filter(|text| !found.contains_key(text))
            .collect();
        let repo = self.repository();
        let stored = repo
            .store_text_translations(&found, Some(&settings.model))
            .await;
        let marked = repo.mark_texts_unanswered(&unanswered).await;
        if let Err(err) = stored.and(marked) {
            tracing::error!(target: "presenter::study::places", subject = %subject.id(), ?err, "place captions not stored");
        }
    }
}
