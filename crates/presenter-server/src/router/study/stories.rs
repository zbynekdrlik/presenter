//! What the AI writes about a place, a person or a thing (#1089, #1102, #1129),
//! the land in the time of a chapter, the captions in Slovak (#1117) and a
//! reader's own questions (#1101). A read only looks; the other hall asks the
//! same reads before it pays. A start answers at once and the page asks again
//! while it runs.

use axum::extract::State;
use axum::Router;
use presenter_api::study::stories::{
    AskQuestion, DropQuestion, KeepQuestion, ReadPersonStory, ReadPlaceArticle, ReadPlaceCaptions,
    ReadQuestions, ReadScene, ReadThingArticle, ReadThingCaptions, StartPersonStory,
    StartPlaceArticle, StartPlaceCaptions, StartScene, StartThingArticle, StartThingCaptions,
    Story,
};
use presenter_core::bible::place_story::{
    CaptionTexts, PersonStory, PlaceArticle, PlaceScene, QuestionList,
};
use presenter_study::About;
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPlaceArticle, place_article)
        .serve(StartPlaceArticle, start_place_article)
        .serve(ReadThingArticle, thing_article)
        .serve(StartThingArticle, start_thing_article)
        .serve(ReadPersonStory, person)
        .serve(StartPersonStory, start_person)
        .serve(ReadScene, scene)
        .serve(StartScene, start_scene)
        .serve(ReadPlaceCaptions, place_captions)
        .serve(StartPlaceCaptions, start_place_captions)
        .serve(ReadThingCaptions, thing_captions)
        .serve(StartThingCaptions, start_thing_captions)
        .serve(ReadQuestions, questions)
        .serve(AskQuestion, ask_question)
        .serve(KeepQuestion, keep_question)
        .serve(DropQuestion, drop_question)
}

#[instrument(skip(state))]
async fn place_article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPlaceArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    let (stories, translation) = (&state.study().stories, ask.translation.as_deref());
    Ok(stories.article(About::Place(&id), translation).await?)
}

#[instrument(skip(state))]
async fn start_place_article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartPlaceArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    let stories = &state.study().stories;
    Ok(stories.write_article(About::Place(&id), &ask).await?)
}

#[instrument(skip(state))]
async fn thing_article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadThingArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    let (stories, translation) = (&state.study().stories, ask.translation.as_deref());
    Ok(stories.article(About::Thing(&id), translation).await?)
}

#[instrument(skip(state))]
async fn start_thing_article(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartThingArticle>,
) -> Result<Story<PlaceArticle>, AppError> {
    let stories = &state.study().stories;
    Ok(stories.write_article(About::Thing(&id), &ask).await?)
}

#[instrument(skip(state))]
async fn person(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPersonStory>,
) -> Result<Story<PersonStory>, AppError> {
    let stories = &state.study().stories;
    Ok(stories.person(&id, ask.translation.as_deref()).await?)
}

#[instrument(skip(state))]
async fn start_person(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartPersonStory>,
) -> Result<Story<PersonStory>, AppError> {
    Ok(state.study().stories.write_person(&id, &ask).await?)
}

#[instrument(skip(state))]
async fn scene(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadScene>,
) -> Result<Story<PlaceScene>, AppError> {
    Ok(state.study().stories.scene(&id, &ask).await?)
}

#[instrument(skip(state))]
async fn start_scene(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartScene>,
) -> Result<Story<PlaceScene>, AppError> {
    Ok(state.study().stories.write_scene(&id, &ask).await?)
}

#[instrument(skip(state))]
async fn place_captions(
    State(state): State<AppState>,
    call: Call<ReadPlaceCaptions>,
) -> Result<CaptionTexts, AppError> {
    let about = About::Place(&call.at);
    Ok(state.study().stories.captions(about).await?)
}

#[instrument(skip(state))]
async fn start_place_captions(
    State(state): State<AppState>,
    call: Call<StartPlaceCaptions>,
) -> Result<CaptionTexts, AppError> {
    let about = About::Place(&call.at);
    Ok(state.study().stories.translate_captions(about).await?)
}

#[instrument(skip(state))]
async fn thing_captions(
    State(state): State<AppState>,
    call: Call<ReadThingCaptions>,
) -> Result<CaptionTexts, AppError> {
    let about = About::Thing(&call.at);
    Ok(state.study().stories.captions(about).await?)
}

#[instrument(skip(state))]
async fn start_thing_captions(
    State(state): State<AppState>,
    call: Call<StartThingCaptions>,
) -> Result<CaptionTexts, AppError> {
    let about = About::Thing(&call.at);
    Ok(state.study().stories.translate_captions(about).await?)
}

#[instrument(skip(state))]
async fn questions(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadQuestions>,
) -> Result<QuestionList, AppError> {
    let stories = &state.study().stories;
    Ok(stories.questions(&id, ask.translation.as_deref()).await?)
}

#[instrument(skip_all, fields(id = %at))]
async fn ask_question(
    State(state): State<AppState>,
    Call { at, ask }: Call<AskQuestion>,
) -> Result<QuestionList, AppError> {
    Ok(state.study().stories.ask(&at, &ask).await?)
}

#[instrument(skip(state))]
async fn keep_question(
    State(state): State<AppState>,
    Call {
        at: (id, question),
        ask,
    }: Call<KeepQuestion>,
) -> Result<QuestionList, AppError> {
    let (stories, translation) = (&state.study().stories, ask.translation.as_deref());
    Ok(stories
        .keep_question(&id, question, ask.kept, translation)
        .await?)
}

#[instrument(skip(state))]
async fn drop_question(
    State(state): State<AppState>,
    Call {
        at: (id, question),
        ask,
    }: Call<DropQuestion>,
) -> Result<QuestionList, AppError> {
    let (stories, translation) = (&state.study().stories, ask.translation.as_deref());
    Ok(stories.drop_question(&id, question, translation).await?)
}
