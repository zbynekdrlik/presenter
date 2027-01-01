//! The sync peer's recordings (#1051, owner 08.12: a chapter is never paid
//! twice, also not by the other site). Before a synthesis the site asks its
//! sync peer (`PRESENTER_SYNC_PEER_URL`, the song sync's SNV ↔ PP link) in which
//! voices it has recordings (`GET /bible/study/audio/voices`, #1213), then for the
//! chapter in those that will do: `GET /bible/study/audio/timing/<key>` and
//! `GET /bible/study/audio/file/<key>.mp3`. The peer answers only from its
//! cache (404 when it has none) and never synthesises for it. Any failure
//! (unreachable, slow, a broken copy) is logged and the site synthesises.

use std::collections::BTreeSet;
use std::time::Duration;

use presenter_kit::Peer;

use super::cache::{ChapterTiming, Speaker};
use super::mp3;

/// The peer is on the tailnet: a slow answer is a dead one. For all that is asked
/// before the file together.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(4);
/// A chapter's file is a few hundred kB to a few MB.
const FILE_TIMEOUT: Duration = Duration::from_secs(30);
/// No chapter comes near this (Psalm 119 is a few MB): a bigger answer is no copy.
const MAX_ANSWER_BYTES: u64 = 64 * 1024 * 1024;

const AT: &str = "/bible/study/audio";

#[derive(Debug, PartialEq)]
pub(super) enum PeerAnswer {
    Hit {
        key: String,
        bytes: Vec<u8>,
        timing: ChapterTiming,
    },
    /// The peer has no such recording.
    Miss,
    Failed(String),
}

/// The peer's copy of a chapter. `names` says under which keys it may be there,
/// the best first, when the peer has recordings of these voices. A peer older
/// than #1213 does not say which it has.
pub(super) async fn fetch(
    peer: &Peer,
    names: impl FnOnce(BTreeSet<Speaker>) -> Vec<String>,
) -> PeerAnswer {
    let found = tokio::time::timeout(SEARCH_TIMEOUT, search(peer, names)).await;
    let (key, timing) = match found {
        Ok(Ok(Some(found))) => found,
        Ok(Ok(None)) => return PeerAnswer::Miss,
        Ok(Err(err)) => return PeerAnswer::Failed(err),
        Err(_) => return PeerAnswer::Failed("the peer is too slow".to_string()),
    };
    let bytes = match get(peer, &format!("file/{key}.mp3"), FILE_TIMEOUT).await {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return PeerAnswer::Miss,
        Err(err) => return PeerAnswer::Failed(err),
    };
    match check_copy(&bytes, &timing) {
        Ok(()) => PeerAnswer::Hit { key, bytes, timing },
        Err(err) => PeerAnswer::Failed(err),
    }
}

async fn search(
    peer: &Peer,
    names: impl FnOnce(BTreeSet<Speaker>) -> Vec<String>,
) -> Result<Option<(String, ChapterTiming)>, String> {
    let voices = format!("{AT}/voices");
    let voices = peer.read(&voices, SEARCH_TIMEOUT).await?;
    for key in names(voices.unwrap_or_default()) {
        let timing = format!("{AT}/timing/{key}");
        if let Some(timing) = peer.read(&timing, SEARCH_TIMEOUT).await? {
            return Ok(Some((key, timing)));
        }
    }
    Ok(None)
}

async fn get(peer: &Peer, path: &str, within: Duration) -> Result<Option<Vec<u8>>, String> {
    let path = format!("{AT}/{path}");
    let Some(response) = peer.get(&path, within).await? else {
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
