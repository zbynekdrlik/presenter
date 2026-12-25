//! A place's photo captions and video titles in Slovak (#1117): ONE
//! structured call for all the texts not known yet, no web search.

use std::collections::BTreeMap;

use presenter_core::bible::place_story::{captions_messages, captions_schema, parse_captions};

use super::PlaceStories;
use crate::ai::client::{call_structured, CallLimits};
use crate::ai::AiSettings;
use crate::state::place_captions::CaptionSubject;

/// Why there is no translation: for the log only, the sheet keeps showing
/// the texts as they are.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CaptionsFailure {
    #[error("the captions call failed")]
    Model(#[source] anyhow::Error),
    #[error("the captions answer is unusable: {0}")]
    Answer(String),
}

/// `texts` in Slovak, by the source text; one the AI left out is missing.
pub(crate) async fn translate_texts(
    stories: &PlaceStories,
    settings: &AiSettings,
    subject: CaptionSubject,
    texts: &[String],
) -> Result<BTreeMap<String, String>, CaptionsFailure> {
    let config = &stories.config;
    let messages = captions_messages(subject.names(), texts);
    let limits = CallLimits {
        max_tokens: config.max_tokens,
        timeout: config.model_timeout,
    };
    let started = std::time::Instant::now();
    let response = call_structured(&messages, settings, captions_schema(), limits)
        .await
        .map_err(CaptionsFailure::Model)?;
    let usage = response.usage.as_ref();
    let answer = response
        .choices
        .first()
        .and_then(|choice| choice.message.content.as_deref())
        .ok_or_else(|| CaptionsFailure::Answer("no content".into()))?;
    let found =
        parse_captions(answer, texts).map_err(|err| CaptionsFailure::Answer(err.to_string()))?;
    tracing::info!(
        target: "presenter::study::places",
        subject = %subject.id(),
        model = %settings.model,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        prompt_tokens = usage.and_then(|u| u.prompt_tokens),
        completion_tokens = usage.and_then(|u| u.completion_tokens),
        cost_usd = usage.and_then(|u| u.cost),
        asked = texts.len(),
        translated = found.len(),
        "place captions translated"
    );
    Ok(found)
}
