//! #1101: a reader's own questions about a place. Every request answers with
//! the whole list; a question asked is answered by the AI in its own time.

use axum::extract::State;
use axum::Router;
use presenter_api::study::stories::{AskQuestion, DropQuestion, KeepQuestion, ReadQuestions};
use presenter_core::bible::place_story::{
    clean_question, QuestionList, MAX_QUESTION, MIN_QUESTION,
};
use tracing::instrument;

use super::super::super::contract::{Call, Serve};
use super::super::super::AppError;
use super::links::text_links;
use super::story::{ai_settings, numbering, place, refusal};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadQuestions, list)
        .serve(AskQuestion, ask)
        .serve(KeepQuestion, keep)
        .serve(DropQuestion, remove)
}

async fn listed(
    state: &AppState,
    id: &str,
    translation: Option<&str>,
) -> Result<QuestionList, AppError> {
    let mut questions = state.place_question_list(id).await?;
    let numbering = numbering(state, translation).await?;
    for question in &mut questions {
        if let Some(answer) = &question.answer {
            question.links = text_links(&answer.text, numbering.as_deref());
        }
    }
    Ok(QuestionList {
        allowed: state.place_stories_enabled(),
        questions,
    })
}

fn no_question() -> AppError {
    AppError::not_found("Otázka neexistuje")
}

#[instrument(skip(state))]
async fn list(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadQuestions>,
) -> Result<QuestionList, AppError> {
    place(&id)?;
    listed(&state, &id, ask.translation.as_deref()).await
}

#[instrument(skip_all, fields(id = %at))]
async fn ask(
    State(state): State<AppState>,
    Call { at, ask }: Call<AskQuestion>,
) -> Result<QuestionList, AppError> {
    let place = place(&at)?;
    let question = clean_question(&ask.question).ok_or_else(|| {
        AppError::unprocessable(format!(
            "Otázka má mať {MIN_QUESTION} až {MAX_QUESTION} znakov."
        ))
    })?;
    let settings = ai_settings(&state).await?;
    state
        .ask_about_place(place, question, ask.replaces, settings)
        .await
        .map_err(refusal)?;
    listed(&state, &at, ask.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn keep(
    State(state): State<AppState>,
    Call {
        at: (id, question),
        ask,
    }: Call<KeepQuestion>,
) -> Result<QuestionList, AppError> {
    place(&id)?;
    let done = state
        .repository()
        .keep_place_question(&id, question, ask.kept)
        .await?;
    if !done {
        return Err(no_question());
    }
    listed(&state, &id, ask.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn remove(
    State(state): State<AppState>,
    Call {
        at: (id, question),
        ask,
    }: Call<DropQuestion>,
) -> Result<QuestionList, AppError> {
    place(&id)?;
    if !state
        .repository()
        .drop_place_question(&id, question)
        .await?
    {
        return Err(no_question());
    }
    listed(&state, &id, ask.translation.as_deref()).await
}
