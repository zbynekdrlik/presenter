//! The Bible read aloud in the study page (#1051, option A of the owner's
//! ROZHODNUTÉ 08.12.2026; provider Soniox TTS, coordinator 08.12): synthesised
//! on the first request of a chapter, VERSE BY VERSE (so each verse's start is exact),
//! joined into ONE MP3 per chapter (iOS 12 keeps one file playing while the
//! iPad is locked) plus the verse starts, cached next to the database.
//!
//! - One synthesis at a time: a second phone asking the same chapter waits and
//!   reads the cache, so a chapter is paid once.
//! - The monthly cap is checked before a synthesis; every verse Soniox billed
//!   is counted, also when the chapter fails half way.
//! - Every synthesis logs one INFO `presenter::study::audio` line (characters,
//!   ms, outcome); a failure WARN with Soniox's message. Never the key,
//!   never the text (licensed translations).

pub(crate) mod cache;
mod client;
pub(crate) mod config;
pub(crate) mod mp3;
mod peer;
mod synth;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use sha2::{Digest, Sha256};
use thiserror::Error;

use cache::{AudioCache, ChapterTiming, Usage};
use client::TtsClient;
use config::{StudyAudioConfig, NOT_CONFIGURED};

/// Verses asked at once (Soniox: 3 concurrent streams, 100 requests a minute).
const PARALLEL_VERSES: usize = 3;
/// A request's text at most (Soniox names no REST limit; a verse is far under).
const MAX_REQUEST_BYTES: usize = 4800;
pub(crate) const NO_VOICE: &str = "Pre tento preklad čítanie nahlas nie je";

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub(crate) enum StudyAudioError {
    /// No key: the page says why.
    #[error("{0}")]
    Off(String),
    #[error("{NO_VOICE}")]
    NoVoice,
    #[error("Tento hlas tu nie je")]
    UnknownVoice,
    #[error("Kapitola nemá text na čítanie")]
    Empty,
    #[error("Mesačný limit čítania nahlas je vyčerpaný ({used} z {cap} znakov). Už pripravené kapitoly hrajú ďalej, nové od 1. dňa ďalšieho mesiaca.")]
    Cap { used: u64, cap: u64 },
    #[error("Nahrávku sa nepodarilo pripraviť — {0}")]
    Provider(String),
    #[error("Nahrávku sa nepodarilo uložiť: {0}")]
    Store(String),
}

/// A verse to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerseText {
    pub(crate) verse: u16,
    pub(crate) text: String,
}

/// A chapter to read, with the language its voices come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChapterSource {
    pub(crate) translation: String,
    pub(crate) language: String,
    pub(crate) book_code: String,
    pub(crate) chapter: u16,
    pub(crate) verses: Vec<VerseText>,
}

/// A recording ready to play.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChapterAudio {
    pub(crate) key: String,
    pub(crate) timing: ChapterTiming,
    pub(crate) cached: bool,
}

/// What a chapter ask answers (#1067): the recording, or a synthesis still
/// running in its own task (the page asks again). A synthesis can take 120 s,
/// and the Cloudflare tunnel cuts a request at 100 s.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChapterOutcome {
    Ready(ChapterAudio),
    Preparing,
}

/// How long an ask waits for a synthesis before it answers "preparing".
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);
/// A failed synthesis is told to EVERY ask within this long (two phones
/// polling the same chapter both hear it; no ask restarts a failing synthesis
/// at the poll rate); later the chapter is simply tried again.
const FAILURE_KEPT: std::time::Duration = std::time::Duration::from_secs(30);

/// A synthesis started by an ask, by recording key.
#[derive(Debug, Clone)]
enum Job {
    Running,
    Failed(StudyAudioError, Instant),
}

/// Marks a synthesis failed when its task ends without `end_job` (a panic,
/// an abort at shutdown).
struct JobGuard {
    audio: Arc<StudyAudio>,
    key: String,
    ended: bool,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if !self.ended {
            tracing::warn!(target: "presenter::study::audio", key = %self.key, "synthesis task stopped early");
            self.audio.jobs_lock().insert(
                self.key.clone(),
                Job::Failed(
                    StudyAudioError::Store("príprava sa prerušila".to_string()),
                    Instant::now(),
                ),
            );
        }
    }
}

