//! The answer to a reader's question about a place (#1101): one call with web
//! search and the strict answer schema, like the article's (`article.rs`).

use presenter_core::bible::place_story::{
    parse_answer, question_messages, question_schema, QuestionAnswer,
};
use presenter_core::bible::places::PlaceRecord;

use super::article::{cited_sources, references, web_search_tool};
use super::PlaceStories;
use crate::ai::client::{call_structured_with_tools, CallLimits};
use crate::ai::AiSettings;

/// Why there is no answer, in the words the sheet shows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum QuestionFailure {
    #[error("AI na otázku neodpovedala — skús znova.")]
    Model(#[source] anyhow::Error),
    #[error("AI nevrátila použiteľnú odpoveď — skús znova.")]
    Answer(String),
}

pub(crate) async fn make_answer(
    stories: &PlaceStories,
    settings: &AiSettings,
    place: &PlaceRecord,
    question: &str,
) -> Result<QuestionAnswer, QuestionFailure> {
    let config = &stories.config;
    let messages = question_messages(
        &place.name,
        &place.english,
        place.today.as_deref(),
        &references(place),
        question,
    );
    let tools = [web_search_tool(config.search_results, config.search_uses)];
    let limits = CallLimits {
        max_tokens: config.max_tokens,
        timeout: config.model_timeout,
    };
    let started = std::time::Instant::now();
    let response =
        call_structured_with_tools(&messages, settings, question_schema(), &tools, limits)
            .await
            .map_err(QuestionFailure::Model)?;
    let usage = response.usage.as_ref();
    let sources = cited_sources(&response);
    tracing::info!(
        target: "presenter::study::places",
        place = %place.id,
        model = %settings.model,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        prompt_tokens = usage.and_then(|u| u.prompt_tokens),
        completion_tokens = usage.and_then(|u| u.completion_tokens),
        cost_usd = usage.and_then(|u| u.cost),
        sources = sources.len(),
        "place question answered"
    );
    let text = response
        .choices
        .first()
        .and_then(|choice| choice.message.content.as_deref())
        .ok_or_else(|| QuestionFailure::Answer("no content".into()))?;
    parse_answer(text, question, sources).map_err(|err| QuestionFailure::Answer(err.to_string()))
}
