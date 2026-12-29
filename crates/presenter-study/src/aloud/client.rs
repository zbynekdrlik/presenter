//! Soniox Text-to-Speech over REST (`POST /tts`, #1051): the key in the
//! `Authorization: Bearer` header, never a URL or a log line; the answer is the
//! MP3 bytes themselves. A 429 (Soniox allows 100 requests a minute), a 5xx or
//! a network failure is asked again after a pause, up to [`RETRIES`] times.

use std::time::Duration;

use presenter_kit::{Account, ApiKey};
use serde_json::json;
use thiserror::Error;

use super::LOG_TARGET;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Fixed, not left to Soniox: a place and its verses are joined into one file.
const SAMPLE_RATE: u32 = 24_000;
const RETRIES: u32 = 3;
const RETRY_PAUSE: Duration = Duration::from_secs(2);
const MAX_RETRY_PAUSE: Duration = Duration::from_secs(20);

#[derive(Debug, Error, PartialEq, Eq)]
pub(super) enum TtsError {
    #[error("Soniox odmietol požiadavku (HTTP {status}): {message}")]
    Status { status: u16, message: String },
    #[error("Soniox nie je dostupný: {0}")]
    Network(String),
}

/// Soniox's own sentence in an error body (`error_message`, `error_type`),
/// else the start of the body.
fn soniox_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            let text = value.get("error_message").and_then(|m| m.as_str())?;
            Some(match value.get("error_type").and_then(|t| t.as_str()) {
                Some(kind) => format!("{text} ({kind})"),
                None => text.to_string(),
            })
        })
        .unwrap_or_else(|| body.chars().take(200).collect())
}

/// How long a 429 asks to wait (`Retry-After` seconds), else the default
/// doubling pause; never longer than [`MAX_RETRY_PAUSE`].
fn retry_pause(header: Option<&str>, attempt: u32) -> Duration {
    header
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or_else(|| RETRY_PAUSE * 2_u32.pow(attempt))
        .min(MAX_RETRY_PAUSE)
}

pub(super) struct TtsClient {
    http: reqwest::Client,
    url: String,
    key: ApiKey,
    /// For Soniox's own log (#1187).
    call_name: String,
    model: String,
}

impl TtsClient {
    pub(super) fn new(api_url: &str, account: &Account, model: &str) -> Result<Self, TtsError> {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(network)?;
        Ok(Self {
            http,
            url: format!("{}/tts", api_url.trim_end_matches('/')),
            key: account.key.clone(),
            call_name: account.call_name("study-audio"),
            model: model.to_string(),
        })
    }

    /// The MP3 bytes Soniox answers for `text` in `language` (`sk`) and `voice`.
    pub(super) async fn synthesize(
        &self,
        text: &str,
        language: &str,
        voice: &str,
    ) -> Result<Vec<u8>, TtsError> {
        let body = json!({
            "client_reference_id": self.call_name,
            "model": self.model,
            "language": language,
            "voice": voice,
            "audio_format": "mp3",
            "sample_rate": SAMPLE_RATE,
            "text": text,
        });
        let mut attempt = 0;
        loop {
            let outcome = self.ask(&body).await;
            let retry = match &outcome {
                Err(Attempt::Again(pause, why)) if attempt < RETRIES => {
                    Some((retry_pause(pause.as_deref(), attempt), why.clone()))
                }
                _ => None,
            };
            if let Some((pause, why)) = retry {
                tracing::warn!(
                    target: LOG_TARGET,
                    attempt = attempt + 1,
                    pause_ms = pause.as_millis() as u64,
                    reason = %why,
                    "Soniox did not answer, asking again"
                );
                tokio::time::sleep(pause).await;
                attempt += 1;
                continue;
            }
            return outcome.map_err(Attempt::into_error);
        }
    }

    /// One request: the audio, or why not (and whether asking again may help).
    async fn ask(&self, body: &serde_json::Value) -> Result<Vec<u8>, Attempt> {
        let response = self
            .http
            .post(&self.url)
            .bearer_auth(&self.key.0)
            .json(body)
            .send()
            .await
            .map_err(|err| Attempt::Again(None, network(err).to_string()))?;
        let status = response.status();
        if status.is_success() {
            return response
                .bytes()
                .await
                .map(|bytes| bytes.to_vec())
                .map_err(|err| Attempt::Again(None, network(err).to_string()));
        }
        let wait = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let text = response.text().await.unwrap_or_default();
        let error = TtsError::Status {
            status: status.as_u16(),
            message: soniox_message(&text),
        };
        if status.as_u16() == 429 || status.is_server_error() {
            Err(Attempt::Again(wait, error.to_string()))
        } else {
            Err(Attempt::Final(error))
        }
    }
}

/// One request's failure: worth asking again (rate limit, 5xx, network) or not.
enum Attempt {
    /// `Retry-After`, and what happened.
    Again(Option<String>, String),
    Final(TtsError),
}

impl Attempt {
    fn into_error(self) -> TtsError {
        match self {
            Self::Final(error) => error,
            Self::Again(_, why) => TtsError::Network(why),
        }
    }
}

fn network(err: reqwest::Error) -> TtsError {
    TtsError::Network(err.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_soniox_error_reads_as_its_own_sentence() {
        let body = r#"{"error_code":401,"error_type":"unauthenticated","error_message":"Invalid API key.","request_id":"r1"}"#;
        assert_eq!(soniox_message(body), "Invalid API key. (unauthenticated)");
        assert_eq!(soniox_message("plain text"), "plain text");
    }

    #[test]
    fn a_429_waits_as_asked_but_never_long() {
        assert_eq!(retry_pause(Some("3"), 0), Duration::from_secs(3));
        assert_eq!(retry_pause(Some("600"), 0), MAX_RETRY_PAUSE);
        assert_eq!(retry_pause(None, 0), Duration::from_secs(2));
        assert_eq!(retry_pause(None, 2), Duration::from_secs(8));
        assert_eq!(retry_pause(Some("x"), 1), Duration::from_secs(4));
    }
}
