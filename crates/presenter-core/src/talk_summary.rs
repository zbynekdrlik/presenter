//! The summary of a recorded talk (#1080): a YouTube video's English
//! captions read by ONE model call into its points, the Bible verses each
//! names and a Slovak summary, each point with its time in the video.
//!
//! This is the pure half: the video id of a link, the caption file (yt-dlp's
//! `json3`) → timed lines → paragraphs the model reads, the model's answer
//! (schema + checks), the verses bound with the one resolver, the wire types
//! the server stores and the Study page reads, and the time links.

use serde::{Deserialize, Serialize};

use crate::bible::reading_plan::{bind_passage, BoundPassage};
use crate::bible::resolver::Versification;

mod audio_transcript;
pub use audio_transcript::{token_lines, SttToken, SttTranscript, TranscriptSource, LINE_SECONDS};

/// A paragraph the model reads spans about this many seconds of the talk.
pub const PARAGRAPH_SECONDS: u32 = 30;
/// At most this many points are kept from an answer.
pub const MAX_POINTS: usize = 60;
/// At most this many verses per point.
pub const MAX_VERSES_PER_POINT: usize = 12;

/// A YouTube video id: 11 characters of `A-Z a-z 0-9 _ -`.
fn is_video_id(text: &str) -> bool {
    text.len() == 11
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The video id of a YouTube link (`watch?v=`, `youtu.be/`, `/live/`,
/// `/shorts/`, `/embed/`, the `m.` and `music.` hosts) or of a bare id.
/// Anything else is `None`: the server never hands another site's link to
/// yt-dlp.
pub fn video_id(input: &str) -> Option<String> {
    let text = input.trim();
    if is_video_id(text) {
        return Some(text.to_string());
    }
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.split('#').next().unwrap_or("");
    let query = query.split('#').next().unwrap_or("");
    let candidate = match host {
        "youtu.be" => path.split('/').next().unwrap_or(""),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            if path == "watch" {
                query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("v="))
                    .unwrap_or("")
            } else {
                let mut parts = path.split('/');
                match parts.next() {
                    Some("live" | "shorts" | "embed") => parts.next().unwrap_or(""),
                    _ => "",
                }
            }
        }
        _ => "",
    };
    is_video_id(candidate).then(|| candidate.to_string())
}

/// The link to a moment of the video: `https://youtu.be/<id>?t=<seconds>`.
pub fn time_link(video_id: &str, start_s: u32) -> String {
    format!("https://youtu.be/{video_id}?t={start_s}")
}

/// `m:ss`, or `h:mm:ss` from an hour on.
pub fn clock(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// One caption line: where it starts in the video and what is said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionLine {
    pub start_s: u32,
    pub text: String,
}

/// Why a caption file gives no text.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CaptionError {
    #[error("the caption file is not json3: {0}")]
    Format(String),
    #[error("the caption file holds no text")]
    Empty,
}

#[derive(Deserialize)]
struct Json3 {
    #[serde(default)]
    events: Vec<Json3Event>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Json3Event {
    #[serde(default)]
    t_start_ms: u64,
    #[serde(default)]
    segs: Vec<Json3Seg>,
}

#[derive(Deserialize)]
struct Json3Seg {
    #[serde(default)]
    utf8: String,
}

/// yt-dlp's `json3` captions → the lines with text, in time order. Events
/// without segments (window styles) and the bare line breaks of YouTube's
/// rolling auto-captions carry no words and are left out.
pub fn caption_lines(json: &str) -> Result<Vec<CaptionLine>, CaptionError> {
    let file: Json3 =
        serde_json::from_str(json).map_err(|err| CaptionError::Format(err.to_string()))?;
    let mut lines: Vec<CaptionLine> = file
        .events
        .into_iter()
        .filter_map(|event| {
            let text: String = event.segs.iter().map(|seg| seg.utf8.as_str()).collect();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!text.is_empty()).then(|| CaptionLine {
                start_s: u32::try_from(event.t_start_ms / 1000).unwrap_or(u32::MAX),
                text,
            })
        })
        .collect();
    if lines.is_empty() {
        return Err(CaptionError::Empty);
    }
    lines.sort_by_key(|line| line.start_s);
    Ok(lines)
}

