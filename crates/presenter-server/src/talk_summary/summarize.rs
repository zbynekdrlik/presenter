//! The ONE model call of a summary (#1080): the talk's stamped paragraphs in,
//! the points + meaning out, constrained by the answer's JSON schema. Through
//! the server's one AI, never a second client.

use presenter_ai::{Ai, Answer, Limits, Question};
use presenter_core::talk_summary::{
    answer_schema, paragraphs, parse_answer, transcript_text, CaptionLine, ModelAnswer,
    PARAGRAPH_SECONDS, SYSTEM_PROMPT,
};

use crate::ai::question::{ask, Words};

const WORDS: Words = Words {
    failed: "AI zhrnutie zlyhalo — skús znova.",
    unusable: "AI nevrátila použiteľné zhrnutie — skús znova.",
};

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

/// The talk's timed lines (captions or the audio's transcript) read by the
/// model into a checked answer.
pub(crate) async fn summarize(
    ai: &Ai,
    title: &str,
    lines: &[CaptionLine],
    duration_s: Option<u32>,
    limits: Limits,
) -> Result<ModelAnswer, &'static str> {
    let transcript = transcript_text(&paragraphs(lines, PARAGRAPH_SECONDS));
    tracing::info!(
        target: "presenter::study::talk",
        lines = lines.len(),
        chars = transcript.len(),
        model = ai.model(),
        "asking the model for a talk summary"
    );
    let question = Question {
        messages: &messages(title, &transcript),
        shape: answer_schema(),
        web: None,
        limits,
    };
    let read = |answer: Answer| parse_answer(&answer.text, duration_s);
    ask(ai, question, read)
        .await
        .map_err(|none| none.told(&WORDS))
}
