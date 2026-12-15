//! The Bible places the GUEST named, for the interpreter's screen (#1042,
//! owner 6.12.2026: "extremely low latency", only what the guest said, a
//! history, the translation he named). ONE task (from `start_listen`, never
//! in validate mode) reads the transcript hub:
//!
//! - `session` messages (and the snapshot's) tell whose speech is the
//!   guest's — core `guest_mic::interpreter_hears`, the SAME rule as the
//!   interpreter's column (#1031): the chosen guest mic without its
//!   Slovak-tagged text, else a mic whose speaker speaks a foreign language.
//!   The interpreter's own Slovak never makes a place.
//! - every `tail` (the open sentence, ≤ 10 a second per mic) is probed on a
//!   COPY of the detector, so a place shows while the guest is still
//!   speaking; the closed `sentence` settles it on the real detector (whose
//!   per-mic memory and carry see closed sentences only, like C4's).
//! - a sentence naming only a translation names the mic's newest place.
//!
//! The list is core [`GuestPlaces`] (in memory, every device shares it);
//! each change publishes `LiveEvent::InterpreterPlaces` with the FULL list,
//! `GET /interpreter/places` reads it. The structures come from C4's
//! [`StructureCache`] type (its own copy). INFO `presenter::listen::places`
//! per place settled; the open sentence's guesses are DEBUG.

use std::time::Duration;

use presenter_core::listen::detect::{named_translation, Detection, Detector, HeardSentence};
use presenter_core::listen::guest_mic::interpreter_hears;
use presenter_core::listen::places::{GuestPlaces, PlaceDto};
use presenter_core::listen::transcription::MicTranscription;
use presenter_core::listen::ws::{ListenWsMessage, TranscriptSentence, TranscriptTail};
use presenter_core::LiveEvent;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{interval, MissedTickBehavior};

use super::bible_suggestions::StructureCache;
use super::AppState;

const TARGET: &str = "presenter::listen::places";
/// How often places past their life are dropped.
const EXPIRY_TICK: Duration = Duration::from_secs(60);
/// The pause before a pass that stopped is started again.
const RESTART_PAUSE: Duration = Duration::from_secs(5);

/// The places state every `AppState` clone shares.
pub(crate) type SharedPlaces = std::sync::Arc<std::sync::Mutex<GuestPlaces>>;

/// What the task knows besides the list: the detector and the sessions.
pub(crate) struct PlacesReader {
    detector: Detector,
    cache: StructureCache,
    sessions: Vec<MicTranscription>,
}

impl PlacesReader {
    pub(crate) fn new(sessions: Vec<MicTranscription>) -> Self {
        Self {
            detector: Detector::new(),
            cache: StructureCache::default(),
            sessions,
        }
    }

    /// A session changed: the newest received comes last (on a guest switch
    /// the new guest is sent first, and the last `guest` wins).
    fn apply_session(&mut self, session: MicTranscription) {
        self.sessions.retain(|held| held.mic_id != session.mic_id);
        self.sessions.push(session);
    }

    fn hears(&self, mic_id: &str, language: Option<&str>) -> bool {
        interpreter_hears(&self.sessions, mic_id, language)
    }
}

impl AppState {
    fn places_lock(&self) -> std::sync::MutexGuard<'_, GuestPlaces> {
        self.interpreter_places
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The guest's places, newest first (`GET /interpreter/places`).
    pub(crate) fn interpreter_places(&self) -> Vec<PlaceDto> {
        self.places_lock().items()
    }

    fn publish_places(&self) {
        let items = self.interpreter_places();
        self.live_hub
            .publish(LiveEvent::InterpreterPlaces { items });
    }

    /// The open sentence of a mic: its places so far, from a probe.
    pub(crate) async fn places_from_tail(&self, reader: &mut PlacesReader, tail: &TranscriptTail) {
        // Never the interpreter's Slovak appended to the guest's words (#1031).
        let tail = &tail.clone().without_slovak();
        let text = format!("{}{}", tail.final_text, tail.partial_text);
        let heard = reader.hears(&tail.mic_id, tail.language.as_deref());
        let detections = if heard && !text.trim().is_empty() {
            reader.cache.refresh(self).await;
            let sentence = HeardSentence {
                mic_id: tail.mic_id.clone(),
                text,
                language: tail.language.clone(),
                at: tail.updated_at,
            };
            probe(reader, &sentence)
        } else {
            Vec::new()
        };
        let Some(code) = reader.cache.structures().map(|(code, _)| code.to_string()) else {
            return;
        };
        for detection in &detections {
            tracing::debug!(target: TARGET, mic = %detection.mic_id, book = %detection.book.code,
                chapter = detection.chapter, verse_start = ?detection.verse_start,
                "place heard in the open sentence");
        }
        let changed = self
            .places_lock()
            .set_open(&tail.mic_id, &detections, &code);
        if changed {
            self.publish_places();
        }
    }

