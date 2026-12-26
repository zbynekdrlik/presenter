//! #1089: the place stories of the study reader's place sheet.
//! - `GET /bible/study/places/{id}/article?translation=slk-seb` = the place's
//!   stored article, with its Bible references as links in that translation's
//!   numbering (#1100);
//! - `GET /bible/study/places/{id}/scene?book=MAT&chapter=4&translation=slk-seb`
//!   = the era scene of that chapter (stored under its KJV chapter);
//! - `POST` on either starts it (`?update=1` remakes a stored one) and
//!   answers at once; the page polls the GET. 404 unknown place / book,
//!   409 this site makes no stories, 429 the day's cap of paid calls.
//!
//! The GETs are also what the other site asks before it pays (`peer.rs`).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::StoryKey;
use presenter_core::bible::text_refs::ArticleLinks;
use serde::{Deserialize, Serialize};
use tracing::instrument;

use super::super::super::AppError;
use super::links::article_links;
use crate::place_story::StoryRefusal;
use crate::state::place_story::{StoryRequest, StoryView};
use crate::state::study_places::{self, Numbering};
use crate::state::AppState;

/// At most this many places go into a scene's prompt.
const SCENE_PLACES: usize = 40;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/bible/study/places/{id}/article",
            get(article).post(start_article),
        )
        .route(
            "/bible/study/places/{id}/scene",
            get(scene).post(start_scene),
        )
}

#[derive(Debug, Default, Deserialize)]
pub(in super::super) struct ArticleQuery {
    #[serde(default)]
    update: Option<String>,
    /// The translation being read; none = KJV numbers.
    #[serde(default)]
    translation: Option<String>,
}

impl ArticleQuery {
    pub(in super::super) fn update(&self) -> bool {
        matches!(self.update.as_deref(), Some("1" | "true"))
    }
}

#[derive(Debug, Deserialize)]
struct SceneQuery {
    book: String,
    chapter: u16,
    /// The translation being read; none = KJV numbers.
    #[serde(default)]
    translation: Option<String>,
    #[serde(default)]
    update: Option<String>,
}

/// The stored article and what of it the reader can open.
#[derive(Debug, Serialize)]
pub(in super::super) struct ArticleView {
    #[serde(flatten)]
    story: StoryView,
    links: ArticleLinks,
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

pub(in super::super) async fn with_links(
    state: &AppState,
    story: StoryView,
    query: &ArticleQuery,
) -> Result<Json<ArticleView>, AppError> {
    let links = match &story.body {
        Some(body) => {
            let numbering = numbering(state, query.translation.as_deref()).await?;
            article_links(body, numbering.as_deref())
        }
        None => ArticleLinks::default(),
    };
    Ok(Json(ArticleView { story, links }))
}

pub(super) fn place(
    id: &str,
) -> Result<&'static presenter_core::bible::places::PlaceRecord, AppError> {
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
    Path(id): Path<String>,
    Query(query): Query<ArticleQuery>,
) -> Result<Json<ArticleView>, AppError> {
    place(&id)?;
    let key = StoryKey::Article { place_id: id };
    let story = state.place_story_view(&key).await?;
    with_links(&state, story, &query).await
}

#[instrument(skip(state))]
async fn start_article(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ArticleQuery>,
) -> Result<Json<ArticleView>, AppError> {
    let place = place(&id)?;
    let settings = ai_settings(&state).await?;
    let request = StoryRequest::Article { place };
    let story = state
        .start_place_story(request, query.update(), settings)
        .await
        .map_err(refusal)?;
    with_links(&state, story, &query).await
}

/// The scene's key: the chapter in KJV numbering.
async fn scene_key(state: &AppState, query: &SceneQuery) -> Result<(String, u16), AppError> {
    let book = canonical_book_by_code(&query.book)
        .ok_or_else(|| AppError::not_found("Kniha neexistuje"))?
        .code
        .to_string();
    if query.chapter == 0 {
        return Err(AppError::not_found("Kapitola neexistuje"));
    }
    let numbering = numbering(state, query.translation.as_deref()).await?;
    let chapter = numbering.map_or(query.chapter, |numbering| {
        numbering.kjv_place(&book, (query.chapter, 1)).0
    });
    Ok((book, chapter))
}

#[instrument(skip(state))]
async fn scene(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<SceneQuery>,
) -> Result<Json<StoryView>, AppError> {
    place(&id)?;
    let (book, chapter) = scene_key(&state, &query).await?;
    let key = StoryKey::Scene { book, chapter };
    Ok(Json(state.place_story_view(&key).await?))
}

#[instrument(skip(state))]
async fn start_scene(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<SceneQuery>,
) -> Result<Json<StoryView>, AppError> {
    let tapped = place(&id)?;
    let (book, chapter) = scene_key(&state, &query).await?;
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
    let update = matches!(query.update.as_deref(), Some("1" | "true"));
    let request = StoryRequest::Scene {
        book,
        chapter,
        places,
        tapped,
    };
    state
        .start_place_story(request, update, settings)
        .await
        .map(Json)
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
