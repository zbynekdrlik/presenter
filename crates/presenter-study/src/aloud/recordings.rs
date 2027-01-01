//! The recordings: one MP3 a chapter with the start of each verse, kept next to
//! the database. Made of the verses' own recordings, so each start is exact, on
//! the first ask of a chapter; the other hall's copy comes first.
//!
//! - One synthesis at a time: a second phone asking the same chapter waits and
//!   reads the cache, so a chapter is paid once. The short places have a turn of
//!   their own: a chapter that is there never waits for another one.
//! - The monthly cap is checked before a synthesis; every verse Soniox billed
//!   is counted, also when the chapter fails half way.
//! - Every synthesis logs one INFO `presenter::study::audio` line (characters,
//!   ms, outcome); a failure WARN with Soniox's message. Never the key,
//!   never the text (licensed translations).

mod synth;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use presenter_api::study::audio::{Audio, Voice, NOT_CONFIGURED, NO_VOICE};
use presenter_kit::{Refusal, Why};
use sha2::{Digest, Sha256};

use super::cache::{is_key, AudioCache, ChapterTiming, Speaker};
use super::client::TtsClient;
use super::config::AloudConfig;
use super::{peer, LOG_TARGET};
use crate::jobs::JobBoard;

/// A failed synthesis is told to EVERY ask within this long (two phones
/// polling the same chapter both hear it; no ask restarts a failing synthesis
/// at the poll rate); later the chapter is simply tried again.
const FAILURE_KEPT: Duration = Duration::from_secs(30);

/// A verse to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VerseText {
    pub(super) verse: u16,
    pub(super) text: String,
}

/// A chapter to read, with the language its voices come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChapterSource {
    pub(super) translation: String,
    pub(super) language: String,
    pub(super) book_code: String,
    pub(super) chapter: u16,
    pub(super) verses: Vec<VerseText>,
    /// The silence after the last verse.
    pub(super) silence_after: Duration,
}

impl ChapterSource {
    /// One sentence before the verses (#1171), not a chapter.
    fn is_place(&self) -> bool {
        !self.silence_after.is_zero()
    }
}

/// A recording ready to play.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Made {
    pub(super) key: String,
    pub(super) timing: ChapterTiming,
    pub(super) cached: bool,
}

/// What an ask answers (#1067): the recording, or a synthesis still running in
/// its own task (the page asks again). A synthesis can take 120 s, and the
/// Cloudflare tunnel cuts a request at 100 s.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Outcome {
    Ready(Made),
    Preparing,
}

/// A chapter as it was asked for.
struct Wanted {
    source: ChapterSource,
    verses: Vec<VerseText>,
    speaker: Speaker,
    /// Somebody chose the voice, so no other one will do.
    is_chosen: bool,
    /// The name of its recording by `speaker`.
    key: String,
}

impl Wanted {
    /// The names beside `key` that the chapter may have among recordings of these
    /// voices, the best first. The owner may choose another default voice and
    /// Soniox bring another model: what is paid plays on (#1213).
    fn others(&self, mut voices: BTreeSet<Speaker>) -> Vec<String> {
        voices.remove(&self.speaker);
        let (same, others): (Vec<_>, Vec<_>) = voices
            .into_iter()
            .partition(|by| by.voice == self.speaker.voice);
        let others = if self.is_chosen { Vec::new() } else { others };
        let name = |by: &Speaker| chapter_key(&self.source, &by.model, &by.voice, &self.verses);
        same.iter().chain(&others).map(name).collect()
    }
}

/// The cache or the peer had it, or it must be synthesised.
enum Found {
    Ready(Made),
    Pending(Wanted),
}

pub(super) struct Recordings {
    pub(super) config: AloudConfig,
    client: Option<TtsClient>,
    pub(super) cache: AudioCache,
    /// The syntheses (#1067), one at a time, by recording key: of chapters, and
    /// of places.
    chapters: JobBoard,
    places: JobBoard,
    /// One adds to the month's count at a time.
    counting: tokio::sync::Mutex<()>,
    failed: Mutex<HashMap<String, (Refusal, Instant)>>,
}

fn not_configured() -> Refusal {
    Refusal::new(Why::Off, NOT_CONFIGURED)
}

fn not_stored(err: &dyn std::fmt::Display) -> Refusal {
    tracing::error!(target: LOG_TARGET, error = %err, "a recording was not stored");
    Refusal::new(Why::Store, "Nahrávka sa neuložila")
}

