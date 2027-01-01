//! The sync peer's recordings (#1051, owner 08.12: a chapter is never paid
//! twice, also not by the other site). Before a synthesis the site asks its
//! sync peer (`PRESENTER_SYNC_PEER_URL`, the song sync's SNV ↔ PP link) for the
//! same cache key: `GET /bible/study/audio/timing/<key>` then
//! `GET /bible/study/audio/file/<key>.mp3`. When the peer has no such one, it says
//! in which voices it has recordings (`GET /bible/study/audio/voices`, #1213) and is
//! asked for the chapter in those that will do. The peer answers only from its
//! cache (404 when it has none) and never synthesises for it. Any failure
//! (unreachable, slow, a broken copy) is logged and the site synthesises.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use presenter_kit::Peer;
use serde::de::DeserializeOwned;

use super::cache::{ChapterTiming, Speaker};
use super::{mp3, LOG_TARGET};

/// The peer is on the tailnet: a slow answer is a dead one. For all that is asked
/// before the file together.
pub(super) const CHAPTER_WITHIN: Duration = Duration::from_secs(4);
/// The verses wait for their place, and one sentence costs next to nothing.
pub(super) const PLACE_WITHIN: Duration = Duration::from_secs(1);
/// A chapter's file is a few hundred kB to a few MB.
const FILE_TIMEOUT: Duration = Duration::from_secs(30);
/// No chapter comes near this (Psalm 119 is a few MB): a bigger answer is no copy.
const MAX_ANSWER_BYTES: u64 = 64 * 1024 * 1024;
const AT: &str = "/bible/study/audio";

#[derive(Debug, PartialEq)]
pub(super) struct PeerCopy {
    pub(super) key: String,
    pub(super) bytes: Vec<u8>,
    pub(super) timing: ChapterTiming,
}

/// The peer's copy of the chapter under the name `wanted`, else under one of the
/// names that `others` gives for the voices the peer has (a peer older than
/// #1213 does not say which). `within` is for all that is asked before a file.
/// `Err`: the peer did not answer.
pub(super) async fn copy_of(
    peer: &Peer,
    within: Duration,
    wanted: &str,
    others: impl FnOnce(BTreeSet<Speaker>) -> Vec<String>,
) -> Result<Option<PeerCopy>, String> {
    let mut asked = Asked { peer, left: within };
    if let Some(copy) = asked.copy(wanted).await? {
        return Ok(Some(copy));
    }
    let voices = asked.read("voices").await?;
    for key in others(voices.unwrap_or_default()) {
        if let Some(copy) = asked.copy(&key).await? {
            return Ok(Some(copy));
        }
    }
    Ok(None)
}

struct Asked<'a> {
    peer: &'a Peer,
    /// The time left for the small questions.
    left: Duration,
}

impl Asked<'_> {
    async fn read<T: DeserializeOwned>(&mut self, path: &str) -> Result<Option<T>, String> {
        let began = Instant::now();
        let read = self.peer.read(&format!("{AT}/{path}"), self.left).await;
        self.left = self.left.saturating_sub(began.elapsed());
        Ok(read?)
    }

    /// What the peer has under `key`. A broken copy is none: another may be good.
    async fn copy(&mut self, key: &str) -> Result<Option<PeerCopy>, String> {
        let Some(timing) = self.read(&format!("timing/{key}")).await? else {
            return Ok(None);
        };
        let Some(bytes) = file(self.peer, key).await? else {
            return Ok(None);
        };
        if let Err(err) = check_copy(&bytes, &timing) {
            tracing::warn!(
                target: LOG_TARGET,
                peer = %self.peer.base(), key, error = %err,
                "the peer's copy is broken"
            );
            return Ok(None);
        }
        let key = key.to_string();
        Ok(Some(PeerCopy { key, bytes, timing }))
    }
}

async fn file(peer: &Peer, key: &str) -> Result<Option<Vec<u8>>, String> {
    let path = format!("{AT}/file/{key}.mp3");
    let Some(response) = peer.get(&path, FILE_TIMEOUT).await? else {
        return Ok(None);
    };
    if response
        .content_length()
        .is_some_and(|len| len > MAX_ANSWER_BYTES)
    {
        return Err("the peer's answer is too big for a chapter".to_string());
    }
    let bytes = response.bytes().await;
    let bytes = bytes.map_err(|err| err.without_url().to_string())?;
    Ok(Some(bytes.to_vec()))
}

/// A copy is kept only when its frames last what its timing says, and its
/// verses start in order inside it.
pub(super) fn check_copy(bytes: &[u8], timing: &ChapterTiming) -> Result<(), String> {
    let audio = mp3::audio_frames(bytes).map_err(|err| format!("the peer's file: {err}"))?;
    if (audio.seconds() - timing.duration).abs() > 0.05 {
        return Err(format!(
            "the peer's file lasts {:.2} s, its timing says {:.2} s",
            audio.seconds(),
            timing.duration
        ));
    }
    let ordered = timing
        .verses
        .windows(2)
        .all(|pair| pair[0].start <= pair[1].start && pair[0].verse < pair[1].verse);
    let inside = timing
        .verses
        .iter()
        .all(|verse| verse.start >= 0.0 && verse.start <= timing.duration);
    if timing.verses.is_empty() || !ordered || !inside {
        return Err("the peer's verse starts are out of order".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use presenter_api::study::audio::VerseStart;

    use super::super::mp3::silent_frames;
    use super::*;

    fn timing(duration: f64, starts: &[(u16, f64)]) -> ChapterTiming {
        ChapterTiming {
            model: "tts-rt-v2".to_string(),
            voice: "Adrian".to_string(),
            duration,
            characters: 3,
            verses: starts
                .iter()
                .map(|(verse, start)| VerseStart {
                    verse: *verse,
                    start: *start,
                })
                .collect(),
        }
    }

    #[test]
    fn a_copy_must_last_what_its_timing_says() {
        let bytes = silent_frames(50);
        assert_eq!(
            check_copy(&bytes, &timing(1.2, &[(1, 0.0), (2, 0.6)])),
            Ok(())
        );
        assert!(check_copy(&bytes, &timing(2.0, &[(1, 0.0)])).is_err());
        assert!(check_copy(&bytes, &timing(1.2, &[(2, 0.0), (1, 0.6)])).is_err());
        assert!(check_copy(&bytes, &timing(1.2, &[(1, 0.0), (2, 5.0)])).is_err());
        assert!(check_copy(&bytes, &timing(1.2, &[])).is_err());
        assert!(check_copy(b"html", &timing(1.2, &[(1, 0.0)])).is_err());
    }
}
