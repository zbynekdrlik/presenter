//! Soniox async speech-to-text (#1080) for a talk without captions: upload
//! the audio file (`POST /v1/files`), start a transcription
//! (`POST /v1/transcriptions`, `stt-async-v6`, English), wait until it is
//! `completed`, read its tokens, then delete the transcription and the file
//! (Soniox keeps both until the client deletes them). The key rides only the
//! `Authorization: Bearer` header, never a URL or a log line.
//!
//! Settings (read once at start, with the summaries'):
//! - `PRESENTER_LISTEN_SONIOX_API_KEY`: the Soniox key the listening already
//!   uses (`<etc>/listen.env`); unset = no audio path (the page says the video
//!   has no captions and transcription is not set up here).
//! - `PRESENTER_TALK_STT_MODEL`: the async model (default `stt-async-v6`, the
//!   newest on 14.12.2026).
//! - `PRESENTER_TALK_STT_URL`: the API base (default Soniox; tests a fake).

use std::path::Path;
use std::time::{Duration, Instant};

use presenter_core::talk_summary::SttTranscript;
use serde::Deserialize;
use serde_json::json;
use tokio::io::AsyncReadExt;

use crate::study_audio::config::ApiKey;

pub(crate) const DEFAULT_API_URL: &str = "https://api.soniox.com";
pub(crate) const DEFAULT_MODEL: &str = "stt-async-v6";
/// Soniox's fixed limit for one file (300 minutes).
pub(crate) const MAX_AUDIO_S: u32 = 300 * 60;

/// The speech-to-text settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpeechConfig {
    pub(crate) key: Option<ApiKey>,
    pub(crate) model: String,
    pub(crate) api_url: String,
    /// Between two status reads.
    pub(crate) poll: Duration,
    /// The transcription may take this long (a 2 h 17 min talk took 174 s).
    pub(crate) max_wait: Duration,
    /// One HTTP request (the upload of ~60 MB included).
    pub(crate) request_timeout: Duration,
}

impl SpeechConfig {
    pub(crate) fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let value = |name: &str| {
            get(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Self {
            key: value("PRESENTER_LISTEN_SONIOX_API_KEY").map(ApiKey),
            model: value("PRESENTER_TALK_STT_MODEL").unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            api_url: value("PRESENTER_TALK_STT_URL")
                .unwrap_or_else(|| DEFAULT_API_URL.to_string())
                .trim_end_matches('/')
                .to_string(),
            poll: Duration::from_secs(5),
            max_wait: Duration::from_secs(20 * 60),
            request_timeout: Duration::from_secs(300),
        }
    }
}

/// Why no transcript came, in the words the page shows.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum SpeechFailure {
    #[error("Prepis zvuku (Soniox) odmietol požiadavku (HTTP {status}): {message}")]
    Status { status: u16, message: String },
    #[error("Prepis zvuku (Soniox) nie je dostupný: {0}")]
    Network(String),
    #[error("Prepis zvuku zlyhal: {0}")]
    Failed(String),
    #[error("Prepis zvuku trval priveľmi dlho — skús znova.")]
    Timeout,
}

/// This many failed status reads in a row end the wait.
const STATUS_ERRORS: u32 = 3;

/// A failure that asking again may cure: the network, or Soniox's 5xx.
fn is_passing(err: &SpeechFailure) -> bool {
    match err {
        SpeechFailure::Network(_) => true,
        SpeechFailure::Status { status, .. } => *status >= 500,
        SpeechFailure::Failed(_) | SpeechFailure::Timeout => false,
    }
}

/// Soniox's own sentence in an error body, else the start of the body.
fn soniox_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("error_message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(200).collect())
}

#[derive(Deserialize)]
struct Created {
    id: String,
}

#[derive(Deserialize)]
struct Status {
    status: String,
    #[serde(default)]
    error_message: Option<String>,
}

/// One Soniox async session.
struct Client<'a> {
    http: reqwest::Client,
    config: &'a SpeechConfig,
    key: &'a ApiKey,
}

