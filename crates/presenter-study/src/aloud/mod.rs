//! The Bible read aloud (#1051, owner 08.12.2026; provider Soniox): a chapter is
//! synthesised when it is first asked for, kept for good, and played as one file
//! (iOS 12 keeps one file playing while the iPad is locked). Its text comes the
//! way every other verse does, the NLT never: it is never stored, so it is never
//! synthesised either.

mod cache;
mod client;
mod config;
pub(crate) mod mp3;
mod peer;
mod place;
mod recordings;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context};
use presenter_api::study::audio::{
    Audio, ChapterAudio, PlaceAsk, PlaceAudio, Preparing, ReadAloudAsk, Recording, NO_VOICE,
};
use presenter_api::study::reading::{Chapter, ChapterAsk};
use presenter_core::bible::is_remote;
use presenter_kit::{Refusal, Why};
use presenter_scripture::Scripture;
use tokio::task::JoinHandle;
use tracing::Instrument;

pub use self::cache::{ChapterTiming, Speaker};
pub use self::config::AloudConfig;

use self::cache::range_times;
use self::recordings::{ChapterSource, Made, Outcome, Recordings, VerseText};
use crate::Reader;

const LOG_TARGET: &str = "presenter::study::audio";
/// What the page shows while a chapter is synthesised (#1067).
const PREPARING: &str = "Pripravujem čítanie…";
/// How often a place being recorded is looked for.
const PLACE_POLL: Duration = Duration::from_millis(100);

pub struct Aloud {
    reader: Reader,
    scripture: Scripture,
    recordings: Arc<Recordings>,
}

fn no_recording() -> Refusal {
    Refusal::not_there("Nahrávka neexistuje")
}

/// The place of the verses (#1171): a chapter of one sentence, recorded like one.
/// `None` = no words for it in this language.
fn place_before(
    text: &Chapter,
    language: &str,
    ask: &PlaceAsk,
) -> Result<Option<ChapterSource>, Refusal> {
    let sentence = place::said(language, text, ask)?;
    Ok(sentence.map(|sentence| ChapterSource {
        translation: text.translation.clone(),
        language: language.to_string(),
        book_code: text.book_code.clone(),
        chapter: text.chapter,
        verses: vec![VerseText {
            verse: ask.verses.first().map_or(1, |span| span.from),
            text: sentence,
        }],
        silence_after: place::SILENCE_AFTER,
    }))
}

impl Aloud {
    pub(crate) fn new(config: AloudConfig, reader: Reader, scripture: Scripture) -> Self {
        Self {
            reader,
            scripture,
            recordings: Arc::new(Recordings::new(config)),
        }
    }

    /// Whether this site reads aloud, and with which voices.
    pub fn offer(&self) -> Audio {
        self.recordings.offer()
    }

    /// The recording of a chapter and of the asked place, or that one is being
    /// made: a synthesis runs on in its own task (#1067: never one request past
    /// the tunnel's 100 s).
    pub async fn chapter(&self, ask: &ReadAloudAsk) -> anyhow::Result<Recording> {
        if is_remote(&ask.translation) {
            let words = format!("{NO_VOICE} (NLT sa nikdy neukladá)");
            return Err(Refusal::new(Why::Off, words).into());
        }
        let chapter = ChapterAsk {
            translation: ask.translation.clone(),
            book_code: ask.book_code.clone(),
            chapter: ask.chapter,
        };
        let text = self.reader.chapter(&chapter).await?;
        let translation = self.scripture.translation(&ask.translation).await?;
        let voice = ask.voice.as_deref().map(str::trim);
        let voice = voice.filter(|voice| !voice.is_empty());
        let place = match &ask.place {
            None => None,
            Some(place) => place_before(&text, &translation.language, place)?,
        };
        let verses = text.verses.into_iter();
        let source = ChapterSource {
            translation: text.translation,
            language: translation.language,
            book_code: text.book_code,
            chapter: ask.chapter,
            verses: verses
                .map(|verse| VerseText {
                    verse: verse.verse,
                    text: verse.text,
                })
                .collect(),
            silence_after: Duration::ZERO,
        };
        let Outcome::Ready(made) = self.recordings.ask(source, voice).await? else {
            return Ok(preparing());
        };
        let place = match place {
            Some(place) => self.in_time(self.say(place, &made.timing.voice)).await,
            None => None,
        };
        Ok(Recording::Ready(playable(made, place)))
    }

