//! One chapter synthesised (#1051): the cap checked first, the verses asked 3
//! at a time, each verse part stored as it is paid (a chapter that fails half
//! way keeps them, so asking again pays only the missing verses), the parts
//! joined into one seekable file, the billed characters counted.

use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use presenter_api::study::audio::VerseStart;
use presenter_kit::{Refusal, Why};
use sha2::{Digest, Sha256};

use super::super::cache::ChapterTiming;
use super::super::client::TtsClient;
use super::super::{mp3, LOG_TARGET};
use super::{blocking, log_evicted, request_parts, spoken_text};
use super::{ChapterSource, Made, Recordings, VerseText};

/// Verses asked at once (Soniox: 3 concurrent streams, 100 requests a minute).
const PARALLEL_VERSES: usize = 3;
/// A request's text at most (Soniox names no REST limit; a verse is far under).
const MAX_REQUEST_BYTES: usize = 4800;

/// One verse's outcome: the characters Soniox billed now, the part keys, its
/// audio (or why not).
type VerseOutcome = (u64, Vec<String>, Result<mp3::Mp3Audio, String>);

/// The key of one paid request: the same text in the same voice is the same
/// audio, whatever chapter asked for it.
pub(super) fn part_key(model: &str, voice: &str, language: &str, text: &str) -> String {
    let mut hash = Sha256::new();
    for part in ["study-audio part v1", model, voice, language, text] {
        hash.update(part.as_bytes());
        hash.update(b"\n");
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Recordings {
    pub(super) async fn synthesize(
        &self,
        client: &TtsClient,
        source: &ChapterSource,
        voice: &str,
        verses: Vec<VerseText>,
        key: String,
    ) -> Result<Made, Refusal> {
        let started = Instant::now();
        let characters: u64 = verses.iter().map(|v| v.text.chars().count() as u64).sum();
        self.check_cap(source, characters).await?;
        let results: Vec<VerseOutcome> = stream::iter(verses.clone())
            .map(|verse| async move {
                self.read_verse(client, &verse, &source.language, voice)
                    .await
            })
            .buffered(PARALLEL_VERSES)
            .collect()
            .await;
        let billed: u64 = results.iter().map(|(billed, ..)| billed).sum();
        self.count(billed).await;
        let parts: Vec<String> = results
            .iter()
            .flat_map(|(_, keys, _)| keys.clone())
            .collect();
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let silence = source.silence_after;
        let speaker = (voice, self.config.model.as_str());
        let (file, timing) = match finish(&verses, speaker, characters, results, silence) {
            Ok(done) => done,
            Err(message) => {
                tracing::warn!(
                    target: LOG_TARGET,
                    translation = %source.translation,
                    book = %source.book_code,
                    chapter = source.chapter,
                    voice,
                    characters = billed,
                    ms,
                    outcome = "failed",
                    error = %message,
                    "chapter synthesis failed (paid verses kept for the next ask)"
                );
                let words = format!("Nahrávku sa nepodarilo pripraviť — {message}");
                return Err(Refusal::new(Why::Provider, words));
            }
        };
        let cache = self.cache.clone();
        let stored_key = key.clone();
        let stored_timing = timing.clone();
        let evicted = blocking(move || {
            let evicted = cache.store(&stored_key, &file, &stored_timing)?;
            cache.drop_verse_parts(&parts)?;
            Ok(evicted)
        })
        .await?;
        tracing::info!(
            target: LOG_TARGET,
            translation = %source.translation,
            book = %source.book_code,
            chapter = source.chapter,
            voice,
            verses = timing.verses.len(),
            characters,
            billed,
            seconds = timing.duration,
            ms,
            evicted = evicted.len(),
            outcome = "synthesised",
            "chapter synthesised"
        );
        log_evicted(&evicted);
        Ok(Made {
            key,
            timing,
            cached: false,
        })
    }

    /// The refusal when the chapter would pass this month's cap.
    async fn check_cap(&self, source: &ChapterSource, characters: u64) -> Result<(), Refusal> {
        let month = Self::month();
        let cache = self.cache.clone();
        let usage = blocking(move || cache.usage(&month)).await?;
        let cap = self.config.monthly_chars;
        if usage.characters.saturating_add(characters) <= cap {
            return Ok(());
        }
        tracing::warn!(
            target: LOG_TARGET,
            translation = %source.translation,
            book = %source.book_code,
            chapter = source.chapter,
            characters,
            used = usage.characters,
            cap,
            outcome = "cap",
            "chapter not synthesised: the monthly cap"
        );
        let used = usage.characters;
        let words = format!(
            "Mesačný limit čítania nahlas je vyčerpaný ({used} z {cap} znakov). Už pripravené \
             kapitoly hrajú ďalej, nové od 1. dňa ďalšieho mesiaca."
        );
        Err(Refusal::new(Why::Spent, words))
    }

    /// One verse, part by part: a part paid before is read back, a new one is
    /// asked and stored at once. What the voice should say in another way belongs
    /// here and not into [`spoken_text`], which the names of the paid recordings
    /// are made of (#1213).
    async fn read_verse(
        &self,
        client: &TtsClient,
        verse: &VerseText,
        language: &str,
        voice: &str,
    ) -> VerseOutcome {
        let mut billed = 0;
        let mut keys = Vec::new();
        let mut parts = Vec::new();
        for text in request_parts(&spoken_text(&verse.text), MAX_REQUEST_BYTES) {
            let key = part_key(&self.config.model, voice, language, &text);
            keys.push(key.clone());
            let cache = self.cache.clone();
            let lookup = key.clone();
            let bytes = match blocking(move || cache.verse_part(&lookup)).await {
                Ok(Some(bytes)) => bytes,
                _ => match client.synthesize(&text, language, voice).await {
                    Ok(bytes) => {
                        billed += text.chars().count() as u64;
                        let cache = self.cache.clone();
                        let stored = bytes.clone();
                        if let Err(err) =
                            blocking(move || cache.store_verse_part(&key, &stored)).await
                        {
                            tracing::warn!(target: LOG_TARGET, error = %err, "a paid verse part not stored");
                        }
                        bytes
                    }
                    Err(err) => return (billed, keys, Err(err.to_string())),
                },
            };
            match mp3::audio_frames(&bytes) {
                Ok(audio) => parts.push(audio),
                Err(err) => return (billed, keys, Err(format!("verš {}: {err}", verse.verse))),
            }
        }
        let joined = mp3::join(parts)
            .map(|(_, joined)| joined)
            .map_err(|err| err.to_string());
        (billed, keys, joined)
    }
}

/// The joined, seekable file and its timing, or the first verse's failure.
fn finish(
    verses: &[VerseText],
    (voice, model): (&str, &str),
    characters: u64,
    results: Vec<VerseOutcome>,
    silence_after: Duration,
) -> Result<(Vec<u8>, ChapterTiming), String> {
    let audio = results
        .into_iter()
        .map(|(_, _, audio)| audio)
        .collect::<Result<Vec<_>, _>>()?;
    let (starts, joined) = mp3::join(audio).map_err(|err| err.to_string())?;
    let joined = mp3::then_silence(joined, silence_after);
    let timing = ChapterTiming {
        voice: voice.to_string(),
        model: model.to_string(),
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
    Ok((mp3::seekable(&joined), timing))
}
