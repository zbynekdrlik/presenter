//! #1129: a thing of the Bible (a plant, a metal, a precious stone, a fabric,
//! a scent, an animal) for the study reader's sheet: what it is, the AI article
//! with photos and videos, stored and remade as a place's (#1089), and their
//! captions in Slovak (#1117). The marks in the text come with the chapter.

use axum::extract::State;
use axum::Router;
use presenter_api::study::sheets::{ReadThing, Thing};
use presenter_api::study::stories::{
    ReadThingArticle, ReadThingCaptions, StartThingArticle, StartThingCaptions, Story,
};
use presenter_core::bible::place_story::{CaptionTexts, PlaceArticle, StoryKey};
use presenter_core::bible::things::ThingRecord;
use tracing::{debug, instrument};

use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::places::story::{ai_settings, numbering, refusal, with_links};
use crate::state::place_captions::CaptionSubject;
use crate::state::place_story::StoryRequest;
use crate::state::study_things;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadThing, thing)
        .serve(ReadThingArticle, article)
        .serve(StartThingArticle, start_article)
        .serve(ReadThingCaptions, captions)
        .serve(StartThingCaptions, start_captions)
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
    Call { at: id, ask }: Call<ReadThing>,
) -> Result<Thing, AppError> {
    let thing = known(&id)?;
    let mut verses = thing.verses();
    if let Some(numbering) = numbering(&state, ask.translation.as_deref()).await? {
        verses = numbering.renumber_all(verses);
    }
    Ok(Thing {
        id: thing.id.clone(),
        name: thing.name.clone(),
        english: thing.english.clone(),
        kind: thing.kind,
        kind_label: thing.kind.slovak().to_string(),
        also: thing.also.clone(),
        verses,
    })
}

#[instrument(skip(state))]
async fn article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadThingArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    known(&id)?;
    let key = StoryKey::Thing { thing_id: id };
    let story = state.place_story_view(&key).await?;
    with_links(&state, story, ask.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn start_article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartThingArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    let thing = known(&id)?;
    let settings = ai_settings(&state).await?;
    let request = StoryRequest::Thing { thing };
    let story = state
        .start_place_story(request, ask.update, settings)
        .await
        .map_err(refusal)?;
    with_links(&state, story, ask.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn captions(
    State(state): State<AppState>,
    call: Call<ReadThingCaptions>,
) -> Result<CaptionTexts, AppError> {
    let subject = CaptionSubject::Thing(known(&call.at)?);
    Ok(state.place_captions(subject).await?)
}

#[instrument(skip(state))]
async fn start_captions(
    State(state): State<AppState>,
    call: Call<StartThingCaptions>,
) -> Result<CaptionTexts, AppError> {
    let subject = CaptionSubject::Thing(known(&call.at)?);
    let settings = ai_settings(&state).await?;
    Ok(state.start_place_captions(subject, settings).await?)
}

#[cfg(test)]
mod tests;