    /// The place recorded in a task of its own, by the voice that reads its verses.
    fn say(&self, place: ChapterSource, voice: &str) -> JoinHandle<Option<Made>> {
        let recordings = Arc::clone(&self.recordings);
        let voice = voice.to_string();
        let made = async move {
            loop {
                match recordings.ask(place.clone(), Some(&voice)).await {
                    Ok(Outcome::Ready(made)) => return Some(made),
                    Ok(Outcome::Preparing) => tokio::time::sleep(PLACE_POLL).await,
                    Err(refusal) => {
                        tracing::warn!(
                            target: LOG_TARGET,
                            place = ?place.verses, error = %refusal,
                            "the place is not recorded: the verses are read without it"
                        );
                        return None;
                    }
                }
            }
        };
        tokio::spawn(made.in_current_span())
    }

    /// The place, when it is there soon: verses that can be read never wait
    /// long for it. It is recorded to the end all the same, for the next time.
    async fn in_time(&self, place: JoinHandle<Option<Made>>) -> Option<Made> {
        let within = self.recordings.config.place_within;
        match tokio::time::timeout(within, place).await {
            Ok(made) => made.unwrap_or_else(|err| {
                tracing::error!(target: LOG_TARGET, error = %err, "the place's task failed");
                None
            }),
            Err(_) => {
                tracing::info!(
                    target: LOG_TARGET,
                    within_ms = within.as_millis() as u64,
                    "the place is not ready: the verses are read without it"
                );
                None
            }
        }
    }

    /// A stored recording's file. Like the three below it reads what there is:
    /// nothing is ever paid for it.
    pub async fn file(&self, key: &str) -> anyhow::Result<PathBuf> {
        let path = self.recordings.recording_path(key).await?;
        Ok(path.ok_or_else(no_recording)?)
    }

    /// A stored recording's verse starts, for the other hall.
    pub async fn timing(&self, key: &str) -> anyhow::Result<ChapterTiming> {
        let timing = self.recordings.stored_timing(key).await?;
        Ok(timing.ok_or_else(no_recording)?)
    }

    /// In which voices there are recordings here, for the other hall.
    pub async fn voices(&self) -> anyhow::Result<BTreeSet<Speaker>> {
        Ok(self.recordings.voices().await?)
    }

    /// The verses `from..=to` of a stored recording as their own file, cut at
    /// their frames (#1067), after the recording `place` when there is one (#1171).
    pub async fn verses(
        &self,
        key: &str,
        range: (Option<u16>, Option<u16>),
        place: Option<&str>,
    ) -> anyhow::Result<Vec<u8>> {
        let missing = || Refusal::not_there("Taký úsek nahrávka nemá");
        let path = self.file(key).await?;
        let (Some(from), Some(to)) = range else {
            return Err(Refusal::unfit("Úsek nahrávky potrebuje from aj to").into());
        };
        let timing = self.recordings.stored_timing(key).await?;
        let timing = timing.ok_or_else(missing)?;
        let (start, end) = range_times(&timing.verses, from, to).ok_or_else(missing)?;
        let file = read(&path).await?;
        let before = match place {
            Some(place) => Some(read(&self.file(place).await?).await?),
            None => None,
        };
        let cut = tokio::task::spawn_blocking(move || match before {
            Some(before) => mp3::slice_after(&before, &file, start, end),
            None => mp3::slice(&file, start, end),
        })
        .await
        .context("study audio cut failed")?;
        tracing::debug!(
            target: LOG_TARGET,
            key, from, to, place, start, end = ?end, bytes = cut.as_ref().map(Vec::len),
            "verse range cut"
        );
        Ok(cut.ok_or_else(missing)?)
    }
}

async fn read(path: &Path) -> anyhow::Result<Vec<u8>> {
    let bytes = tokio::fs::read(path).await;
    bytes.map_err(|err| anyhow!("study audio unreadable: {err}"))
}

fn preparing() -> Recording {
    Recording::Preparing(Preparing {
        preparing: true,
        message: PREPARING.to_string(),
    })
}

fn playable(made: Made, place: Option<Made>) -> ChapterAudio {
    ChapterAudio {
        url: format!("/bible/study/audio/file/{}.mp3", made.key),
        voice: made.timing.voice,
        duration: made.timing.duration,
        cached: made.cached,
        verses: made.timing.verses,
        place: place.map(|place| PlaceAudio {
            key: place.key,
            duration: place.timing.duration,
        }),
    }
}