/// Lines joined into paragraphs of about `span_s` seconds, each stamped with
/// its first line's start: one stamp per paragraph keeps a two-hour talk
/// within one model call.
pub fn paragraphs(lines: &[CaptionLine], span_s: u32) -> Vec<CaptionLine> {
    let mut out: Vec<CaptionLine> = Vec::new();
    for line in lines {
        match out.last_mut() {
            Some(open) if line.start_s < open.start_s.saturating_add(span_s) => {
                open.text.push(' ');
                open.text.push_str(&line.text);
            }
            _ => out.push(line.clone()),
        }
    }
    out
}

/// The text the model reads: one `[m:ss] …` paragraph per line.
pub fn transcript_text(paragraphs: &[CaptionLine]) -> String {
    paragraphs
        .iter()
        .map(|p| format!("[{}] {}", clock(p.start_s), p.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One point as the model writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerPoint {
    pub title: String,
    #[serde(default)]
    pub verses: Vec<String>,
    pub key_sentence: String,
    pub summary_sk: String,
    pub start_s: u32,
}

/// The model's whole answer (`response_format` = [`answer_schema`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAnswer {
    pub meaning_sk: String,
    pub points: Vec<AnswerPoint>,
}

/// The JSON schema the model's answer must follow (OpenAI-style
/// `json_schema`, strict).
pub fn answer_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "talk_summary",
            "strict": true,
            "schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["meaningSk", "points"],
                "properties": {
                    "meaningSk": { "type": "string" },
                    "points": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["title", "verses", "keySentence", "summarySk", "startS"],
                            "properties": {
                                "title": { "type": "string" },
                                "verses": { "type": "array", "items": { "type": "string" } },
                                "keySentence": { "type": "string" },
                                "summarySk": { "type": "string" },
                                "startS": { "type": "integer" }
                            }
                        }
                    }
                }
            }
        }
    })
}

/// The instruction that goes with the transcript.
pub const SYSTEM_PROMPT: &str = "You summarise a recorded Christian talk for a Slovak pastor \
preparing a service. You get the talk's English captions (or a speech-to-text transcript of its \
audio) as `[m:ss] text` paragraphs. \
Find the talk's points in the order they are made (a numbered law, a heading, a main thought). \
For each point give: `title` = the point's name, in Slovak (keep a number the speaker gives, e.g. \
\"Zákon 3: …\"); `verses` = every Bible reference the speaker quotes or names for that point, each \
as an English book name + chapter + verses (\"Romans 8:28\", \"1 Corinthians 13:4-7\", \"Proverbs \
29:18\"), never a guess; `keySentence` = the point's main sentence as the speaker said it \
(English, verbatim from the text); `summarySk` = 2–3 sentences in Slovak of what the speaker \
says about it; `startS` = the second in the video where the point starts (from the stamps). \
`meaningSk` = 3–5 sentences in Slovak: what the whole talk means and asks of the listener. \
Plain Slovak with diacritics. Never invent content that is not in the text.";

/// Why a model answer is refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AnswerError {
    #[error("the answer is not the expected JSON: {0}")]
    Format(String),
    #[error("the answer names no point")]
    NoPoints,
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The model's text → a checked answer: points with a title, in time order,
/// times within the video, at most [`MAX_POINTS`] / [`MAX_VERSES_PER_POINT`].
pub fn parse_answer(text: &str, duration_s: Option<u32>) -> Result<ModelAnswer, AnswerError> {
    let body = text.trim();
    let body = body
        .strip_prefix("```json")
        .or_else(|| body.strip_prefix("```"))
        .map_or(body, |inner| inner.trim_end().trim_end_matches("```"));
    let raw: ModelAnswer =
        serde_json::from_str(body.trim()).map_err(|err| AnswerError::Format(err.to_string()))?;
    let mut points: Vec<AnswerPoint> = raw
        .points
        .into_iter()
        .filter(|point| !point.title.trim().is_empty())
        .map(|point| AnswerPoint {
            title: tidy(&point.title),
            verses: point
                .verses
                .iter()
                .map(|verse| tidy(verse))
                .filter(|verse| !verse.is_empty())
                .take(MAX_VERSES_PER_POINT)
                .collect(),
            key_sentence: tidy(&point.key_sentence),
            summary_sk: tidy(&point.summary_sk),
            start_s: duration_s.map_or(point.start_s, |end| point.start_s.min(end)),
        })
        .take(MAX_POINTS)
        .collect();
    if points.is_empty() {
        return Err(AnswerError::NoPoints);
    }
    points.sort_by_key(|point| point.start_s);
    Ok(ModelAnswer {
        meaning_sk: tidy(&raw.meaning_sk),
        points,
    })
}

