//! The ONE model call of a summary (#1080): the talk's stamped paragraphs in,
//! the points + meaning out, constrained by the answer's JSON schema. Through
//! the site's AI backend (`ai::client`, OpenRouter), never a second client.

use presenter_core::talk_summary::{
    answer_schema, caption_lines, paragraphs, parse_answer, transcript_text, ModelAnswer,
    PARAGRAPH_SECONDS, SYSTEM_PROMPT,
};

use crate::ai::client::{call_structured, CallLimits};
use crate::ai::AiSettings;

/// Why the model gave no summary, in the words the page shows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SummaryFailure {
    #[error("Titulky videa sa nedali prečítať.")]
    Captions,
    #[error("AI zhrnutie zlyhalo — skús znova.")]
    Model(#[source] anyhow::Error),
    #[error("AI nevrátila použiteľné zhrnutie — skús znova.")]
    Answer(String),
}

/// The messages of the call (pure, so a test reads them).
pub(crate) fn messages(title: &str, transcript: &str) -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({ "role": "system", "content": SYSTEM_PROMPT }),
        serde_json::json!({
            "role": "user",
            "content": format!("Title: {title}\n\nCaptions:\n{transcript}"),
        }),
    ]
}

/// The captions read by the model into a checked answer.
pub(crate) async fn summarize(
    settings: &AiSettings,
    title: &str,
    json3: &str,
    duration_s: Option<u32>,
    limits: CallLimits,
) -> Result<ModelAnswer, SummaryFailure> {
    let lines = caption_lines(json3).map_err(|err| {
        tracing::warn!(target: "presenter::study::talk", error = %err, "captions unreadable");
        SummaryFailure::Captions
    })?;
    let transcript = transcript_text(&paragraphs(&lines, PARAGRAPH_SECONDS));
    tracing::info!(
        target: "presenter::study::talk",
        lines = lines.len(),
        chars = transcript.len(),
        model = %settings.model,
        "asking the model for a talk summary"
    );
    let response = call_structured(
        &messages(title, &transcript),
        settings,
        answer_schema(),
        limits,
    )
    .await
    .map_err(SummaryFailure::Model)?;
    let usage = response.usage.as_ref();
    let choice = response.choices.first();
    tracing::info!(
        target: "presenter::study::talk",
        prompt_tokens = usage.and_then(|u| u.prompt_tokens),
        completion_tokens = usage.and_then(|u| u.completion_tokens),
        finish = choice.and_then(|c| c.finish_reason.as_deref()).unwrap_or("none"),
        "talk summary answered"
    );
    let text = choice
        .and_then(|c| c.message.content.as_deref())
        .ok_or_else(|| SummaryFailure::Answer("no content".into()))?;
    parse_answer(text, duration_s).map_err(|err| SummaryFailure::Answer(err.to_string()))
}
