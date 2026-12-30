//! Verse suggestions from what the mics say (#852 C4 v1, spec §7.1–§7.4).
//! ONE task (from `start_listen`, never in validate mode) reads every closed
//! sentence of the transcript hub — every transcribed mic — runs core's
//! [`Detector`] against the main translation's and eng-kjv's structures, and
//! keeps the core `SuggestionList` (in memory, shared by every device, like
//! "Táto bohoslužba"). Each change publishes `LiveEvent::BibleSuggestions`
//! with the FULL list; `GET /bible/suggestions` reads it (a console mounting
//! or reconnecting). A card expires 3 h after its passage was last heard (a
//! service's history, #1043) and names its speaker (hosť / tlmočník /
//! kazateľ, from the transcription's guest mic and the mic's language); a
//! passage shown on the wall is marked, never repeated. Every detection is
//! one INFO line on `presenter::listen::suggest` (mic, heard text, label).

use presenter_kit::ticker;
use presenter_kit::{retry_pause, worth_a_line};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use presenter_api::bible::wall::ShownVerse;
use presenter_core::bible::resolver::Versification;
use presenter_core::listen::ai_tips::{speaker_of, Speaker};
use presenter_core::listen::detect::suggestions::{SuggestionDto, SuggestionList};
use presenter_core::listen::detect::{Detection, Detector, HeardSentence, Structures};
use presenter_core::listen::ws::{ListenWsMessage, TranscriptSentence};
use presenter_core::{BibleReference, LiveEvent};
use presenter_program::Shown;
use presenter_scripture::KJV;
use tokio::sync::broadcast::error::RecvError;

use super::AppState;

const TARGET: &str = "presenter::listen::suggest";
/// How often expired cards are dropped.
const EXPIRY_TICK: Duration = Duration::from_secs(5);
/// A structure is read again after this (a re-import changes it).
const STRUCTURE_TTL: Duration = Duration::from_secs(600);
/// The main translation preference is checked at most this often.
const PREFERENCE_CHECK: Duration = Duration::from_secs(30);
/// Verses a suggestion carries the text of (the interpreter's Bible area).
const MAX_TEXT_VERSES: u16 = 12;
/// The pause before a detection pass that stopped is started again, doubled
/// per restart up to [`RESTART_PAUSE_MAX`].
const RESTART_PAUSE: Duration = Duration::from_secs(5);
const RESTART_PAUSE_MAX: Duration = Duration::from_secs(300);

/// The current suggestions, the same on every device.
#[derive(Clone)]
pub(crate) struct Suggestions(Arc<Mutex<SuggestionList>>);

impl Default for Suggestions {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(SuggestionList::new())))
    }
}

impl Suggestions {
    fn list(&self) -> MutexGuard<'_, SuggestionList> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The structures the detector resolves against, read from the database.
#[derive(Default)]
pub(crate) struct StructureCache {
    main_code: Option<String>,
    main: Versification,
    english: Versification,
    read_at: Option<Instant>,
    /// The last time the main translation preference was read.
    checked_at: Option<Instant>,
}

impl StructureCache {
    /// The main translation's code and the structures to resolve against;
    /// `None` until a main translation is known (#1042 shares the cache).
    pub(crate) fn structures(&self) -> Option<(&str, Structures<'_>)> {
        let code = self.main_code.as_deref()?;
        Some((
            code,
            Structures {
                main: &self.main,
                english: &self.english,
            },
        ))
    }

