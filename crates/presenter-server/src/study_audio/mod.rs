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
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Instant;

use futures_util::stream::{self, StreamExt};
use sha2::{Digest, Sha256};
use thiserror::Error;

use cache::{AudioCache, ChapterTiming, Usage, VerseStart};
use client::TtsClient;
use config::{StudyAudioConfig, NOT_CONFIGURED};

/// Verses asked at once (Soniox: 3 concurrent streams, 100 requests a minute).
const PARALLEL_VERSES: usize = 3;
/// A request's text at most (Soniox names no REST limit; a verse is far under).
const MAX_REQUEST_BYTES: usize = 4800;
pub(crate) const NO_VOICE: &str = "Pre tento preklad čítanie nahlas nie je";

#[derive(Debug, Error, PartialEq, Eq)]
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
        }
    }

    pub(crate) fn from_env() -> Self {
        Self::new(StudyAudioConfig::from_env())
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

    /// The chapter's recording: from the cache, else synthesised now.
    pub(crate) async fn chapter(
        &self,
        source: ChapterSource,
        asked_voice: Option<&str>,
    ) -> Result<ChapterAudio, StudyAudioError> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| StudyAudioError::Off(NOT_CONFIGURED.to_string()))?;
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
            return Ok(found);
        }
        let _turn = self.synthesis.lock().await;
        if let Some(found) = self.cached(&key).await? {
            return Ok(found);
        }
        if let Some(found) = self.copy_from_peer(&source, &key).await {
            return Ok(found);
        }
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

    async fn synthesize(
        &self,
        client: &TtsClient,
        source: &ChapterSource,
        voice: &str,
        verses: Vec<VerseText>,
        key: String,
    ) -> Result<ChapterAudio, StudyAudioError> {
        let started = Instant::now();
        let characters: u64 = verses.iter().map(|v| v.text.chars().count() as u64).sum();
        let month = Self::month();
        let cache = self.cache.clone();
        let usage = blocking(move || cache.usage(&month)).await?;
        let cap = self.config.monthly_chars;
        if usage.characters.saturating_add(characters) > cap {
            tracing::warn!(
                target: "presenter::study::audio",
                translation = %source.translation,
                book = %source.book_code,
                chapter = source.chapter,
                characters,
                used = usage.characters,
                cap,
                outcome = "cap",
                "chapter not synthesised: the monthly cap"
            );
            return Err(StudyAudioError::Cap {
                used: usage.characters,
                cap,
            });
        }
        let results: Vec<(u64, Result<mp3::Mp3Audio, String>)> = stream::iter(verses.clone())
            .map(|verse| async move { read_verse(client, &verse, &source.language, voice).await })
            .buffered(PARALLEL_VERSES)
            .collect()
            .await;
        let billed: u64 = results.iter().map(|(billed, _)| billed).sum();
        self.count(usage, billed).await;
        let outcome = finish(&verses, voice, characters, results);
        let ms = started.elapsed().as_millis() as u64;
        let (mp3_bytes, timing) = match outcome {
            Ok(done) => done,
            Err(message) => {
                tracing::warn!(
                    target: "presenter::study::audio",
                    translation = %source.translation,
                    book = %source.book_code,
                    chapter = source.chapter,
                    voice,
                    characters = billed,
                    ms,
                    outcome = "failed",
                    error = %message,
                    "chapter synthesis failed"
                );
                return Err(StudyAudioError::Provider(message));
            }
        };
        let cache = self.cache.clone();
        let stored_key = key.clone();
        let stored_timing = timing.clone();
        let evicted =
            blocking(move || cache.store(&stored_key, &mp3_bytes, &stored_timing)).await?;
        tracing::info!(
            target: "presenter::study::audio",
            translation = %source.translation,
            book = %source.book_code,
            chapter = source.chapter,
            voice,
            verses = timing.verses.len(),
            characters,
            seconds = timing.duration,
            ms,
            evicted = evicted.len(),
            outcome = "synthesised",
            "chapter synthesised"
        );
        log_evicted(&evicted);
        Ok(ChapterAudio {
            key,
            timing,
            cached: false,
        })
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

    /// A stored recording's bytes.
    pub(crate) async fn recording(&self, key: &str) -> Result<Option<Vec<u8>>, StudyAudioError> {
        if !cache::is_key(key) {
            return Ok(None);
        }
        let cache = self.cache.clone();
        let key = key.to_string();
        blocking(move || cache.recording(&key)).await
    }

    #[cfg(test)]
    pub(crate) fn cache_dir(&self) -> &std::path::Path {
        self.cache.dir()
    }
}

/// One verse: its billed characters and its frames (or why not).
async fn read_verse(
    client: &TtsClient,
    verse: &VerseText,
    language: &str,
    voice: &str,
) -> (u64, Result<mp3::Mp3Audio, String>) {
    let mut billed = 0;
    let mut parts = Vec::new();
    for part in request_parts(&verse.text, MAX_REQUEST_BYTES) {
        match client.synthesize(&part, language, voice).await {
            Ok(bytes) => {
                billed += part.chars().count() as u64;
                match mp3::audio_frames(&bytes) {
                    Ok(audio) => parts.push(audio),
                    Err(err) => return (billed, Err(format!("verš {}: {err}", verse.verse))),
                }
            }
            Err(err) => return (billed, Err(err.to_string())),
        }
    }
    (
        billed,
        mp3::join(parts)
            .map(|(_, joined)| joined)
            .map_err(|err| err.to_string()),
    )
}

/// The joined file and its timing, or the first verse's failure.
fn finish(
    verses: &[VerseText],
    voice: &str,
    characters: u64,
    results: Vec<(u64, Result<mp3::Mp3Audio, String>)>,
) -> Result<(Vec<u8>, ChapterTiming), String> {
    let audio = results
        .into_iter()
        .map(|(_, audio)| audio)
        .collect::<Result<Vec<_>, _>>()?;
    let (starts, joined) = mp3::join(audio).map_err(|err| err.to_string())?;
    let timing = ChapterTiming {
        voice: voice.to_string(),
        duration: joined.seconds(),
        characters,
        verses: verses
            .iter()
            .zip(starts)
            .map(|(verse, start)| VerseStart {
                verse: verse.verse,
                start,
            })
            .collect(),
    };
    Ok((joined.bytes, timing))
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
        hash.update(format!("{}\t{}\n", verse.verse, verse.text).as_bytes());
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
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