/// A chapter past the cache and the peer: what a synthesis needs.
struct Pending {
    source: ChapterSource,
    voice: String,
    verses: Vec<VerseText>,
    key: String,
}

/// The cache or the peer had it, or it must be synthesised.
enum Found {
    Ready(ChapterAudio),
    Pending(Pending),
}

/// What the page needs to know before a tap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioStatus {
    pub(crate) enabled: bool,
    pub(crate) reason: Option<String>,
    pub(crate) voices: BTreeMap<String, Vec<String>>,
    pub(crate) used: u64,
    pub(crate) cap: u64,
}

pub(crate) struct StudyAudio {
    config: StudyAudioConfig,
    client: Option<TtsClient>,
    cache: AudioCache,
    /// The sync peer's cache, asked before any synthesis.
    peer: Option<peer::PeerCache>,
    synthesis: tokio::sync::Mutex<()>,
    /// The syntheses asks started (#1067).
    jobs: std::sync::Mutex<std::collections::HashMap<String, Job>>,
    /// How long an ask waits before it answers "preparing".
    answer_within: std::time::Duration,
}

impl StudyAudio {
    pub(crate) fn new(config: StudyAudioConfig) -> Self {
        let client = config.key.clone().and_then(|key| {
            TtsClient::new(&config.api_url, key, &config.model)
                .map_err(|err| {
                    tracing::warn!(target: "presenter::study::audio", error = %err, "TTS client not built");
                })
                .ok()
        });
        if client.is_some() {
            tracing::info!(
                target: "presenter::study::audio",
                model = %config.model,
                cap = config.monthly_chars,
                dir = %config.dir.display(),
                voices = ?config.voices,
                "Bible read-aloud on (Soniox TTS)"
            );
        } else {
            tracing::info!(
                target: "presenter::study::audio",
                "Bible read-aloud off: no PRESENTER_LISTEN_SONIOX_API_KEY"
            );
        }
        let cache = AudioCache::new(config.dir.clone(), config.cache_bytes);
        let peer = config.peer_url.as_deref().and_then(peer::PeerCache::new);
        Self {
            config,
            client,
            cache,
            peer,
            synthesis: tokio::sync::Mutex::new(()),
            jobs: std::sync::Mutex::new(std::collections::HashMap::new()),
            answer_within: ANSWER_WITHIN,
        }
    }

    /// `PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS` shortens the wait before a
    /// "preparing" answer (the E2E specs exercise the page's asking again).
    pub(crate) fn from_env() -> Self {
        let mut audio = Self::new(StudyAudioConfig::from_env());
        if let Some(ms) = std::env::var("PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS")
            .ok()
            .and_then(|raw| raw.trim().parse::<u64>().ok())
        {
            audio.answer_within = std::time::Duration::from_millis(ms);
        }
        audio
    }

    #[cfg(test)]
    pub(crate) fn with_answer_within(mut self, within: std::time::Duration) -> Self {
        self.answer_within = within;
        self
    }

    fn month() -> String {
        chrono::Local::now().format("%Y-%m").to_string()
    }

    pub(crate) async fn status(&self) -> AudioStatus {
        let cache = self.cache.clone();
        let month = Self::month();
        let used = blocking(move || cache.usage(&month))
            .await
            .map_or(0, |usage| usage.characters);
        let enabled = self.client.is_some();
        AudioStatus {
            enabled,
            reason: (!enabled).then(|| NOT_CONFIGURED.to_string()),
            voices: if enabled {
                self.config.voices.clone()
            } else {
                BTreeMap::new()
            },
            used,
            cap: self.config.monthly_chars,
        }
    }

    /// The chosen voice: the asked one if on offer, else the language's first.
    fn voice(&self, language: &str, asked: Option<&str>) -> Result<String, StudyAudioError> {
        let voices = self
            .config
            .voices
            .get(language)
            .ok_or(StudyAudioError::NoVoice)?;
        match asked {
            None => voices.first().cloned().ok_or(StudyAudioError::NoVoice),
            Some(name) if voices.iter().any(|voice| voice == name) => Ok(name.to_string()),
            Some(_) => Err(StudyAudioError::UnknownVoice),
        }
    }

