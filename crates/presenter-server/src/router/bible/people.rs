//! #1102: a person of the Bible for the study reader's sheet, and the short AI
//! text on what the person is known for (the place stories' storage, daily cap
//! and errors, #1089). The marks in the text come with the chapter.

use axum::extract::State;
use axum::Router;
use presenter_api::study::sheets::{Person, ReadPerson};
use presenter_api::study::stories::{ReadPersonStory, StartPersonStory, Story};
use presenter_core::bible::people::PersonRecord;
use presenter_core::bible::place_story::{PersonStory, StoryKey};
use presenter_core::bible::text_refs::ArticleLinks;
use tracing::{debug, instrument};

use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::places::links::text_links;
use super::places::story::{ai_settings, numbering, refusal};
use crate::state::place_story::StoryRequest;
use crate::state::study_people::{self, people_index};
use crate::state::AppState;

/// What the sheet credits.
const SOURCE: &str = "STEPBible.org (CC BY 4.0)";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPerson, person)
        .serve(ReadPersonStory, story)
        .serve(StartPersonStory, start_story)
}

fn sheet(person: &PersonRecord) -> Person {
    let index = people_index();
    Person {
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
        source: SOURCE.to_string(),
    }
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
    Call { at: id, ask }: Call<ReadPerson>,
) -> Result<Person, AppError> {
    let mut sheet = sheet(known(&id)?);
    if let Some(numbering) = numbering(&state, ask.translation.as_deref()).await? {
        sheet.verses = numbering.renumber_all(sheet.verses);
    }
    Ok(sheet)
}

/// The stored text with its Bible references as links: one "section".
async fn with_links(
    state: &AppState,
    mut story: Story<PersonStory>,
    translation: Option<&str>,
) -> Result<Story<PersonStory>, AppError> {
    let mut links = ArticleLinks::default();
    if let Some(body) = &story.body {
        let numbering = numbering(state, translation).await?;
        links.sections = vec![text_links(&body.text, numbering.as_deref())];
    }
    story.links = Some(links);
    Ok(story)
}

#[instrument(skip(state))]
async fn story(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPersonStory>,
) -> Result<Story<PersonStory>, AppError> {
    known(&id)?;
    let key = StoryKey::Person { person_id: id };
    let story = state.place_story_view(&key).await?;
    with_links(&state, story, ask.translation.as_deref()).await
}

#[instrument(skip(state))]
async fn start_story(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<StartPersonStory>,
) -> Result<Story<PersonStory>, AppError> {
    let person = known(&id)?;
    if person.verses().is_empty() {
        // Known by a relative only ("the wife of Lot"): nothing to write from.
        return Err(AppError::not_found("O tejto osobe nie je čo napísať"));
    }
    let settings = ai_settings(&state).await?;
    let story = state
        .start_place_story(StoryRequest::Person { person }, ask.update, settings)
        .await
        .map_err(refusal)?;
    with_links(&state, story, ask.translation.as_deref()).await
}

#[cfg(test)]
mod tests;
