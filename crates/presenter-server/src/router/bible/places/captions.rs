//! #1117: the photo captions and video titles of a place in Slovak.
//! - `GET /bible/study/places/{id}/captions` = what is stored of them
//!   (`{running, missing, texts: {source: slovak}}`); the other hall reads it
//!   too, before it pays;
//! - `POST` on it brings the missing ones and answers at once; the page polls
//!   the GET while `running`. AI off and the day's cap are no error here:
//!   the sheet then shows the texts as they are.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use presenter_core::bible::place_story::CaptionTexts;
use tracing::instrument;

use super::super::super::AppError;
use super::story::{ai_settings, place};
use crate::state::place_captions::CaptionSubject;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route(
        "/bible/study/places/{id}/captions",
        get(captions).post(start_captions),
    )
}

#[instrument(skip(state))]
async fn captions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CaptionTexts>, AppError> {
    Ok(Json(
        state
            .place_captions(CaptionSubject::Place(place(&id)?))
            .await?,
    ))
}

#[instrument(skip(state))]
async fn start_captions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CaptionTexts>, AppError> {
    let subject = CaptionSubject::Place(place(&id)?);
    let settings = ai_settings(&state).await?;
    Ok(Json(state.start_place_captions(subject, settings).await?))
}