    /// The chapter's recording, waiting for a synthesis however long it takes
    /// (the tests' path; the page asks through [`Self::ask`]).
    #[cfg(test)]
    pub(crate) async fn chapter(
        self: &Arc<Self>,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<ChapterAudio, StudyAudioError> {
        let pending = match self.find(source, asked_voice).await? {
            Found::Ready(found) => return Ok(found),
            Found::Pending(pending) => pending,
        };
        let me = Arc::clone(self);
        tokio::spawn(async move {
            me.fill(pending.source, pending.voice, pending.verses, pending.key)
                .await
        })
        .await
        .map_err(|err| StudyAudioError::Store(err.to_string()))?
    }

    /// A chapter asked by the page (#1067): the recording from this site's
    /// cache, else the peer's, else a synthesis in its own task. An ask waits
    /// `answer_within` for it and then answers `Preparing`; the synthesis goes
    /// on (and counts, and stores, whatever Soniox billed) and the next ask
    /// finds it running, stored, or failed (told once).
    pub(crate) async fn ask(
        self: &Arc<Self>,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<ChapterOutcome, StudyAudioError> {
        let pending = match self.find(source, asked_voice).await? {
            Found::Ready(found) => return Ok(ChapterOutcome::Ready(found)),
            Found::Pending(pending) => pending,
        };
        let key = pending.key.clone();
        if let Some(earlier) = self.take_job(&key) {
            return earlier;
        }
        let me = Arc::clone(self);
        let mut task = tokio::spawn(async move {
            // A panic or an abort never leaves the key "running" for ever.
            let mut guard = JobGuard {
                audio: Arc::clone(&me),
                key: pending.key.clone(),
                ended: false,
            };
            let result = me
                .fill(pending.source, pending.voice, pending.verses, pending.key)
                .await;
            me.end_job(&guard.key, &result);
            guard.ended = true;
            result
        });
        match tokio::time::timeout(self.answer_within, &mut task).await {
            // Answered here; `end_job` already left a failure for the other
            // askers (30 s), a success in the cache.
            Ok(joined) => joined
                .map_err(|err| StudyAudioError::Store(err.to_string()))?
                .map(ChapterOutcome::Ready),
            Err(_) => {
                tracing::info!(
                    target: "presenter::study::audio",
                    key = %key,
                    "synthesis still running: the page asks again"
                );
                Ok(ChapterOutcome::Preparing)
            }
        }
    }

    fn jobs_lock(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, Job>> {
        self.jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A synthesis an earlier ask started: still running (`Preparing`), or
    /// failed lately (its error, told once). `None` = start one (marked
    /// running here).
    fn take_job(&self, key: &str) -> Option<Result<ChapterOutcome, StudyAudioError>> {
        let mut jobs = self.jobs_lock();
        // Failures nobody asked about again go.
        jobs.retain(|_, job| !matches!(job, Job::Failed(_, at) if at.elapsed() >= FAILURE_KEPT));
        match jobs.get(key).cloned() {
            Some(Job::Running) => Some(Ok(ChapterOutcome::Preparing)),
            Some(Job::Failed(err, _)) => Some(Err(err)),
            None => {
                jobs.insert(key.to_string(), Job::Running);
                None
            }
        }
    }

    /// The synthesis ended: stored (the cache answers from now on) or failed.
    fn end_job(&self, key: &str, result: &Result<ChapterAudio, StudyAudioError>) {
        let mut jobs = self.jobs_lock();
        match result {
            Ok(_) => {
                jobs.remove(key);
            }
            Err(err) => {
                jobs.insert(key.to_string(), Job::Failed(err.clone(), Instant::now()));
            }
        }
    }

    /// The checks before any synthesis, then this site's cache, then the peer.
    async fn find(
        &self,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<Found, StudyAudioError> {
        if self.client.is_none() {
            return Err(StudyAudioError::Off(NOT_CONFIGURED.to_string()));
        }
        let voice = self.voice(&source.language, asked_voice)?;
        let verses: Vec<VerseText> = source
            .verses
            .iter()
            .filter(|verse| !verse.text.trim().is_empty())
            .cloned()
            .collect();
        if verses.is_empty() {
            return Err(StudyAudioError::Empty);
        }
        let key = chapter_key(&source, &self.config.model, &voice, &verses);
        if let Some(found) = self.cached(&key).await? {
            return Ok(Found::Ready(found));
        }
        // A synthesis already running here: the peer was asked when it began.
        let running = matches!(self.jobs_lock().get(&key), Some(Job::Running));
        // Outside the synthesis lock: a slow peer never holds up other chapters.
        if !running {
            if let Some(found) = self.copy_from_peer(&source, &key).await {
                return Ok(Found::Ready(found));
            }
        }
        Ok(Found::Pending(Pending {
            source,
            voice,
            verses,
            key,
        }))
    }

    /// One synthesis at a time; the cache is read again under the lock, so a
    /// second phone asking the same chapter waits and pays nothing.
    async fn fill(
        &self,
        source: ChapterSource,
        voice: String,
        verses: Vec<VerseText>,
        key: String,
    ) -> Result<ChapterAudio, StudyAudioError> {
        let _turn = self.synthesis.lock().await;
        if let Some(found) = self.cached(&key).await? {
            return Ok(found);
        }
        let Some(client) = self.client.as_ref() else {
            return Err(StudyAudioError::Off(NOT_CONFIGURED.to_string()));
        };
        self.synthesize(client, &source, &voice, verses, key).await
    }

    /// The sync peer's copy of this recording, stored here; `None` = synthesise
    /// (the peer has none, is unreachable or sent a broken copy — logged).
    async fn copy_from_peer(&self, source: &ChapterSource, key: &str) -> Option<ChapterAudio> {
        let peer = self.peer.as_ref()?;
        let started = Instant::now();
        let answer = peer.fetch(key).await;
        let ms = started.elapsed().as_millis() as u64;
        let (bytes, timing) = match answer {
            peer::PeerAnswer::Hit(bytes, timing) => (bytes, timing),
            peer::PeerAnswer::Miss => {
                tracing::info!(
                    target: "presenter::study::audio",
                    peer = %peer.base(),
                    translation = %source.translation,
                    book = %source.book_code,
                    chapter = source.chapter,
                    ms,
                    outcome = "peer-miss",
                    "the peer has no recording of this chapter"
                );
                return None;
            }
            peer::PeerAnswer::Failed(error) => {
                tracing::warn!(
                    target: "presenter::study::audio",
                    peer = %peer.base(),
                    translation = %source.translation,
                    book = %source.book_code,
                    chapter = source.chapter,
                    ms,
                    error = %error,
                    outcome = "peer-failed",
                    "the peer's recording could not be read; synthesising"
                );
                return None;
            }
        };
        let cache = self.cache.clone();
        let stored_key = key.to_string();
        let stored_timing = timing.clone();
        let stored = blocking(move || cache.store(&stored_key, &bytes, &stored_timing)).await;
        if let Err(err) = &stored {
            tracing::warn!(target: "presenter::study::audio", error = %err, "the peer's recording not stored");
        }
        tracing::info!(
            target: "presenter::study::audio",
            peer = %peer.base(),
            translation = %source.translation,
            book = %source.book_code,
            chapter = source.chapter,
            seconds = timing.duration,
            ms,
            outcome = "from-peer",
            "chapter copied from the peer, nothing paid"
        );
        if let Ok(evicted) = stored {
            log_evicted(&evicted);
        }
        Some(ChapterAudio {
            key: key.to_string(),
            timing,
            cached: true,
        })
    }

    /// A stored recording's timing, for the peer (never synthesises).
    pub(crate) async fn stored_timing(
        &self,
        key: &str,
    ) -> Result<Option<ChapterTiming>, StudyAudioError> {
        if !cache::is_key(key) {
            return Ok(None);
        }
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.timing(&key)).await
    }

    async fn cached(&self, key: &str) -> Result<Option<ChapterAudio>, StudyAudioError> {
        let cache = self.cache.clone();
        let owned = key.to_string();
        let timing = blocking(move || cache.timing(&owned)).await?;
        Ok(timing.map(|timing| {
            tracing::debug!(target: "presenter::study::audio", key, "recording from the cache");
            ChapterAudio {
                key: key.to_string(),
                timing,
                cached: true,
            }
        }))
    }

    /// Adds what Soniox billed to this month's count (a failed write is
    /// logged; the next synthesis counts from the stored value).
    async fn count(&self, usage: Usage, billed: u64) {
        if billed == 0 {
            return;
        }
        let cache = self.cache.clone();
        let total = Usage {
            characters: usage.characters.saturating_add(billed),
            ..usage
        };
        if let Err(err) = blocking(move || cache.save_usage(&total)).await {
            tracing::warn!(target: "presenter::study::audio", error = %err, "monthly character count not saved");
        }
    }

    /// A stored recording's file (the router streams it, Range aware).
    pub(crate) async fn recording_path(
        &self,
        key: &str,
    ) -> Result<Option<std::path::PathBuf>, StudyAudioError> {
        if !cache::is_key(key) {
            return Ok(None);
        }
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.recording_path(&key)).await
    }

    #[cfg(test)]
    pub(crate) async fn recording(&self, key: &str) -> Result<Option<Vec<u8>>, StudyAudioError> {
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.recording(&key)).await
    }

    /// An `Arc`'d service, as `AppState` holds it.
    #[cfg(test)]
    pub(crate) fn shared(config: StudyAudioConfig) -> Arc<Self> {
        Arc::new(Self::new(config))
    }

    #[cfg(test)]
    pub(crate) fn cache_dir(&self) -> &std::path::Path {
        self.cache.dir()
    }
}

/// A paid recording left the cache: a replay pays again. Loud on purpose (the
/// cache is unbounded unless `PRESENTER_STUDY_TTS_CACHE_MB` is set).
fn log_evicted(evicted: &[String]) {
    for key in evicted {
        tracing::warn!(
            target: "presenter::study::audio",
            key = %key,
            "a paid recording was evicted by PRESENTER_STUDY_TTS_CACHE_MB: playing it again pays again"
        );
    }
}

/// The cache key: everything the recording depends on, so a corrected text or
/// another voice or model is another file. The SAME on every site for the same
/// stored text: the peer is asked by it.
pub(crate) fn chapter_key(
    source: &ChapterSource,
    model: &str,
    voice: &str,
    verses: &[VerseText],
) -> String {
    let mut hash = Sha256::new();
    hash.update(b"study-audio v1\n");
    for part in [
        source.translation.as_str(),
        source.book_code.as_str(),
        model,
        voice,
    ] {
        hash.update(part.as_bytes());
        hash.update(b"\n");
    }
    hash.update(source.chapter.to_string().as_bytes());
    hash.update(b"\n");
    for verse in verses {
        let spoken = spoken_text(&verse.text);
        hash.update(format!("{}\t{}\n", verse.verse, spoken).as_bytes());
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Marks that leave a sentence open: the voice goes on after them with
/// speech that is not in the text (#1067, Luke 4:17 MIL "…napísané:").
const OPEN_ENDINGS: [char; 6] = [':', ';', ',', '-', '\u{2013}', '\u{2014}'];
/// Closing quotes that may follow the open mark (`„Poďte,“`).
const CLOSING_QUOTES: [char; 6] = ['"', '\'', '\u{201C}', '\u{2019}', '\u{00BB}', '\u{2018}'];

/// What the voice is given for a verse's `text` (#1067): a verse that ends
/// open is spoken as a finished sentence (its last open mark becomes a full
/// stop, any closing quotes kept after it). Every other verse is passed
/// through unchanged, so its recording and chapter key stay the same.
pub(crate) fn spoken_text(text: &str) -> std::borrow::Cow<'_, str> {
    let trimmed = text.trim_end();
    let body = trimmed.trim_end_matches(CLOSING_QUOTES);
    match body.char_indices().next_back() {
        Some((at, mark)) if OPEN_ENDINGS.contains(&mark) => {
            let head = body[..at].trim_end();
            std::borrow::Cow::Owned(format!("{head}.{}", &trimmed[body.len()..]))
        }
        _ => std::borrow::Cow::Borrowed(text),
    }
}

/// `text` in pieces of at most `limit` bytes, cut at a space.
pub(crate) fn request_parts(text: &str, limit: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && current.len() + 1 + word.len() > limit {
            parts.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, StudyAudioError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| StudyAudioError::Store(err.to_string()))?
        .map_err(|err| StudyAudioError::Store(err.to_string()))
}
