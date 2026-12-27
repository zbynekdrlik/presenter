//! The photo captions and video titles of a place or a thing in Slovak (#1117):
//! the texts its sheet shows, what is stored of them, and one structured call
//! for all the rest, no web search. The stored article is never touched: a
//! translation belongs to its source text.

use std::collections::BTreeMap;
use std::sync::Arc;

use presenter_ai::{Ai, Answer};
use presenter_api::address;
use presenter_api::study::stories::{ReadPlaceCaptions, ReadThingCaptions};
use presenter_core::bible::place_story::{
    captions_messages, captions_schema, parse_captions, translatable, usable_slovak, CaptionTexts,
    PlaceArticle,
};
use presenter_kit::{Refusal, Why};

use super::subject::{About, Subject};
use super::{Stories, LOG_TARGET};

/// A text the AI left without an answer is asked about again after this long:
/// a broken answer must not take a paid call at every opening of the place.
const ASK_AGAIN: chrono::Duration = chrono::Duration::hours(1);

fn live_key(subject: Subject) -> String {
    format!("captions:{subject}")
}

/// The texts of a place: what is known in Slovak and what may be asked for.
struct Known {
    /// A job of this server translates them now.
    running: bool,
    texts: BTreeMap<String, String>,
    unknown: Vec<String>,
}

impl Stories {
    /// The texts as the sheet reads them.
    pub async fn captions(&self, about: About<'_>) -> anyhow::Result<CaptionTexts> {
        let known = self.known_captions(Subject::of(about)?).await?;
        Ok(self.shown_captions(known))
    }

    /// Bring the texts not known yet: the other hall's copies, then a paid job.
    /// Where neither may be asked (AI off, the day's cap) the sheet simply
    /// gets what there is: a photo without its caption in Slovak is no error.
    pub async fn translate_captions(
        self: &Arc<Self>,
        about: About<'_>,
    ) -> anyhow::Result<CaptionTexts> {
        let subject = Subject::of(about)?;
        let deciding = self.jobs.decide().await;
        let mut known = self.known_captions(subject).await?;
        if known.running || known.unknown.is_empty() {
            return Ok(self.shown_captions(known));
        }
        if self.copy_captions(subject, &known.unknown).await {
            known = self.known_captions(subject).await?;
            if known.unknown.is_empty() {
                return Ok(self.shown_captions(known));
            }
        }
        let ai = match self.paid_ai().await {
            Ok(ai) => ai,
            Err(err) if refused(&err) => {
                return Ok(CaptionTexts {
                    missing: false,
                    ..self.shown_captions(known)
                });
            }
            Err(err) => return Err(err),
        };
        let paid = subject.to_string();
        self.repository.record_place_captions_call(&paid).await?;
        let job = deciding.hold(live_key(subject));
        known.running = true;
        let texts = known.unknown.clone();
        tracing::info!(target: LOG_TARGET, %subject, texts = texts.len(), "place captions started");
        let me = Arc::clone(self);
        job.run(async move { me.translate(subject, texts, ai).await });
        Ok(self.shown_captions(known))
    }

    /// The captions and titles the sheet may show for `subject`, each once.
    async fn shown_texts(&self, subject: Subject) -> anyhow::Result<Vec<String>> {
        let article = self
            .repository
            .place_story(&subject.article())
            .await?
            .and_then(|row| row.body)
            .and_then(|body| serde_json::from_str::<PlaceArticle>(&body).ok());
        let own = subject.photos().iter().map(|photo| &photo.caption);
        let photos = article.iter().flat_map(|a| &a.photos).map(|p| &p.caption);
        let videos = article.iter().flat_map(|a| &a.videos).map(|v| &v.title);
        let mut texts: Vec<String> = Vec::new();
        for raw in own.chain(photos).chain(videos) {
            if let Some(text) = translatable(raw) {
                if !texts.iter().any(|known| known == text) {
                    texts.push(text.to_string());
                }
            }
        }
        Ok(texts)
    }

    async fn known_captions(&self, subject: Subject) -> anyhow::Result<Known> {
        // Before the texts: a job ending in between has stored its own by then.
        let running = self.jobs.is_live(&live_key(subject));
        let sources = self.shown_texts(subject).await?;
        let mut held = self.repository.text_translations(&sources).await?;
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

    fn shown_captions(&self, known: Known) -> CaptionTexts {
        let may_come = self.config.enabled || self.config.peer.is_some();
        CaptionTexts {
            running: known.running,
            missing: !known.running && may_come && !known.unknown.is_empty(),
            texts: known.texts,
        }
    }

    /// Keep the other hall's translations of `unknown`; whether there were any.
    async fn copy_captions(&self, subject: Subject, unknown: &[String]) -> bool {
        let Some(peer) = &self.config.peer else {
            return false;
        };
        let address = match subject {
            Subject::Place(place) => address::<ReadPlaceCaptions>(&place.id, &()),
            Subject::Thing(thing) => address::<ReadThingCaptions>(&thing.id, &()),
        };
        let Ok(address) = address else {
            return false;
        };
        let theirs = peer.ask::<CaptionTexts>(&address, self.config.peer_timeout);
        let copied: BTreeMap<String, String> = theirs
            .await
            .map(|view| view.texts)
            .unwrap_or_default()
            .into_iter()
            .filter(|(source, _)| unknown.contains(source))
            .filter_map(|(source, slovak)| Some((source, usable_slovak(&slovak)?)))
            .collect();
        if copied.is_empty() {
            return false;
        }
        let stored = self.repository.store_text_translations(&copied, None).await;
        if let Err(err) = stored {
            tracing::warn!(target: LOG_TARGET, %subject, ?err, "peer captions not stored");
            return false;
        }
        tracing::info!(target: LOG_TARGET, %subject, copied = copied.len(), "place captions copied from the peer (no paid call)");
        true
    }

    /// The job. A text the AI left out, all of them when it gave no answer, is
    /// told to nobody: the sheet keeps showing it as it is.
    async fn translate(&self, subject: Subject, texts: Vec<String>, ai: Ai) {
        let messages = captions_messages(subject.names(), &texts);
        let question = self.config.question(&messages, captions_schema());
        let read = |answer: Answer| parse_captions(&answer.text, &texts);
        let found = ai.ask(question, read).await;
        tracing::info!(
            target: LOG_TARGET,
            %subject,
            asked = texts.len(),
            translated = found.as_ref().ok().map(BTreeMap::len),
            "place captions ended"
        );
        let found = found.unwrap_or_default();
        let unanswered: Vec<String> = texts
            .into_iter()
            .filter(|text| !found.contains_key(text))
            .collect();
        let store = &self.repository;
        let stored = store
            .store_text_translations(&found, Some(ai.model()))
            .await;
        let marked = store.mark_texts_unanswered(&unanswered).await;
        if let Err(err) = stored.and(marked) {
            tracing::error!(target: LOG_TARGET, %subject, ?err, "place captions not stored");
        }
    }
}

/// The site does not pay for more now.
fn refused(err: &anyhow::Error) -> bool {
    err.downcast_ref::<Refusal>()
        .is_some_and(|refusal| matches!(refusal.why, Why::Off | Why::Spent))
}
