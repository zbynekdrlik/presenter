//! One chapter synthesised (#1051): the cap checked first, the verses asked 3
//! at a time, each verse part stored as it is paid (a chapter that fails half
//! way keeps them, so asking again pays only the missing verses), the parts
//! joined into one seekable file, the billed characters counted.

use std::time::Instant;

use futures_util::stream::{self, StreamExt};
use sha2::{Digest, Sha256};

use super::cache::{ChapterTiming, VerseStart};
use super::client::TtsClient;
use super::{
    blocking, log_evicted, mp3, request_parts, spoken_text, ChapterAudio, ChapterSource,
    StudyAudio, StudyAudioError, VerseText, MAX_REQUEST_BYTES, PARALLEL_VERSES,
};

/// One verse's outcome: the characters Soniox billed now, the part keys, its
/// audio (or why not).
type VerseOutcome = (u64, Vec<String>, Result<mp3::Mp3Audio, String>);

/// The key of one paid request: the same text in the same voice is the same
/// audio, whatever chapter asked for it.
pub(crate) fn part_key(model: &str, voice: &str, language: &str, text: &str) -> String {
    let mut hash = Sha256::new();
    for part in ["study-audio part v1", model, voice, language, text] {
        hash.update(part.as_bytes());
        hash.update(b"\n");
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl StudyAudio {
    pub(super) async fn synthesize(
        &self,
        client: &TtsClient,
        source: &ChapterSource,
        voice: &str,
        verses: Vec<VerseText>,
        key: String,
    ) -> Result<ChapterAudio, StudyAudioError> {
        let started = Instant::now();
        let characters: u64 = verses.iter().map(|v| v.text.chars().count() as u64).sum();
        let usage = self.check_cap(source, characters).await?;
        let results: Vec<VerseOutcome> = stream::iter(verses.clone())
            .map(|verse| async move {
                self.read_verse(client, &verse, &source.language, voice)
                    .await
            })
            .buffered(PARALLEL_VERSES)
            .collect()
            .await;
        let billed: u64 = results.iter().map(|(billed, ..)| billed).sum();
        self.count(usage, billed).await;
        let parts: Vec<String> = results
            .iter()
            .flat_map(|(_, keys, _)| keys.clone())
            .collect();
        let ms = started.elapsed().as_millis() as u64;
        let (file, timing) = match finish(&verses, voice, characters, results) {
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
                    "chapter synthesis failed (paid verses kept for the next ask)"
                );
                return Err(StudyAudioError::Provider(message));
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
            target: "presenter::study::audio",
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
        Ok(ChapterAudio {
            key,
            timing,
            cached: false,
        })
    }

    /// This month's count, or the refusal when the chapter would pass the cap.
    async fn check_cap(
        &self,
        source: &ChapterSource,
        characters: u64,
    ) -> Result<super::cache::Usage, StudyAudioError> {
        let month = Self::month();
        let cache = self.cache.clone();
        let usage = blocking(move || cache.usage(&month)).await?;
        let cap = self.config.monthly_chars;
        if usage.characters.saturating_add(characters) <= cap {
            return Ok(usage);
        }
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
        Err(StudyAudioError::Cap {
            used: usage.characters,
            cap,
        })
    }

    /// One verse, part by part: a part paid before is read back, a new one is
    /// asked and stored at once.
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
                            tracing::warn!(target: "presenter::study::audio", error = %err, "a paid verse part not stored");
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
    voice: &str,
    characters: u64,
    results: Vec<VerseOutcome>,
) -> Result<(Vec<u8>, ChapterTiming), String> {
    let audio = results
        .into_iter()
        .map(|(_, _, audio)| audio)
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
    Ok((mp3::seekable(&joined), timing))
}
