//! The read-aloud settings (#1051). Nothing here ever logs the key.
//!
//! - `PRESENTER_LISTEN_SONIOX_API_KEY`: the Soniox key the listening already
//!   uses (`<etc>/listen.env`); unset = the study page says "Čítanie nahlas nie
//!   je nastavené".
//! - `PRESENTER_STUDY_TTS_VOICES`: `sk:Adrian;en:Adrian` — per language of the
//!   translation, the Soniox voices on offer, the first the default (every
//!   Soniox voice speaks every language; the owner picks one per language).
//! - `PRESENTER_STUDY_TTS_MODEL`: the Soniox TTS model (`tts-rt-v2`).
//! - `PRESENTER_STUDY_TTS_MONTHLY_CHARS`: the monthly character cap (default
//!   100 000 ≈ 2 h of speech ≈ $1.5: what a month of listening needs, #1213).
//! - `PRESENTER_STUDY_TTS_DIR`: the cache folder (default `study-audio` next
//!   to the sqlite file); `PRESENTER_STUDY_TTS_CACHE_MB`: a size cap, unset =
//!   none (owner 08.12: a recording is paid once and kept).
//! - `PRESENTER_SYNC_PEER_URL`: the other site (the song sync's), asked for a
//!   recording before any synthesis.
//! - `PRESENTER_STUDY_TTS_URL`: the API base (default Soniox; tests a fake).
//! - `PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS`: a shorter wait before a
//!   "preparing" answer (the browser tests exercise the page's asking again).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use presenter_kit::{Account, Env, Peer};

use super::LOG_TARGET;
use crate::Given;

const DEFAULT_API_URL: &str = "https://tts-rt.soniox.com";
const DEFAULT_MODEL: &str = "tts-rt-v2";
const DEFAULT_MONTHLY_CHARS: u64 = 100_000;
/// No size cap: every paid recording is kept.
const DEFAULT_CACHE_MB: u64 = 0;
const DEFAULT_VOICES: &str = "sk:Adrian;en:Adrian;cs:Adrian";
/// How long an ask waits for a synthesis before it answers "preparing".
pub(super) const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// A sentence is recorded in one to two seconds.
pub(super) const PLACE_WITHIN: Duration = Duration::from_secs(4);

/// A language the translations use (`sk`), if Soniox is asked in it.
fn is_language(language: &str) -> bool {
    matches!(language, "sk" | "en" | "cs")
}

/// `sk:Adrian,Iris;en:Adrian` → per language, the voices. An unknown language,
/// an odd name or an empty list is left out (the caller logs `skipped`).
fn parse_voices(raw: &str) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let mut voices = BTreeMap::new();
    let mut skipped = Vec::new();
    for part in raw
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let Some((language, names)) = part.split_once(':') else {
            skipped.push(part.to_string());
            continue;
        };
        let language = language.trim().to_ascii_lowercase();
        let list: Vec<String> = names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()))
            .map(str::to_string)
            .collect();
        if !is_language(&language) || list.is_empty() {
            skipped.push(part.to_string());
        } else {
            voices.insert(language, list);
        }
    }
    (voices, skipped)
}

#[derive(Debug, Clone)]
pub struct AloudConfig {
    pub account: Option<Account>,
    pub model: String,
    pub voices: BTreeMap<String, Vec<String>>,
    pub monthly_chars: u64,
    pub cache_bytes: u64,
    pub dir: PathBuf,
    pub api_url: String,
    /// The other site (`PRESENTER_SYNC_PEER_URL`), asked before a synthesis.
    pub peer: Option<Peer>,
    pub answer_within: Duration,
    /// A chapter that is ready waits this long for its place (#1171), then it is
    /// read without it.
    pub place_within: Duration,
}