    /// Read again when the main translation changed or the copy is old; a
    /// failed read keeps the old copy (WARN).
    pub(crate) async fn refresh(&mut self, state: &AppState) {
        if self
            .checked_at
            .is_some_and(|at| at.elapsed() < PREFERENCE_CHECK)
        {
            return;
        }
        self.checked_at = Some(Instant::now());
        let main_code = match main_translation(state).await {
            Ok(code) => code,
            Err(err) => {
                tracing::warn!(target: TARGET, error = %err, "the main translation cannot be read");
                return;
            }
        };
        let fresh = self.read_at.is_some_and(|at| at.elapsed() < STRUCTURE_TTL);
        if fresh && main_code == self.main_code {
            return;
        }
        let Some(code) = main_code else {
            self.main_code = None;
            self.main = Versification::default();
            return;
        };
        match state.scripture.versification(&code).await {
            Ok(structure) => self.main = structure,
            Err(err) => {
                tracing::warn!(target: TARGET, translation = %code, error = %err, "main translation structure cannot be read");
                return;
            }
        }
        // English (and every non-Slovak) speech is numbered like the KJV. None
        // installed: every sentence reads the main numbering.
        let english = state.scripture.versification(KJV).await;
        self.english = english.unwrap_or_default();
        tracing::info!(
            target: TARGET,
            translation = %code,
            books = self.main.books().len(),
            english_books = self.english.books().len(),
            "verse detection reads the structures"
        );
        self.main_code = Some(code);
        self.read_at = Some(Instant::now());
    }
}

/// The server's main translation; without a stored one the first installed
/// Slovak translation, else the first installed one (never the remote NLT).
async fn main_translation(state: &AppState) -> anyhow::Result<Option<String>> {
    if let Some(code) = state.scripture().preferences().await?.main_translation {
        return Ok(Some(code));
    }
    let installed = state.scripture.translations().await?;
    let local: Vec<&str> = installed
        .iter()
        .map(|t| t.code.as_str())
        .filter(|code| !presenter_core::bible::is_remote(code))
        .collect();
    Ok(local
        .iter()
        .find(|code| code.starts_with("slk-"))
        .or_else(|| local.first())
        .map(|code| (*code).to_string()))
}

impl AppState {
    /// The current suggestions, newest first.
    pub(crate) fn bible_suggestions(&self) -> Vec<SuggestionDto> {
        self.suggestions.list().items()
    }

    fn publish_suggestions(&self) {
        let items = self.bible_suggestions();
        self.live_hub.publish(LiveEvent::BibleSuggestions { items });
    }

    /// The cards of the verse that is on the wall are marked.
    fn mark_suggestions_shown(&self, shown: &Shown) {
        let verse = shown.verse.as_ref().and_then(|verse| verse.passage());
        let Some(verse) = verse else {
            return;
        };
        let changed = self.suggestions.list().mark_shown(
            &verse.book_code,
            verse.chapter,
            verse.verse_start,
            verse.verse_end,
        );
        if changed {
            tracing::info!(target: TARGET, label = %verse.label, "suggested passage went on the wall");
            self.publish_suggestions();
        }
    }

    /// Detect in one closed sentence and put what was heard on the list.
    pub(crate) async fn suggest_from_sentence(
        &self,
        detector: &mut Detector,
        cache: &mut StructureCache,
        sentence: &TranscriptSentence,
    ) {
        cache.refresh(self).await;
        let Some(main_code) = cache.main_code.clone() else {
            return;
        };
        let heard = HeardSentence {
            mic_id: sentence.mic_id.clone(),
            text: sentence.text.clone(),
            language: sentence.language.clone(),
            at: sentence.closed_at,
        };
        let structures = Structures {
            main: &cache.main,
            english: &cache.english,
        };
        let detections = detector.detect(&heard, structures);
        if detections.is_empty() {
            return;
        }
        let mut texts = Vec::with_capacity(detections.len());
        for detection in &detections {
            texts.push(self.suggestion_text(&main_code, detection).await);
        }
        let speaker = self.speaker_of_mic(&sentence.mic_id);
        {
            let mut list = self.suggestions.list();
            // With the list in hand: a verse shown later than this marks the
            // card itself.
            let mut shown = self.program.verses_today();
            // The wall itself: a sermon's slide is never in "Táto bohoslužba".
            let on_wall = self.program.shown().verse;
            shown.extend(on_wall.and_then(|verse| verse.passage()));
            for (detection, text) in detections.iter().zip(texts) {
                let on_wall = shown.iter().any(|verse| was_shown(verse, detection));
                let added = list.add(detection, &main_code, text, on_wall);
                list.set_newest_speaker(speaker);
                log_detection(detection, on_wall, added);
            }
        }
        self.publish_suggestions();
    }

    /// Who speaks on `mic` now (#1043): the transcription's guest mic and
    /// the mic's spoken language; `None` while not known.
    fn speaker_of_mic(&self, mic: &str) -> Option<Speaker> {
        let status = self.listen.transcription().status(self.listen.today());
        let guest_exists = status.mics.iter().any(|m| m.guest);
        let shown = status.mics.iter().find(|m| m.mic_id == mic)?;
        speaker_of(shown.guest, guest_exists, shown.spoken_language)
    }

