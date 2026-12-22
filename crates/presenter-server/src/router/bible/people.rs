//! #1102: a person of the Bible for the study reader's sheet.
//! - `GET /bible/study/people/{id}?translation=` = who it is, the years, the
//!   family tree and the verses, numbered as that translation does;
//! - `GET` / `POST /bible/study/people/{id}/story?translation=` = the short AI
//!   text on what the person is known for (the place stories' storage, daily
//!   cap and errors, #1089; `?update=1` remakes it).
//!
//! The marks themselves ride on `/bible/study/chapter`.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use presenter_core::bible::people::{Family, PersonRecord, PersonYears, Sex};
use presenter_core::bible::place_story::StoryKey;
use presenter_core::bible::places::PlaceVerse;
use presenter_core::bible::text_refs::ArticleLinks;
use serde::{Deserialize, Serialize};
use tracing::{debug, instrument};

use super::super::AppError;
use super::places::links::text_links;
use super::places::story::{ai_settings, numbering, refusal};
use crate::state::place_story::{StoryRequest, StoryView};
use crate::state::study_people::{self, people_index};
use crate::state::AppState;

/// What the sheet credits.
const SOURCE: &str = "STEPBible.org (CC BY 4.0)";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/bible/study/people/{id}", get(person))
        .route(
            "/bible/study/people/{id}/story",
            get(story).post(start_story),
        )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PersonDetailDto {
    id: String,
    name: String,
    english: String,
    sex: Sex,
    other_names: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tribe: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    years: Option<PersonYears>,
    family: Family,
    verses: Vec<PlaceVerse>,
    source: &'static str,
}

impl PersonDetailDto {
    fn new(person: &PersonRecord) -> Self {
        let index = people_index();
        Self {
            id: person.id.clone(),
            name: person.title().to_string(),
            english: person.english.clone(),
            sex: person.sex,
            other_names: person.other_names(),
            role: person.role.clone(),
            tribe: person.tribe.clone(),
            years: index.years(person),
            family: index.family(person),
            verses: person.verses(),
            source: SOURCE,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct PersonQuery {
    /// The translation being read; none = the dataset's (KJV) numbers.
    #[serde(default)]
    translation: Option<String>,
    #[serde(default)]
    update: Option<String>,
}

fn known(id: &str) -> Result<&'static PersonRecord, AppError> {
    study_people::person(id).ok_or_else(|| {
        debug!(id, "no such study person");
        AppError::not_found("Osoba neexistuje")
    })
}

#[instrument(skip(state))]
async fn person(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<PersonQuery>,
) -> Result<Json<PersonDetailDto>, AppError> {
    let mut detail = PersonDetailDto::new(known(&id)?);
    if let Some(numbering) = numbering(&state, query.translation.as_deref()).await? {
        detail.verses = detail
            .verses
            .into_iter()
            .map(|verse| numbering.renumber(verse))
            .collect();
    }
    Ok(Json(detail))
}

/// The stored text and its Bible references as links: one "section".
#[derive(Debug, Serialize)]
struct PersonStoryView {
    #[serde(flatten)]
    story: StoryView,
    links: ArticleLinks,
}

async fn with_links(
    state: &AppState,
    story: StoryView,
    translation: Option<&str>,
) -> Result<Json<PersonStoryView>, AppError> {
    let mut links = ArticleLinks::default();
    if let Some(text) = story.body.as_ref().and_then(|body| body["text"].as_str()) {
        let numbering = numbering(state, translation).await?;
        links.sections = vec![text_links(text, numbering.as_deref())];
    }
    Ok(Json(PersonStoryView { story, links }))
}

#[instrument(skip(state))]
async fn story(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<PersonQuery>,
) -> Result<Json<PersonStoryView>, AppError> {
    known(&id)?;
    let key = StoryKey::Person { person_id: id };
    let story = state.place_story_view(&key).await?;
    with_links(&state, story, query.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn start_story(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<PersonQuery>,
) -> Result<Json<PersonStoryView>, AppError> {
    let person = known(&id)?;
    if person.verses().is_empty() {
        // Known by a relative only ("the wife of Lot"): nothing to write from.
        return Err(AppError::not_found("O tejto osobe nie je čo napísať"));
    }
    let settings = ai_settings(&state).await?;
    let update = matches!(query.update.as_deref(), Some("1" | "true"));
    let story = state
        .start_place_story(StoryRequest::Person { person }, update, settings)
        .await
        .map_err(refusal)?;
    with_links(&state, story, query.translation.as_deref()).await
}

#[cfg(test)]
mod tests;
