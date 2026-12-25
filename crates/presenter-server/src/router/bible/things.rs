//! #1129: a thing of the Bible (a plant, a metal, a precious stone, a fabric,
//! a scent, an animal) for the study reader's sheet.
//! - `GET /bible/study/things/{id}?translation=` = what it is and its verses,
//!   numbered as that translation does;
//! - `GET` / `POST /bible/study/things/{id}/article?translation=` = the AI
//!   article with photos and videos, stored and remade as a place's (#1089);
//! - `GET` / `POST /bible/study/things/{id}/captions` = its photo captions and
//!   video titles in Slovak (#1117).
//!
//! The marks themselves ride on `/bible/study/chapter`.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use presenter_core::bible::place_story::{CaptionTexts, StoryKey};
use presenter_core::bible::places::PlaceVerse;
use presenter_core::bible::things::{ThingKind, ThingRecord};
use serde::{Deserialize, Serialize};
use tracing::{debug, instrument};

use super::super::AppError;
use super::places::story::{
    ai_settings, numbering, refusal, with_links, ArticleQuery, ArticleView,
};
use crate::state::place_captions::CaptionSubject;
use crate::state::place_story::StoryRequest;
use crate::state::study_things;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/bible/study/things/{id}", get(thing))
        .route(
            "/bible/study/things/{id}/article",
            get(article).post(start_article),
        )
        .route(
            "/bible/study/things/{id}/captions",
            get(captions).post(start_captions),
        )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ThingDetailDto {
    id: &'static str,
    name: &'static str,
    english: &'static str,
    kind: ThingKind,
    kind_label: &'static str,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    also: &'static [String],
    verses: Vec<PlaceVerse>,
}

#[derive(Debug, Default, Deserialize)]
struct ThingQuery {
    /// The translation being read; none = KJV numbers.
    #[serde(default)]
    translation: Option<String>,
}

fn known(id: &str) -> Result<&'static ThingRecord, AppError> {
    study_things::thing(id).ok_or_else(|| {
        debug!(id, "no such study thing");
        AppError::not_found("Heslo neexistuje")
    })
}

#[instrument(skip(state))]
async fn thing(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ThingQuery>,
) -> Result<Json<ThingDetailDto>, AppError> {
    let thing = known(&id)?;
    let mut verses = thing.verses();
    if let Some(numbering) = numbering(&state, query.translation.as_deref()).await? {
        verses = verses.into_iter().map(|v| numbering.renumber(v)).collect();
    }
    Ok(Json(ThingDetailDto {
        id: &thing.id,
        name: &thing.name,
        english: &thing.english,
        kind: thing.kind,
        kind_label: thing.kind.slovak(),
        also: &thing.also,
        verses,
    }))
}

#[instrument(skip(state))]
async fn article(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ArticleQuery>,
) -> Result<Json<ArticleView>, AppError> {
    known(&id)?;
    let key = StoryKey::Thing { thing_id: id };
    let story = state.place_story_view(&key).await?;
    with_links(&state, story, &query).await
}

#[instrument(skip(state))]
async fn start_article(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ArticleQuery>,
) -> Result<Json<ArticleView>, AppError> {
    let thing = known(&id)?;
    let settings = ai_settings(&state).await?;
    let request = StoryRequest::Thing { thing };
    let story = state
        .start_place_story(request, query.update(), settings)
        .await
        .map_err(refusal)?;
    with_links(&state, story, &query).await
}

#[instrument(skip(state))]
async fn captions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CaptionTexts>, AppError> {
    let subject = CaptionSubject::Thing(known(&id)?);
    Ok(Json(state.place_captions(subject).await?))
}

#[instrument(skip(state))]
async fn start_captions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CaptionTexts>, AppError> {
    let subject = CaptionSubject::Thing(known(&id)?);
    let settings = ai_settings(&state).await?;
    Ok(Json(state.start_place_captions(subject, settings).await?))
}

#[cfg(test)]
mod tests;
