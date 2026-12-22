//! #1101: a reader's own questions about a place.
//! - `GET  /bible/study/places/{id}/questions?translation=slk-seb` = the list;
//! - `POST` on it `{question, replaces?}` asks the AI and answers at once (the page polls);
//! - `PUT  …/questions/{question}` `{kept}` puts an answer into the place's
//!   information or takes it out;
//! - `DELETE …/questions/{question}` drops one that is not part of it.
//!
//! Every one answers with the list. 404 unknown place / question, 409 this
//! site makes no stories, 422 a question too short or long, 429 the day's cap.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use presenter_core::bible::place_story::{
    clean_question, QuestionList, MAX_QUESTION, MIN_QUESTION,
};
use serde::Deserialize;
use tracing::instrument;

use super::super::super::AppError;
use super::links::text_links;
use super::story::{ai_settings, numbering, place, refusal};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/bible/study/places/{id}/questions", get(list).post(ask))
        .route(
            "/bible/study/places/{id}/questions/{question}",
            put(keep).delete(remove),
        )
}

#[derive(Debug, Default, Deserialize)]
struct Reader {
    /// The translation being read; none = KJV numbers.
    #[serde(default)]
    translation: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Asked {
    question: String,
    /// "Skúsiť znova": the failed question this one stands for.
    #[serde(default)]
    replaces: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct Kept {
    kept: bool,
}

type Questions = Result<Json<QuestionList>, AppError>;

async fn listed(state: &AppState, id: &str, reader: &Reader) -> Questions {
    let mut questions = state.place_question_list(id).await?;
    let numbering = numbering(state, reader.translation.as_deref()).await?;
    for question in &mut questions {
        if let Some(answer) = &question.answer {
            question.links = text_links(&answer.text, numbering.as_deref());
        }
    }
    Ok(Json(QuestionList {
        allowed: state.place_stories_enabled(),
        questions,
    }))
}

fn no_question() -> AppError {
    AppError::not_found("Otázka neexistuje")
}

#[instrument(skip(state))]
async fn list(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(reader): Query<Reader>,
) -> Questions {
    place(&id)?;
    listed(&state, &id, &reader).await
}

#[instrument(skip(state, asked))]
async fn ask(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(reader): Query<Reader>,
    Json(asked): Json<Asked>,
) -> Questions {
    let place = place(&id)?;
    let question = clean_question(&asked.question).ok_or_else(|| {
        AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            anyhow::anyhow!("Otázka má mať {MIN_QUESTION} až {MAX_QUESTION} znakov."),
        )
    })?;
    let settings = ai_settings(&state).await?;
    state
        .ask_about_place(place, question, asked.replaces, settings)
        .await
        .map_err(refusal)?;
    listed(&state, &id, &reader).await
}

#[instrument(skip(state))]
async fn keep(
    State(state): State<AppState>,
    Path((id, question)): Path<(String, i32)>,
    Query(reader): Query<Reader>,
    Json(kept): Json<Kept>,
) -> Questions {
    place(&id)?;
    let done = state
        .repository()
        .keep_place_question(&id, question, kept.kept)
        .await?;
    if !done {
        return Err(no_question());
    }
    listed(&state, &id, &reader).await
}

#[instrument(skip(state))]
async fn remove(
    State(state): State<AppState>,
    Path((id, question)): Path<(String, i32)>,
    Query(reader): Query<Reader>,
) -> Questions {
    place(&id)?;
    if !state
        .repository()
        .drop_place_question(&id, question)
        .await?
    {
        return Err(no_question());
    }
    listed(&state, &id, &reader).await
}
