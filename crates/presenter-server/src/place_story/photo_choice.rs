//! The photos of a thing are chosen by the AI, which sees them (#1129): bronze
//! had shown an indecent statuette and a tourist at a plaque. A photo nobody
//! checked is never shown, so a failed check leaves the article without any.

use axum::http::header::CONTENT_TYPE;
use base64::Engine;
use futures_util::stream::{self, StreamExt};
use presenter_core::bible::place_story::{
    parse_photo_choice, photo_choice_messages, photo_choice_schema, ArticlePhoto,
};

use super::media::{MAX_PHOTOS, READ_TIMEOUT};
use super::PlaceStories;
use crate::ai::client::{call_structured, CallLimits};
use crate::ai::AiSettings;

/// Previews read at once.
const READ_AT_ONCE: usize = 4;
/// A 250 px preview has some 20 kB; anything bigger than this is not one.
const LARGEST_PREVIEW: usize = 1_000_000;
/// The check is asked this many times before the photos are given up.
const TRIES: usize = 2;

/// Those of `photos` the AI finds fit to show, the best first.
pub(crate) async fn choose_photos(
    stories: &PlaceStories,
    settings: &AiSettings,
    names: (&str, &str),
    photos: Vec<ArticlePhoto>,
) -> Vec<ArticlePhoto> {
    let seen: Vec<(ArticlePhoto, String)> = stream::iter(photos)
        .map(|photo| async move {
            let picture = preview(&stories.http, &photo.thumb).await?;
            Some((photo, picture))
        })
        .buffered(READ_AT_ONCE)
        .filter_map(|seen| async move { seen })
        .collect()
        .await;
    if seen.is_empty() {
        return Vec::new();
    }
    let given: Vec<(&str, String)> = seen
        .iter()
        .map(|(photo, picture)| (photo.caption.as_str(), picture.clone()))
        .collect();
    let messages = photo_choice_messages(names, &given);
    for attempt in 1..=TRIES {
        match ask(stories, settings, &messages, seen.len()).await {
            Ok(chosen) => {
                tracing::info!(target: "presenter::study::places", thing = names.1, seen = seen.len(), chosen = chosen.len(), "thing photos chosen");
                return chosen
                    .into_iter()
                    .filter_map(|at| seen.get(at).map(|(photo, _)| photo.clone()))
                    .take(MAX_PHOTOS)
                    .collect();
            }
            Err(err) => {
                tracing::warn!(target: "presenter::study::places", thing = names.1, attempt, error = %err, "thing photos could not be checked");
            }
        }
    }
    Vec::new()
}

async fn ask(
    stories: &PlaceStories,
    settings: &AiSettings,
    messages: &[serde_json::Value],
    count: usize,
) -> anyhow::Result<Vec<usize>> {
    let limits = CallLimits {
        max_tokens: stories.config.max_tokens,
        timeout: stories.config.model_timeout,
    };
    let response = call_structured(messages, settings, photo_choice_schema(), limits).await?;
    let answer = response
        .choices
        .first()
        .and_then(|choice| choice.message.content.as_deref())
        .ok_or_else(|| anyhow::anyhow!("no content"))?;
    Ok(parse_photo_choice(answer, count)?)
}

/// A photo's small preview as a `data:` URL; `None` when it cannot be read.
async fn preview(http: &reqwest::Client, thumb: &str) -> Option<String> {
    let url = thumb.replace("/500px-", "/250px-");
    let read = async {
        let response = http
            .get(&url)
            .timeout(READ_TIMEOUT)
            .send()
            .await?
            .error_for_status()?;
        let kind = response.headers().get(CONTENT_TYPE).cloned();
        Ok::<_, reqwest::Error>((kind, response.bytes().await?))
    };
    let (kind, bytes) = match read.await {
        Ok(read) => read,
        Err(err) => {
            tracing::warn!(target: "presenter::study::places", error = %err.without_url(), "photo preview not read");
            return None;
        }
    };
    let kind = kind.as_ref().and_then(|kind| kind.to_str().ok())?;
    if !kind.starts_with("image/") || bytes.len() > LARGEST_PREVIEW {
        tracing::warn!(target: "presenter::study::places", kind, bytes = bytes.len(), "photo preview is not a small picture");
        return None;
    }
    let picture = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{kind};base64,{picture}"))
}