/// `1 Corinthians 13:4` → `1Corinthians 13:4`: the binder reads the book as
/// the text before the first space.
fn joined_book(text: &str) -> Option<String> {
    let (first, rest) = text.split_once(' ')?;
    (first.len() == 1 && first.chars().all(|c| matches!(c, '1'..='3')))
        .then(|| format!("{first}{rest}"))
}

/// One reference of the model bound with the one resolver to the first
/// translation of `sources` that has it; `translation: None` = none has it
/// (the page shows the text the model wrote, not a link).
pub fn bind_verse(text: &str, sources: &[(&str, &Versification)]) -> BoundPassage {
    let bound = bind_passage(text, sources);
    if bound.translation.is_some() {
        return bound;
    }
    joined_book(text)
        .map(|joined| bind_passage(&joined, sources))
        .filter(|joined| joined.translation.is_some())
        .unwrap_or(bound)
}

/// Where a summary is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SummaryStatus {
    Running,
    Ready,
    Failed,
}

impl SummaryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "running" => Some(Self::Running),
            "ready" => Some(Self::Ready),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// One point as stored and shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryPoint {
    pub title: String,
    pub key_sentence: String,
    pub summary_sk: String,
    pub start_s: u32,
    pub verses: Vec<BoundPassage>,
}

/// The stored result of a ready summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SummaryBody {
    pub meaning_sk: String,
    pub points: Vec<SummaryPoint>,
    /// Captions or the audio's transcript (a summary stored before #1080's
    /// audio path reads as captions).
    #[serde(default)]
    pub source: TranscriptSource,
}

/// An answer with every verse bound.
pub fn bind_answer(answer: &ModelAnswer, sources: &[(&str, &Versification)]) -> SummaryBody {
    SummaryBody {
        meaning_sk: answer.meaning_sk.clone(),
        points: answer
            .points
            .iter()
            .map(|point| SummaryPoint {
                title: point.title.clone(),
                key_sentence: point.key_sentence.clone(),
                summary_sk: point.summary_sk.clone(),
                start_s: point.start_s,
                verses: point
                    .verses
                    .iter()
                    .map(|verse| bind_verse(verse, sources))
                    .collect(),
            })
            .collect(),
        source: TranscriptSource::Captions,
    }
}

/// One summary on the wire (`GET /study/talk-summaries/{id}`; the list
/// carries it without `body`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkSummary {
    pub id: i64,
    pub url: String,
    pub video_id: String,
    /// The video's title (`None` until yt-dlp read it).
    pub title: Option<String>,
    pub status: SummaryStatus,
    /// A failed summary's reason, in Slovak.
    pub error: Option<String>,
    pub created_at: String,
    pub duration_s: Option<u32>,
    pub body: Option<SummaryBody>,
}

/// `GET /study/talk-summaries`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkSummaryList {
    /// Off = this site does not run summaries (paid AI not allowed here).
    pub enabled: bool,
    pub summaries: Vec<TalkSummary>,
}

/// `POST /study/talk-summaries`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkSummaryRequest {
    pub url: String,
    /// "Znova": summarise again even when a summary of this video exists.
    #[serde(default)]
    pub again: bool,
}

#[cfg(test)]
mod tests;
