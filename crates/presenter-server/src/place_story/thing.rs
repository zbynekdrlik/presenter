//! The article of a thing (#1129): cedar, bronze, a lion. The same call with
//! the web search as a place's article; the photos are what the AI asked
//! Wikimedia Commons for and then chose by looking at them.

use presenter_ai::{Ai, Answer};
use presenter_core::bible::place_story::{parse_thing, thing_messages, thing_schema, PlaceArticle};
use presenter_core::bible::things::ThingRecord;

use super::article::{cited_sources, english_references, WORDS};
use super::photo_choice::choose_photos;
use super::{media, PlaceStories};
use crate::ai::question::ask;

pub(crate) async fn make_thing(
    stories: &PlaceStories,
    ai: &Ai,
    thing: &ThingRecord,
) -> Result<PlaceArticle, &'static str> {
    let messages = thing_messages(
        (&thing.name, &thing.english),
        thing.kind,
        &thing.also,
        &english_references(spread(thing.verses()).into_iter()),
    );
    let question = stories.config.web_question(&messages, thing_schema());
    let read = |answer: Answer| {
        parse_thing(&answer.text).map(|draft| (draft, cited_sources(answer.cited)))
    };
    let (draft, sources) = ask(ai, question, read)
        .await
        .map_err(|none| none.told(&WORDS))?;
    let article = draft.article;
    let oembed_url = &stories.config.oembed_url;
    let videos = media::check_videos(&stories.http, oembed_url, &article.video_urls).await;
    let commons_url = &stories.config.commons_url;
    let found = media::searched_photos(&stories.http, commons_url, &draft.photo_searches).await;
    let candidates = found.len();
    let photos = choose_photos(stories, ai, (&thing.name, &thing.english), found).await;
    tracing::info!(
        target: "presenter::study::places",
        thing = %thing.id,
        sources = sources.len(),
        sections = article.sections.len(),
        videos_kept = videos.len(),
        videos_dropped = article.video_urls.len().saturating_sub(videos.len()),
        searches = ?draft.photo_searches,
        candidates,
        photos = photos.len(),
        "thing article gathered"
    );
    Ok(PlaceArticle {
        sections: article.sections,
        news: article.news,
        sources,
        videos,
        photos,
    })
}

/// At most 24 verses from all over the Bible: gold's first 24 are all Exodus.
fn spread<T>(verses: Vec<T>) -> Vec<T> {
    let step = verses.len().div_ceil(super::article::MAX_REFERENCES).max(1);
    verses.into_iter().step_by(step).collect()
}

#[cfg(test)]
mod tests {
    use super::spread;

    #[test]
    fn the_verses_told_to_the_ai_come_from_the_whole_bible() {
        assert_eq!(spread(vec![1, 2, 3]), [1, 2, 3]);
        let many = spread((0..100).collect::<Vec<u32>>());
        assert_eq!(
            (many.len(), many.first(), many.last()),
            (20, Some(&0), Some(&95))
        );
        assert!(spread(Vec::<u32>::new()).is_empty());
    }
}
