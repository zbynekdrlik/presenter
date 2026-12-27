//! The ARTICLE of a place (#1089): ONE call through the site's AI backend
//! with OpenRouter's web search and the strict article schema (a live call on
//! 17.12.2026 proved the site's model answers both together), its news cited
//! against the search's own citations, then its videos checked and its photos
//! gathered (`media.rs`).

use presenter_ai::{Ai, Answer, Cited};
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::{
    article_messages, article_schema, article_sources, parse_article, ArticleSource, PlaceArticle,
};
use presenter_core::bible::places::{parse_place_verse, PlaceRecord, PlaceVerse};

use super::{media, PlaceStories};
use crate::ai::question::{ask, Words};

/// At most this many references go into the prompt.
pub(super) const MAX_REFERENCES: usize = 24;

pub(super) const WORDS: Words = Words {
    failed: "AI článok zlyhal — skús znova.",
    unusable: "AI nevrátila použiteľný článok — skús znova.",
};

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

/// What the search cites, as sources.
pub(crate) fn cited_sources(cited: Vec<Cited>) -> Vec<ArticleSource> {
    article_sources(cited.into_iter().map(|page| ArticleSource {
        title: page.title,
        url: page.url,
        site: String::new(),
    }))
}

/// Make the place's article: the call, then its media.
pub(crate) async fn make_article(
    stories: &PlaceStories,
    ai: &Ai,
    place: &PlaceRecord,
) -> Result<PlaceArticle, &'static str> {
    let config = &stories.config;
    let messages = article_messages(
        &place.name,
        &place.english,
        place.today.as_deref(),
        &references(place),
    );
    let question = config.web_question(&messages, article_schema());
    let read = |answer: Answer| {
        let sources = cited_sources(answer.cited);
        parse_article(&answer.text, &sources).map(|draft| (draft, sources))
    };
    let (draft, sources) = ask(ai, question, read)
        .await
        .map_err(|none| none.told(&WORDS))?;
    let videos = media::check_videos(&stories.http, &config.oembed_url, &draft.video_urls).await;
    let photos = media::photos(stories, place).await;
    tracing::info!(
        target: "presenter::study::places",
        place = %place.id,
        sources = sources.len(),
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
