//! The ARTICLE of a place (#1089): ONE call through the site's AI backend
//! with OpenRouter's web search and the strict article schema (a live call on
//! 17.12.2026 proved the site's model answers both together), its news cited
//! against the search's own citations, then its videos checked and its photos
//! gathered (`media.rs`).

use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::{
    article_messages, article_schema, article_sources, parse_article, ArticleSource, PlaceArticle,
};
use presenter_core::bible::places::{parse_place_verse, PlaceRecord, PlaceVerse};

use super::{media, PlaceStories};
use crate::ai::client::{call_structured_with_tools, CallLimits, ChatCompletionResponse};
use crate::ai::AiSettings;

/// At most this many references go into the prompt.
pub(super) const MAX_REFERENCES: usize = 24;

/// Why there is no article, in the words the sheet shows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ArticleFailure {
    #[error("AI článok zlyhal — skús znova.")]
    Model(#[source] anyhow::Error),
    #[error("AI nevrátila použiteľný článok — skús znova.")]
    Answer(String),
}

/// The web search tool of the call.
pub(crate) fn web_search_tool(results: u32, uses: u32) -> serde_json::Value {
    serde_json::json!({
        "type": "openrouter:web_search",
        "parameters": { "engine": "exa", "max_results": results, "max_uses": uses }
    })
}

/// Where the place is mentioned, as `Matthew 4:13` (references only).
pub(crate) fn references(place: &PlaceRecord) -> Vec<String> {
    english_references(place.verses.iter().filter_map(|raw| parse_place_verse(raw)))
}

pub(crate) fn english_references(verses: impl Iterator<Item = PlaceVerse>) -> Vec<String> {
    verses
        .take(MAX_REFERENCES)
        .map(|verse| {
            let book = canonical_book_by_code(&verse.book_code)
                .map(|book| book.english_name.to_string())
                .unwrap_or(verse.book_code.clone());
            format!("{book} {}:{}", verse.chapter, verse.verse)
        })
        .collect()
}

/// The search's citations as sources.
pub(crate) fn cited_sources(response: &ChatCompletionResponse) -> Vec<ArticleSource> {
    let cited = response
        .choices
        .first()
        .and_then(|choice| choice.message.annotations.as_deref())
        .unwrap_or_default()
        .iter()
        .filter(|annotation| annotation.kind == "url_citation")
        .filter_map(|annotation| annotation.url_citation.as_ref())
        .map(|citation| ArticleSource {
            title: citation.title.trim().to_string(),
            url: citation.url.trim().to_string(),
            site: String::new(),
        });
    article_sources(cited)
}

/// One structured call with the web search: its answer and what it cites.
/// `subject` = whose article, for the log.
pub(crate) async fn web_answer(
    stories: &PlaceStories,
    settings: &AiSettings,
    subject: &str,
    messages: &[serde_json::Value],
    schema: serde_json::Value,
) -> Result<(String, Vec<ArticleSource>), ArticleFailure> {
    let config = &stories.config;
    let tools = [web_search_tool(config.search_results, config.search_uses)];
    let limits = CallLimits {
        max_tokens: config.max_tokens,
        timeout: config.model_timeout,
    };
    let started = std::time::Instant::now();
    let response = call_structured_with_tools(messages, settings, schema, &tools, limits)
        .await
        .map_err(ArticleFailure::Model)?;
    let usage = response.usage.as_ref();
    let choice = response.choices.first();
    let sources = cited_sources(&response);
    tracing::info!(
        target: "presenter::study::places",
        subject,
        model = %settings.model,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        prompt_tokens = usage.and_then(|u| u.prompt_tokens),
        completion_tokens = usage.and_then(|u| u.completion_tokens),
        cost_usd = usage.and_then(|u| u.cost),
        sources = sources.len(),
        finish = choice.and_then(|c| c.finish_reason.as_deref()).unwrap_or("none"),
        "study article answered"
    );
    let text = choice
        .and_then(|c| c.message.content.clone())
        .ok_or_else(|| ArticleFailure::Answer("no content".into()))?;
    Ok((text, sources))
}

/// Make the place's article: the call, then its media.
pub(crate) async fn make_article(
    stories: &PlaceStories,
    settings: &AiSettings,
    place: &PlaceRecord,
) -> Result<PlaceArticle, ArticleFailure> {
    let config = &stories.config;
    let messages = article_messages(
        &place.name,
        &place.english,
        place.today.as_deref(),
        &references(place),
    );
    let (text, sources) =
        web_answer(stories, settings, &place.id, &messages, article_schema()).await?;
    let draft =
        parse_article(&text, &sources).map_err(|err| ArticleFailure::Answer(err.to_string()))?;
    let videos = media::check_videos(&stories.http, &config.oembed_url, &draft.video_urls).await;
    let photos = media::photos(stories, place).await;
    tracing::info!(
        target: "presenter::study::places",
        place = %place.id,
        sections = draft.sections.len(),
        news = draft.news.len(),
        videos_kept = videos.len(),
        videos_dropped = draft.video_urls.len().saturating_sub(videos.len()),
        photos = photos.len(),
        "place article gathered"
    );
    Ok(PlaceArticle {
        sections: draft.sections,
        news: draft.news,
        sources,
        videos,
        photos,
    })
}
