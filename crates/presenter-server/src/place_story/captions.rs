//! A place's photo captions and video titles in Slovak (#1117): ONE
//! structured call for all the texts not known yet, no web search.

use std::collections::BTreeMap;

use presenter_ai::{Ai, Answer};
use presenter_core::bible::place_story::{captions_messages, captions_schema, parse_captions};

use super::PlaceStories;
use crate::ai::question::ask;
use crate::state::place_captions::CaptionSubject;

/// `texts` in Slovak, by the source text; one the AI left out is missing, all
/// of them when it gave no answer (nobody is told: the sheet keeps showing the
/// texts as they are, #1117).
pub(crate) async fn translate_texts(
    stories: &PlaceStories,
    ai: &Ai,
    subject: CaptionSubject,
    texts: &[String],
) -> BTreeMap<String, String> {
    let messages = captions_messages(subject.names(), texts);
    let question = stories.config.question(&messages, captions_schema());
    let read = |answer: Answer| parse_captions(&answer.text, texts);
    let found = ask(ai, question, read).await.unwrap_or_default();
    tracing::info!(
        target: "presenter::study::places",
        subject = %subject.id(),
        asked = texts.len(),
        translated = found.len(),
        "place captions translated"
    );
    found
}