impl Recordings {
    pub(super) fn new(config: AloudConfig) -> Self {
        let client = config.account.as_ref().and_then(|account| {
            TtsClient::new(&config.api_url, account, &config.model)
                .map_err(|err| {
                    tracing::warn!(target: LOG_TARGET, error = %err, "TTS client not built");
                })
                .ok()
        });
        if client.is_some() {
            tracing::info!(
                target: LOG_TARGET,
                model = %config.model,
                cap = config.monthly_chars,
                dir = %config.dir.display(),
                voices = ?config.voices,
                "Bible read-aloud on (Soniox TTS)"
            );
        } else {
            tracing::info!(
                target: LOG_TARGET,
                "Bible read-aloud off: no PRESENTER_LISTEN_SONIOX_API_KEY"
            );
        }
        let cache = AudioCache::new(config.dir.clone(), config.cache_bytes);
        Self {
            config,
            client,
            cache,
            chapters: JobBoard::new(1),
            places: JobBoard::new(1),
            counting: tokio::sync::Mutex::default(),
            failed: Mutex::default(),
        }
    }

    fn jobs(&self, source: &ChapterSource) -> &JobBoard {
        if source.is_place() {
            &self.places
        } else {
            &self.chapters
        }
    }

    fn month() -> String {
        chrono::Local::now().format("%Y-%m").to_string()
    }

    /// Whether there is a voice here, and which ones.
    pub(super) fn offer(&self) -> Audio {
        let enabled = self.client.is_some();
        let voice = |name: &String| Voice {
            name: name.clone(),
            label: name.clone(),
        };
        let voices = |names: &Vec<String>| names.iter().map(voice).collect();
        Audio {
            enabled,
            reason: (!enabled).then(|| NOT_CONFIGURED.to_string()),
            voices: if enabled {
                let offered = self.config.voices.iter();
                offered
                    .map(|(language, names)| (language.clone(), voices(names)))
                    .collect()
            } else {
                BTreeMap::new()
            },
        }
    }

    /// The asked voice if it is on offer, else the language's first. A place is
    /// said by who reads its verses, who may be on offer no more (#1213).
    fn voice(&self, source: &ChapterSource, asked: Option<&str>) -> Result<String, Refusal> {
        let voices = self.config.voices.get(&source.language);
        let first = voices.and_then(|voices| voices.first());
        let (Some(voices), Some(first)) = (voices, first) else {
            return Err(Refusal::unfit(NO_VOICE));
        };
        match asked {
            None => Ok(first.clone()),
            Some(name) if source.is_place() || voices.iter().any(|voice| voice == name) => {
                Ok(name.to_string())
            }
            Some(_) => Err(Refusal::unfit("Tento hlas tu nie je")),
        }
    }

