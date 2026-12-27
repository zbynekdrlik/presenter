//! #1117: the photo captions and video titles of a place in Slovak. The other
//! hall reads them too, before it pays. A start answers at once and the page
//! asks again while it runs; AI off and the day's cap are no error here: the
//! sheet then shows the texts as they are.

use axum::extract::State;
use axum::Router;
use presenter_api::study::stories::{ReadPlaceCaptions, StartPlaceCaptions};
use presenter_core::bible::place_story::CaptionTexts;
use tracing::instrument;

use super::super::super::contract::{Call, Serve};
use super::super::super::AppError;
use super::story::{ai_settings, place};
use crate::state::place_captions::CaptionSubject;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPlaceCaptions, captions)
        .serve(StartPlaceCaptions, start_captions)
}

#[instrument(skip(state))]
async fn captions(
    State(state): State<AppState>,
    call: Call<ReadPlaceCaptions>,
) -> Result<CaptionTexts, AppError> {
    let subject = CaptionSubject::Place(place(&call.at)?);
    Ok(state.place_captions(subject).await?)
}

#[instrument(skip(state))]
async fn start_captions(
    State(state): State<AppState>,
    call: Call<StartPlaceCaptions>,
) -> Result<CaptionTexts, AppError> {
    let subject = CaptionSubject::Place(place(&call.at)?);
    let settings = ai_settings(&state).await?;
    Ok(state.start_place_captions(subject, settings).await?)
}