impl Client<'_> {
    fn url(&self, path: &str) -> String {
        format!("{}/v1{path}", self.config.api_url)
    }

    /// The answer's body when the status is a success, else why not.
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<String, SpeechFailure> {
        let response = request
            .bearer_auth(&self.key.0)
            .send()
            .await
            .map_err(|err| SpeechFailure::Network(err.without_url().to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|err| SpeechFailure::Network(err.without_url().to_string()))?;
        if !status.is_success() {
            return Err(SpeechFailure::Status {
                status: status.as_u16(),
                message: soniox_message(&body),
            });
        }
        Ok(body)
    }

    fn parse<T: for<'de> Deserialize<'de>>(body: &str) -> Result<T, SpeechFailure> {
        serde_json::from_str(body)
            .map_err(|err| SpeechFailure::Failed(format!("nečitateľná odpoveď: {err}")))
    }

    /// `multipart/form-data` with the one `file` part (built by hand: the
    /// workspace's reqwest has no multipart feature, one field needs none).
    async fn upload(&self, audio: &Path) -> Result<String, SpeechFailure> {
        let unreadable =
            |err: std::io::Error| SpeechFailure::Failed(format!("zvuk sa nedal prečítať: {err}"));
        let size = tokio::fs::metadata(audio).await.map_err(unreadable)?.len();
        let name = audio
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("audio")
            .replace('"', "");
        let boundary = format!("presenter-{}", uuid::Uuid::new_v4().simple());
        // One buffer, the file read straight into it: a 300-minute talk is
        // ~180 MB, never held twice.
        let mut body = Vec::with_capacity(usize::try_from(size).unwrap_or(0).saturating_add(512));
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        let mut file = tokio::fs::File::open(audio).await.map_err(unreadable)?;
        file.read_to_end(&mut body).await.map_err(unreadable)?;
        drop(file);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let request = self
            .http
            .post(self.url("/files"))
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body);
        let answer = self.send(request).await?;
        Self::parse::<Created>(&answer).map(|created| created.id).inspect_err(|_| {
            // Soniox may hold a file we cannot name: its answer finds it by hand.
            tracing::warn!(target: "presenter::study::talk", answer = %answer.chars().take(300).collect::<String>(), "Soniox upload answer unreadable");
        })
    }

    async fn create(&self, file_id: &str) -> Result<String, SpeechFailure> {
        let body = json!({
            "model": self.config.model,
            "file_id": file_id,
            "language_hints": ["en"],
        });
        let request = self.http.post(self.url("/transcriptions")).json(&body);
        Ok(Self::parse::<Created>(&self.send(request).await?)?.id)
    }

    /// Read the transcription's status until it ends. A network error or a
    /// 5xx is read again (up to [`STATUS_ERRORS`] in a row): one blip must
    /// not throw away a paid transcription.
    async fn wait(&self, id: &str) -> Result<(), SpeechFailure> {
        let started = Instant::now();
        let mut errors = 0;
        loop {
            let request = self.http.get(self.url(&format!("/transcriptions/{id}")));
            let status: Status = match self.send(request).await {
                Ok(body) => {
                    errors = 0;
                    Self::parse(&body)?
                }
                Err(err) if is_passing(&err) && errors + 1 < STATUS_ERRORS => {
                    errors += 1;
                    tracing::warn!(target: "presenter::study::talk", transcription = id, errors, error = %err, "Soniox status not read, asking again");
                    tokio::time::sleep(self.config.poll).await;
                    continue;
                }
                Err(err) => return Err(err),
            };
            match status.status.as_str() {
                "completed" => return Ok(()),
                "error" => {
                    return Err(SpeechFailure::Failed(
                        status.error_message.unwrap_or_else(|| "bez správy".into()),
                    ))
                }
                _ if started.elapsed() >= self.config.max_wait => {
                    return Err(SpeechFailure::Timeout)
                }
                _ => tokio::time::sleep(self.config.poll).await,
            }
        }
    }

    async fn transcript(&self, id: &str) -> Result<SttTranscript, SpeechFailure> {
        let request = self
            .http
            .get(self.url(&format!("/transcriptions/{id}/transcript")));
        Self::parse(&self.send(request).await?)
    }

    /// Delete what Soniox keeps; a failure is logged, never the job's end.
    async fn delete(&self, path: &str) {
        let request = self.http.delete(self.url(path));
        if let Err(err) = self.send(request).await {
            tracing::warn!(target: "presenter::study::talk", path, error = %err, "Soniox object not deleted");
        }
    }
}

/// The transcript of `audio`; the file and the transcription are deleted at
/// Soniox whatever the outcome (once they exist).
pub(crate) async fn transcribe(
    config: &SpeechConfig,
    audio: &Path,
) -> Result<SttTranscript, SpeechFailure> {
    let key = config
        .key
        .as_ref()
        .ok_or_else(|| SpeechFailure::Failed("chýba kľúč".into()))?;
    let http = reqwest::Client::builder()
        .timeout(config.request_timeout)
        .build()
        .map_err(|err| SpeechFailure::Network(err.to_string()))?;
    let client = Client { http, config, key };
    let started = Instant::now();
    let file_id = client.upload(audio).await?;
    tracing::info!(target: "presenter::study::talk", file = %file_id, ms = elapsed_ms(started), model = %config.model, "audio uploaded to Soniox");
    let outcome = match client.create(&file_id).await {
        Ok(id) => {
            tracing::info!(target: "presenter::study::talk", file = %file_id, transcription = %id, "Soniox transcription started");
            let read = async {
                client.wait(&id).await?;
                client.transcript(&id).await
            }
            .await;
            client.delete(&format!("/transcriptions/{id}")).await;
            read
        }
        Err(err) => Err(err),
    };
    client.delete(&format!("/files/{file_id}")).await;
    match &outcome {
        Ok(transcript) => tracing::info!(
            target: "presenter::study::talk",
            tokens = transcript.tokens.len(),
            ms = elapsed_ms(started),
            "audio transcribed"
        ),
        Err(err) => {
            tracing::warn!(target: "presenter::study::talk", error = %err, ms = elapsed_ms(started), "audio not transcribed")
        }
    }
    outcome
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