    /// The chapter's recording, waiting for a synthesis however long it takes
    /// (the page asks through [`Self::ask`]).
    #[cfg(test)]
    pub(super) async fn chapter(
        self: &Arc<Self>,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<Made, Refusal> {
        let pending = match self.find(source, asked_voice).await? {
            Found::Ready(found) => return Ok(found),
            Found::Pending(pending) => pending,
        };
        let job = self.jobs(&pending.source).decide().await.hold(&pending.key);
        let me = Arc::clone(self);
        job.run(async move { me.fill(pending).await })
            .await
            .map_err(|err| not_stored(&err))?
    }

    /// A chapter asked by the page (#1067): the recording from this site's
    /// cache, else the peer's, else a synthesis in its own task. An ask waits
    /// `answer_within` for it and then answers `Preparing`; the synthesis goes
    /// on (and counts, and stores, whatever Soniox billed) and the next ask
    /// finds it running, stored, or failed.
    pub(super) async fn ask(
        self: &Arc<Self>,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<Outcome, Refusal> {
        let pending = match self.find(source, asked_voice).await? {
            Found::Ready(found) => return Ok(Outcome::Ready(found)),
            Found::Pending(pending) => pending,
        };
        let key = pending.key.clone();
        let jobs = self.jobs(&pending.source);
        let deciding = jobs.decide().await;
        if jobs.is_live(&key) {
            return Ok(Outcome::Preparing);
        }
        if let Some(err) = self.failed_lately(&key) {
            return Err(err);
        }
        let job = deciding.hold(&key);
        drop(deciding);
        let me = Arc::clone(self);
        let mut task = job.run(async move {
            let key = pending.key.clone();
            let result = me.fill(pending).await;
            if let Err(err) = &result {
                let failed = (err.clone(), Instant::now());
                me.failures().insert(key, failed);
            }
            result
        });
        match tokio::time::timeout(self.config.answer_within, &mut task).await {
            // The other askers find a failure kept, a success in the cache.
            Ok(joined) => joined.map_err(|err| not_stored(&err))?.map(Outcome::Ready),
            Err(_) => {
                tracing::info!(
                    target: LOG_TARGET,
                    key = %key,
                    "synthesis still running: the page asks again"
                );
                Ok(Outcome::Preparing)
            }
        }
    }

    fn failures(&self) -> MutexGuard<'_, HashMap<String, (Refusal, Instant)>> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn failed_lately(&self, key: &str) -> Option<Refusal> {
        let mut failures = self.failures();
        failures.retain(|_, (_, at)| at.elapsed() < FAILURE_KEPT);
        failures.get(key).map(|(err, _)| err.clone())
    }

    /// The checks before any synthesis, then this site's cache, then the peer.
    async fn find(
        &self,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<Found, Refusal> {
        if self.client.is_none() {
            return Err(not_configured());
        }
        let voice = self.voice(&source, asked_voice)?;
        let verses: Vec<VerseText> = source
            .verses
            .iter()
            .filter(|verse| !verse.text.trim().is_empty())
            .cloned()
            .collect();
        if verses.is_empty() {
            return Err(Refusal::unfit("Kapitola nemá text na čítanie"));
        }
        let speaker = Speaker {
            voice,
            model: self.config.model.clone(),
        };
        let wanted = Wanted {
            key: chapter_key(&source, &speaker.model, &speaker.voice, &verses),
            is_chosen: asked_voice.is_some(),
            source,
            verses,
            speaker,
        };
        if let Some(found) = self.stored(&wanted).await? {
            return Ok(Found::Ready(found));
        }
        // A synthesis already running here: the peer was asked when it began.
        // Before deciding: a slow peer never holds up other chapters.
        if !self.jobs(&wanted.source).is_live(&wanted.key) {
            if let Some(found) = self.copy_from_peer(&wanted).await {
                return Ok(Found::Ready(found));
            }
        }
        Ok(Found::Pending(wanted))
    }

    /// The recording that is here, in the wanted voice or in one that will do.
    async fn stored(&self, wanted: &Wanted) -> Result<Option<Made>, Refusal> {
        if let Some(found) = self.cached(&wanted.key).await? {
            return Ok(Some(found));
        }
        for key in wanted.others(self.voices().await?) {
            if let Some(found) = self.cached(&key).await? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// The voices that recordings are stored in here, each with its model.
    pub(super) async fn voices(&self) -> Result<BTreeSet<Speaker>, Refusal> {
        let cache = self.cache.clone();
        blocking(move || cache.voices()).await
    }

    /// The job. What is stored is looked for again now that its turn came: the
    /// job before it may have been the same chapter, and then nothing is paid.
    async fn fill(&self, wanted: Wanted) -> Result<Made, Refusal> {
        if let Some(found) = self.stored(&wanted).await? {
            return Ok(found);
        }
        let Some(client) = self.client.as_ref() else {
            return Err(not_configured());
        };
        let Wanted {
            source,
            verses,
            speaker,
            key,
            ..
        } = wanted;
        self.synthesize(client, &source, &speaker.voice, verses, key)
            .await
    }

    /// The sync peer's copy of the chapter, stored here. `None` = synthesise
    /// (the peer has none, is unreachable or sent a broken copy — logged).
    async fn copy_from_peer(&self, wanted: &Wanted) -> Option<Made> {
        let peer = self.config.peer.as_ref()?;
        let source = &wanted.source;
        let started = Instant::now();
        let within = if source.is_place() {
            peer::PLACE_WITHIN
        } else {
            peer::CHAPTER_WITHIN
        };
        let others = |voices| wanted.others(voices);
        let answer = peer::copy_of(peer, within, &wanted.key, others).await;
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let peer::PeerCopy { key, bytes, timing } = match answer {
            Ok(Some(copy)) => copy,
            Ok(None) => {
                tracing::info!(
                    target: LOG_TARGET,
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
            Err(error) => {
                tracing::warn!(
                    target: LOG_TARGET,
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
        let stored_key = key.clone();
        let stored_timing = timing.clone();
        let stored = blocking(move || cache.store(&stored_key, &bytes, &stored_timing)).await;
        if let Err(err) = &stored {
            tracing::warn!(target: LOG_TARGET, error = %err, "the peer's recording not stored");
        }
        tracing::info!(
            target: LOG_TARGET,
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
        Some(Made {
            key: key.to_string(),
            timing,
            cached: true,
        })
    }

    /// A stored recording's timing, for the peer (never synthesises).
    pub(super) async fn stored_timing(&self, key: &str) -> Result<Option<ChapterTiming>, Refusal> {
        if !is_key(key) {
            return Ok(None);
        }
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.timing(&key)).await
    }

    async fn cached(&self, key: &str) -> Result<Option<Made>, Refusal> {
        let cache = self.cache.clone();
        let owned = key.to_string();
        let timing = blocking(move || cache.timing(&owned)).await?;
        Ok(timing.map(|timing| {
            tracing::debug!(target: LOG_TARGET, key, "recording from the cache");
            Made {
                key: key.to_string(),
                timing,
                cached: true,
            }
        }))
    }

    /// Adds what Soniox billed to this month's count (a failed write is
    /// logged; the next synthesis counts from the stored value).
    async fn count(&self, billed: u64) {
        if billed == 0 {
            return;
        }
        let _alone = self.counting.lock().await;
        let cache = self.cache.clone();
        let month = Self::month();
        let add = move || {
            let mut usage = cache.usage(&month)?;
            usage.characters = usage.characters.saturating_add(billed);
            cache.save_usage(&usage)
        };
        if let Err(err) = blocking(add).await {
            tracing::warn!(target: LOG_TARGET, error = %err, "monthly character count not saved");
        }
    }

    /// A stored recording's file (the router streams it, Range aware).
    pub(super) async fn recording_path(&self, key: &str) -> Result<Option<PathBuf>, Refusal> {
        if !is_key(key) {
            return Ok(None);
        }
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.recording_path(&key)).await
    }

    #[cfg(test)]
    pub(super) async fn recording(&self, key: &str) -> Result<Option<Vec<u8>>, Refusal> {
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.recording(&key)).await
    }

    #[cfg(test)]
    pub(super) fn shared(config: AloudConfig) -> Arc<Self> {
        Arc::new(Self::new(config))
    }

    #[cfg(test)]
    pub(super) fn cache_dir(&self) -> &std::path::Path {
        self.cache.dir()
    }
}

/// A paid recording left the cache: a replay pays again. Loud on purpose (the
/// cache is unbounded unless `PRESENTER_STUDY_TTS_CACHE_MB` is set).
fn log_evicted(evicted: &[String]) {
    for key in evicted {
        tracing::warn!(
            target: LOG_TARGET,
            key = %key,
            "a paid recording was evicted by PRESENTER_STUDY_TTS_CACHE_MB: playing it again pays again"
        );
    }
}

/// The cache key: everything the recording depends on, so a corrected text or
/// another voice or model is another file. The SAME on every site for the same
/// stored text: the peer is asked by it. It never changes: under another name
/// every stored chapter would be paid again (#1213).
pub(super) fn chapter_key(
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
    if !source.silence_after.is_zero() {
        hash.update(format!("silence\t{}\n", source.silence_after.as_millis()).as_bytes());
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
/// through unchanged. It is a part of [`chapter_key`], so it stays as it is:
/// `read_verse` is the place for another way to say something.
pub(super) fn spoken_text(text: &str) -> Cow<'_, str> {
    let trimmed = text.trim_end();
    let body = trimmed.trim_end_matches(CLOSING_QUOTES);
    match body.char_indices().next_back() {
        Some((at, mark)) if OPEN_ENDINGS.contains(&mark) => {
            let head = body[..at].trim_end();
            Cow::Owned(format!("{head}.{}", &trimmed[body.len()..]))
        }
        _ => Cow::Borrowed(text),
    }
}

/// `text` in pieces of at most `limit` bytes, cut at a space.
pub(super) fn request_parts(text: &str, limit: usize) -> Vec<String> {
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

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, Refusal> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| not_stored(&err))?
        .map_err(|err| not_stored(&err))
}
