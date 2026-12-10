//! The Bible read aloud in the study page (#1051): the server's read-aloud
//! settings and a chapter's recording. The recording is synthesised on the
//! server on the first ask (that can take a few seconds), then cached there.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{get_json_detail, post_json_refusal, ApiError};

/// One voice on offer for a language.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AudioVoice {
    /// `Adrian`, what the server is asked for.
    pub name: String,
    /// What the page shows (today the same name).
    pub label: String,
}

/// `GET /bible/study/audio`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioConfig {
    pub enabled: bool,
    #[serde(default)]
    pub reason: Option<String>,
    /// Per language of a translation (`sk`, `en`).
    #[serde(default)]
    pub voices: BTreeMap<String, Vec<AudioVoice>>,
    #[serde(default)]
    pub used_characters: u64,
    #[serde(default)]
    pub monthly_characters: u64,
}

/// Where a verse starts in the chapter's file.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VerseStart {
    pub verse: u16,
    /// Seconds.
    pub start: f64,
}

/// A chapter's recording: one file, the verses' starts in it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChapterAudio {
    pub url: String,
    pub voice: String,
    pub duration: f64,
    pub verses: Vec<VerseStart>,
}

/// `POST …/chapter`'s answer (#1067): the recording, or 202 "preparing" —
/// a synthesis can outlast the Cloudflare tunnel's 100 s, so it never rides
/// one request; the page asks again until the recording is there.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ChapterAnswer {
    Ready(ChapterAudio),
    Preparing(Preparing),
}

/// The 202 body: `{"preparing": true, "message": …}`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Preparing {
    pub preparing: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChapterAsk<'a> {
    translation: &'a str,
    book_code: &'a str,
    chapter: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<&'a str>,
}

pub async fn load_audio_config() -> Result<AudioConfig, ApiError> {
    get_json_detail("/bible/study/audio").await
}

/// A refusal (not set up, the monthly cap, Soniox failed) is an
/// [`ApiError::Refused`] carrying the server's Slovak sentence.
pub async fn load_chapter_audio(
    translation: &str,
    book_code: &str,
    chapter: u16,
    voice: Option<&str>,
) -> Result<ChapterAnswer, ApiError> {
    post_json_refusal(
        "/bible/study/audio/chapter",
        &ChapterAsk {
            translation,
            book_code,
            chapter,
            voice,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preparing_answer_is_not_a_recording() {
        let preparing: ChapterAnswer =
            serde_json::from_str(r#"{"preparing":true,"message":"Pripravujem čítanie…"}"#).unwrap();
        assert_eq!(
            preparing,
            ChapterAnswer::Preparing(Preparing { preparing: true })
        );
        let ready: ChapterAnswer = serde_json::from_str(
            r#"{"url":"/f.mp3","voice":"Adrian","duration":1.5,"cached":true,"verses":[{"verse":1,"start":0.0}]}"#,
        )
        .unwrap();
        assert!(matches!(ready, ChapterAnswer::Ready(audio) if audio.url == "/f.mp3"));
    }
}