    /// The verses' text in the main translation, joined; empty for a whole
    /// chapter, more than [`MAX_TEXT_VERSES`] verses, or a failed read (DEBUG).
    async fn suggestion_text(&self, main_code: &str, detection: &Detection) -> String {
        let Some((first, last)) = detection.verse_start.zip(detection.verse_end) else {
            return String::new();
        };
        if last.saturating_sub(first) >= MAX_TEXT_VERSES {
            return String::new();
        }
        let at = BibleReference {
            book: detection.book.name.clone(),
            book_code: Some(detection.book.code.clone()),
            book_number: None,
            chapter: detection.chapter,
            verse_start: first,
            verse_end: last,
        };
        match self.scripture.verses(main_code, &at).await {
            Ok(passages) => passages
                .iter()
                .map(|passage| passage.text.trim())
                .collect::<Vec<_>>()
                .join(" "),
            Err(err) => {
                tracing::debug!(target: TARGET, error = %err, "suggested verses cannot be read");
                String::new()
            }
        }
    }

    fn expire_suggestions(&self) {
        let changed = self.suggestions.list().expire(chrono::Utc::now());
        if changed {
            self.publish_suggestions();
        }
    }

    /// The detection task: every closed sentence of every mic, and the expiry
    /// tick. A reader that falls behind the hub subscribes again (the sentences
    /// it missed are not detected). Supervised: a panic in one pass is logged and
    /// the pass starts again after a pause, so one bad sentence never ends
    /// detection for the rest of the service.
    pub(crate) fn spawn_bible_suggestions_task(&self) {
        tokio::spawn(self.clone().mark_what_is_shown());
        let state = self.clone();
        tokio::spawn(async move {
            let mut restarts: u32 = 0;
            loop {
                let pass = tokio::spawn(state.clone().run_bible_suggestions());
                match pass.await {
                    Ok(()) => return,
                    Err(err) => {
                        restarts = restarts.saturating_add(1);
                        // #484: a pass that panics every time logs on power-of-two
                        // restarts only, and waits longer each time (5 s … 5 min).
                        if worth_a_line(restarts) {
                            tracing::warn!(
                                target: TARGET,
                                error = %err,
                                restarts,
                                "verse detection stopped unexpectedly — starting it again"
                            );
                        }
                        tokio::time::sleep(retry_pause(RESTART_PAUSE, restarts, RESTART_PAUSE_MAX))
                            .await;
                    }
                }
            }
        });
    }

    /// Mark the cards of every verse that goes on the wall. A task of its own:
    /// the detection waits for the database and the internet, the wall does not.
    async fn mark_what_is_shown(self) {
        let mut program = self.program.follow();
        // Also a verse that is on already.
        program.mark_changed();
        let mut marked = 0;
        while program.changed().await.is_ok() {
            let shown = program.borrow_and_update().clone();
            if shown.wall.changed_at != marked {
                marked = shown.wall.changed_at;
                self.mark_suggestions_shown(&shown);
            }
        }
    }

    /// One pass of the detection loop; returns when the hub closes.
    async fn run_bible_suggestions(self) {
        let hub = self.listen_transcripts();
        let mut detector = Detector::new();
        let mut cache = StructureCache::default();
        let mut ticker = ticker(EXPIRY_TICK);
        loop {
            let (_snapshot, mut rx) = hub.subscribe();
            loop {
                tokio::select! {
                    message = rx.recv() => match message {
                        Ok(ListenWsMessage::Sentence { sentence }) => {
                            self.suggest_from_sentence(&mut detector, &mut cache, &sentence).await;
                        }
                        Ok(_) => {}
                        Err(RecvError::Lagged(missed)) => {
                            tracing::warn!(target: TARGET, missed, "verse detection fell behind the transcript");
                            break;
                        }
                        Err(RecvError::Closed) => return,
                    },
                    _ = ticker.tick() => self.expire_suggestions(),
                }
            }
        }
    }
}

fn was_shown(verse: &ShownVerse, detection: &Detection) -> bool {
    verse.book_code == detection.book.code
        && verse.chapter == detection.chapter
        && detection
            .verse_start
            .zip(detection.verse_end)
            .is_none_or(|(first, last)| first <= verse.verse_end && verse.verse_start <= last)
}

fn log_detection(
    detection: &Detection,
    on_wall: bool,
    added: presenter_core::listen::detect::suggestions::Added,
) {
    tracing::info!(
        target: TARGET,
        mic = %detection.mic_id,
        book = %detection.book.code,
        chapter = detection.chapter,
        verse_start = ?detection.verse_start,
        verse_end = ?detection.verse_end,
        confidence = ?detection.confidence,
        language = ?detection.language,
        numbering_may_differ = detection.numbering_may_differ,
        already_shown = on_wall,
        added = ?added,
        heard = ?detection.heard,
        "verse reference heard"
    );
}

#[cfg(test)]
mod tests;