    /// A closed sentence: its places settle (the open ones go), or a
    /// translation named alone names the newest place.
    pub(crate) async fn places_from_sentence(
        &self,
        reader: &mut PlacesReader,
        sentence: &TranscriptSentence,
    ) {
        reader.cache.refresh(self).await;
        let Some((code, structures)) = reader.cache.structures() else {
            return;
        };
        let code = code.to_string();
        let heard = reader.hears(&sentence.mic_id, sentence.language.as_deref());
        let detections = if heard {
            let heard_sentence = HeardSentence {
                mic_id: sentence.mic_id.clone(),
                text: sentence.text.clone(),
                language: sentence.language.clone(),
                at: sentence.closed_at,
            };
            reader.detector.detect(&heard_sentence, structures)
        } else {
            Vec::new()
        };
        let changed = {
            let mut places = self.places_lock();
            let late = match named_translation(&sentence.text) {
                Some(label) if heard && detections.is_empty() => {
                    places.name_translation(&sentence.mic_id, label, sentence.closed_at)
                }
                _ => false,
            };
            places.settle(&sentence.mic_id, &detections, &code) || late
        };
        for detection in &detections {
            log_place(detection);
        }
        if changed {
            self.publish_places();
        }
    }

    fn expire_places(&self) {
        let changed = self.places_lock().expire(chrono::Utc::now());
        if changed {
            self.publish_places();
        }
    }

    /// The places task, supervised: a pass that panics starts again after a
    /// pause (WARN), so one bad sentence never ends it for the service.
    pub(crate) fn spawn_interpreter_places_task(&self) {
        let state = self.clone();
        tokio::spawn(async move {
            let mut restarts: u32 = 0;
            loop {
                let pass = tokio::spawn(state.clone().run_interpreter_places());
                match pass.await {
                    Ok(()) => return,
                    Err(err) => {
                        restarts = restarts.saturating_add(1);
                        if restarts.is_power_of_two() {
                            tracing::warn!(target: TARGET, error = %err, restarts,
                                "guest places stopped unexpectedly — starting them again");
                        }
                        tokio::time::sleep(RESTART_PAUSE).await;
                    }
                }
            }
        });
    }

    /// One pass; returns when the hub closes. A reader that falls behind
    /// subscribes again (a fresh snapshot of the sessions).
    async fn run_interpreter_places(self) {
        let hub = self.listen_transcripts();
        let mut ticker = interval(EXPIRY_TICK);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut reader = PlacesReader::new(Vec::new());
        loop {
            let (snapshot, mut rx) = hub.subscribe();
            reader.sessions = snapshot.sessions;
            loop {
                tokio::select! {
                    message = rx.recv() => match message {
                        Ok(message) => self.apply_places_message(&mut reader, message).await,
                        Err(RecvError::Lagged(missed)) => {
                            tracing::warn!(target: TARGET, missed, "guest places fell behind the transcript");
                            break;
                        }
                        Err(RecvError::Closed) => return,
                    },
                    _ = ticker.tick() => self.expire_places(),
                }
            }
        }
    }

    pub(crate) async fn apply_places_message(
        &self,
        reader: &mut PlacesReader,
        message: ListenWsMessage,
    ) {
        match message {
            ListenWsMessage::Sentence { sentence } => {
                self.places_from_sentence(reader, &sentence).await;
            }
            ListenWsMessage::Tail { tail } => self.places_from_tail(reader, &tail).await,
            ListenWsMessage::Session { session } => reader.apply_session(session),
            ListenWsMessage::Snapshot { snapshot } => reader.sessions = snapshot.sessions,
        }
    }
}

/// The open sentence's places, read by a COPY of the detector: the real one
/// hears closed sentences only.
fn probe(reader: &PlacesReader, sentence: &HeardSentence) -> Vec<Detection> {
    let Some((_, structures)) = reader.cache.structures() else {
        return Vec::new();
    };
    reader.detector.clone().detect(sentence, structures)
}

fn log_place(detection: &Detection) {
    tracing::info!(
        target: TARGET,
        mic = %detection.mic_id,
        book = %detection.book.code,
        chapter = detection.chapter,
        verse_start = ?detection.verse_start,
        verse_end = ?detection.verse_end,
        translation = ?detection.translation,
        numbering_may_differ = detection.numbering_may_differ,
        heard = ?detection.heard,
        "guest named a Bible place"
    );
}

#[cfg(test)]
mod tests;