impl AloudConfig {
    pub(crate) fn read(env: &Env, given: &Given) -> Self {
        let (voices, skipped) =
            parse_voices(&env.text_or("PRESENTER_STUDY_TTS_VOICES", DEFAULT_VOICES));
        if !skipped.is_empty() {
            tracing::warn!(
                target: LOG_TARGET,
                skipped = ?skipped,
                "PRESENTER_STUDY_TTS_VOICES: parts left out (unknown language or no voice)"
            );
        }
        Self {
            account: given.soniox.clone(),
            model: env.text_or("PRESENTER_STUDY_TTS_MODEL", DEFAULT_MODEL),
            voices,
            monthly_chars: env
                .parsed("PRESENTER_STUDY_TTS_MONTHLY_CHARS")
                .unwrap_or(DEFAULT_MONTHLY_CHARS),
            cache_bytes: env
                .parsed("PRESENTER_STUDY_TTS_CACHE_MB")
                .unwrap_or(DEFAULT_CACHE_MB)
                .saturating_mul(1024 * 1024),
            dir: env
                .path("PRESENTER_STUDY_TTS_DIR")
                .unwrap_or_else(|| given.folder.join("study-audio")),
            api_url: env
                .text_or("PRESENTER_STUDY_TTS_URL", DEFAULT_API_URL)
                .trim_end_matches('/')
                .to_string(),
            peer: given.peer.clone(),
            answer_within: env
                .millis("PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS")
                .unwrap_or(ANSWER_WITHIN),
            place_within: PLACE_WITHIN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_kit::ApiKey;

    fn account() -> Account {
        Account {
            key: ApiKey("key-1".to_string()),
            holder: "presenter snv".to_string(),
        }
    }

    fn read(variables: &[(&str, &str)]) -> AloudConfig {
        let given = Given {
            folder: PathBuf::from("/opt/presenter"),
            peer: Peer::at("http://pp.lan/"),
            soniox: Some(account()),
        };
        AloudConfig::read(&Env::of(variables), &given)
    }

    #[test]
    fn voices_keep_known_languages_and_plain_names() {
        let (voices, skipped) = parse_voices("sk:Adrian, Iris;en:Juliet;xx:Adrian;cs:;de");
        assert_eq!(
            voices.get("sk").unwrap(),
            &vec!["Adrian".to_string(), "Iris".to_string()]
        );
        assert_eq!(voices.get("en").unwrap(), &vec!["Juliet".to_string()]);
        assert_eq!(
            skipped,
            vec!["xx:Adrian".to_string(), "cs:".to_string(), "de".to_string()]
        );
        let (odd, _) = parse_voices("sk:Ad rian,../x");
        assert!(odd.is_empty());
    }

    #[test]
    fn defaults_cover_the_installed_languages() {
        let config = read(&[]);
        assert_eq!(config.account, Some(account()));
        assert_eq!(config.peer.unwrap().base(), "http://pp.lan");
        assert_eq!(config.model, "tts-rt-v2");
        assert_eq!(config.monthly_chars, 100_000, "a month of listening");
        assert_eq!(config.cache_bytes, 0, "no cap: paid recordings stay");
        assert_eq!(config.dir, PathBuf::from("/opt/presenter/study-audio"));
        assert_eq!(config.api_url, DEFAULT_API_URL);
        assert_eq!(config.answer_within, Duration::from_secs(20));
        for language in ["sk", "en", "cs"] {
            assert_eq!(
                config.voices.get(language).unwrap(),
                &vec!["Adrian".to_string()]
            );
        }
    }

    #[test]
    fn the_env_overrides_every_default() {
        let config = read(&[
            ("PRESENTER_STUDY_TTS_MODEL", "tts-rt-v3"),
            ("PRESENTER_STUDY_TTS_MONTHLY_CHARS", "500"),
            ("PRESENTER_STUDY_TTS_CACHE_MB", "3"),
            ("PRESENTER_STUDY_TTS_DIR", "/tmp/tts"),
            ("PRESENTER_STUDY_TTS_URL", "http://127.0.0.1:5/"),
            ("PRESENTER_STUDY_TTS_VOICES", "sk:Iris"),
            ("PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS", "0"),
        ]);
        assert_eq!(config.model, "tts-rt-v3");
        assert_eq!(config.monthly_chars, 500);
        assert_eq!(config.cache_bytes, 3 * 1024 * 1024);
        assert_eq!(config.dir, PathBuf::from("/tmp/tts"));
        assert_eq!(config.api_url, "http://127.0.0.1:5");
        assert_eq!(config.voices.len(), 1);
        assert_eq!(config.answer_within, Duration::ZERO);
    }
}
