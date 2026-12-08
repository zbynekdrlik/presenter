//! The sync peer's recordings (#1051, owner 08.12: a chapter is never paid
//! twice, also not by the other site). Before a synthesis the site asks its
//! sync peer (`PRESENTER_SYNC_PEER_URL`, the song sync's SNV ↔ PP link) for the
//! same cache key: `GET /bible/study/audio/timing/<key>` then
//! `GET /bible/study/audio/file/<key>.mp3`. The peer answers only from its
//! cache (404 when it has none) and never synthesises for it. Any failure
//! (unreachable, slow, a broken copy) is logged and the site synthesises.

use std::time::Duration;

use super::cache::ChapterTiming;
use super::mp3;

/// The peer is on the tailnet: a slow answer is a dead one.
const TIMING_TIMEOUT: Duration = Duration::from_secs(4);
/// A chapter's file is a few hundred kB to a few MB.
const FILE_TIMEOUT: Duration = Duration::from_secs(30);
/// No chapter comes near this (Psalm 119 is a few MB): a bigger answer is no copy.
const MAX_ANSWER_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub(crate) enum PeerAnswer {
    Hit(Vec<u8>, ChapterTiming),
    /// The peer has no such recording.
    Miss,
    Failed(String),
}

pub(crate) struct PeerCache {
    http: reqwest::Client,
    base: String,
}

impl PeerCache {
    pub(crate) fn new(base: &str) -> Option<Self> {
        let base = base.trim().trim_end_matches('/');
        if base.is_empty() {
            return None;
        }
        let http = reqwest::Client::builder()
            .connect_timeout(TIMING_TIMEOUT)
            .build()
            .ok()?;
        Some(Self {
            http,
            base: base.to_string(),
        })
    }

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    pub(crate) async fn fetch(&self, key: &str) -> PeerAnswer {
        let timing = match self.get(&format!("timing/{key}"), TIMING_TIMEOUT).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return PeerAnswer::Miss,
            Err(err) => return PeerAnswer::Failed(err),
        };
        let Ok(timing) = serde_json::from_slice::<ChapterTiming>(&timing) else {
            return PeerAnswer::Failed("the peer's timing is no timing".to_string());
        };
        let bytes = match self.get(&format!("file/{key}.mp3"), FILE_TIMEOUT).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return PeerAnswer::Miss,
            Err(err) => return PeerAnswer::Failed(err),
        };
        match check_copy(&bytes, &timing) {
            Ok(()) => PeerAnswer::Hit(bytes, timing),
            Err(err) => PeerAnswer::Failed(err),
        }
    }

    /// `Ok(None)` = 404.
    async fn get(&self, path: &str, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let url = format!("{}/bible/study/audio/{path}", self.base);
        let response = self
            .http
            .get(url)
            .timeout(timeout)
            .send()
            .await
            .map_err(|err| err.without_url().to_string())?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_ANSWER_BYTES)
        {
            return Err("the peer's answer is too big for a chapter".to_string());
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|err| err.without_url().to_string())?;
        Ok(Some(bytes.to_vec()))
    }
}

/// A copy is kept only when its frames last what its timing says, and its
/// verses start in order inside it.
pub(crate) fn check_copy(bytes: &[u8], timing: &ChapterTiming) -> Result<(), String> {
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
    use super::super::cache::VerseStart;
    use super::super::mp3::silent_frames;
    use super::*;

    fn timing(duration: f64, starts: &[(u16, f64)]) -> ChapterTiming {
        ChapterTiming {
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

    #[test]
    fn no_peer_url_is_no_peer() {
        assert!(PeerCache::new(" ").is_none());
        assert_eq!(
            PeerCache::new("http://snv:80/").unwrap().base(),
            "http://snv:80"
        );
    }
}
