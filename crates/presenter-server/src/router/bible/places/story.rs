//! #1089: the stories of the study reader's sheets. A place's article and a
//! person's text come with their Bible references as links in the numbering of
//! the translation being read (#1100); an era scene is stored under its KJV
//! chapter. The reads are also what the other site asks before it pays (`peer.rs`).

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::study::stories::{
    ReadPlaceArticle, ReadScene, SceneAsk, StartPlaceArticle, StartScene, Story,
};
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::{PlaceArticle, PlaceScene, StoryKey};
use presenter_core::bible::places::PlaceRecord;
use tracing::instrument;

use super::super::super::contract::{Call, Serve};
use super::super::super::AppError;
use super::links::article_links;
use crate::place_story::StoryRefusal;
use crate::state::place_story::StoryRequest;
use crate::state::study_places::{self, Numbering};
use crate::state::AppState;

/// At most this many places go into a scene's prompt.
const SCENE_PLACES: usize = 40;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPlaceArticle, article)
        .serve(StartPlaceArticle, start_article)
        .serve(ReadScene, scene)
        .serve(StartScene, start_scene)
}

pub(in super::super) async fn numbering(
    state: &AppState,
    translation: Option<&str>,
) -> Result<Option<std::sync::Arc<Numbering>>, AppError> {
    Ok(match translation {
        Some(translation) => Numbering::load(state, translation).await?,
        None => None,
    })
}

/// The article with its references as links of `translation`.
pub(in super::super) async fn with_links(
    state: &AppState,
    mut story: Story<PlaceArticle>,
    translation: Option<&str>,
) -> Result<Story<PlaceArticle>, AppError> {
    story.links = Some(match &story.body {
        Some(article) => {
            let numbering = numbering(state, translation).await?;
            article_links(article, numbering.as_deref())
        }
        None => Default::default(),
    });
    Ok(story)
}

pub(super) fn place(id: &str) -> Result<&'static PlaceRecord, AppError> {
    study_places::place(id).ok_or_else(|| AppError::not_found("Miesto neexistuje"))
}

pub(in super::super) fn refusal(err: anyhow::Error) -> AppError {
    match err.downcast_ref::<StoryRefusal>() {
        Some(refusal @ StoryRefusal::Off) => {
            AppError::new(StatusCode::CONFLICT, anyhow::anyhow!(refusal.to_string()))
        }
        Some(refusal @ StoryRefusal::DailyCap(_)) => AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            anyhow::anyhow!(refusal.to_string()),
        ),
        None => AppError::from(err),
    }
}

#[instrument(skip(state))]
async fn article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPlaceArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    place(&id)?;
    let key = StoryKey::Article { place_id: id };
    let story = state.place_story_view(&key).await?;
    with_links(&state, story, ask.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn start_article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartPlaceArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    let place = place(&id)?;
    let settings = ai_settings(&state).await?;
    let request = StoryRequest::Article { place };
    let story = state
        .start_place_story(request, ask.update, settings)
        .await
        .map_err(refusal)?;
    with_links(&state, story, ask.translation.as_deref()).await
}

/// The scene's chapter in KJV numbering.
async fn kjv_chapter(state: &AppState, ask: &SceneAsk) -> Result<(String, u16), AppError> {
    let book = canonical_book_by_code(&ask.book)
        .ok_or_else(|| AppError::not_found("Kniha neexistuje"))?
        .code
        .to_string();
    if ask.chapter == 0 {
        return Err(AppError::not_found("Kapitola neexistuje"));
    }
    let numbering = numbering(state, ask.translation.as_deref()).await?;
    let chapter = numbering.map_or(ask.chapter, |numbering| {
        numbering.kjv_place(&book, (ask.chapter, 1)).0
    });
    Ok((book, chapter))
}

#[instrument(skip(state))]
async fn scene(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadScene>,
) -> Result<Story<PlaceScene>, AppError> {
    place(&id)?;
    let (book, chapter) = kjv_chapter(&state, &ask).await?;
    let key = StoryKey::Scene { book, chapter };
    Ok(state.place_story_view(&key).await?)
}

#[instrument(skip(state))]
async fn start_scene(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartScene>,
) -> Result<Story<PlaceScene>, AppError> {
    let tapped = place(&id)?;
    let (book, chapter) = kjv_chapter(&state, &ask.scene).await?;
    let mut places: Vec<(String, String, [f64; 2])> = study_places::place_index()
        .chapter_places(&book, chapter, SCENE_PLACES)
        .into_iter()
        .filter_map(|place| Some((place.id.clone(), place.name.clone(), place.lonlat?)))
        .collect();
    if let Some(lonlat) = tapped.lonlat {
        if !places.iter().any(|(id, _, _)| *id == tapped.id) {
            places.push((tapped.id.clone(), tapped.name.clone(), lonlat));
        }
    }
    let settings = ai_settings(&state).await?;
    let request = StoryRequest::Scene {
        book,
        chapter,
        places,
        tapped,
    };
    state
        .start_place_story(request, ask.update, settings)
        .await
        .map_err(refusal)
}

/// The AI backend, read only where this site makes stories.
pub(in super::super) async fn ai_settings(
    state: &AppState,
) -> Result<Option<crate::ai::AiSettings>, AppError> {
    if !state.place_stories_enabled() {
        return Ok(None);
    }
    Ok(Some(
        crate::router::ai::resolve_effective_settings(state).await?,
    ))
}
