//! What a person of the Bible is known for (#1102): one structured call with
//! no web search. Whom it is about comes from our table (relatives and
//! references); no Bible text is sent.

use presenter_core::bible::people::{FatherIs, PersonRecord};
use presenter_core::bible::place_story::{
    parse_person, person_messages, person_schema, PersonBrief, PersonStory,
};

use super::article::english_references;
use super::PlaceStories;
use crate::ai::client::{call_structured, CallLimits};
use crate::ai::AiSettings;
use crate::state::study_people;

/// Why there is no text, in the words the sheet shows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PersonFailure {
    #[error("AI text o osobe zlyhal — skús znova.")]
    Model(#[source] anyhow::Error),
    #[error("AI nevrátila použiteľný text — skús znova.")]
    Answer(String),
}

/// At most this many children go into the prompt.
const MAX_CHILDREN: usize = 6;

pub(crate) fn brief(person: &PersonRecord) -> PersonBrief {
    let children = person.children.iter().take(MAX_CHILDREN);
    let father = match person.father_is {
        FatherIs::Father => "father",
        FatherIs::Forefather => "forefather",
        FatherIs::Legal => "legal father",
    };
    let relatives = (person.father.iter().map(|id| (father, id)))
        .chain(person.mother.iter().map(|id| ("mother", id)))
        .chain(person.partners.iter().map(|id| ("partner", id)))
        .chain(children.map(|id| ("child", id)))
        .filter_map(|(relation, id)| {
            let other = study_people::person(id)?;
            Some(format!("{relation}: {}", other.english))
        })
        .collect();
    PersonBrief {
        name: person.title().to_string(),
        english: person.english.clone(),
        relatives,
        references: english_references(person.verses().into_iter()),
    }
}

pub(crate) async fn make_person(
    stories: &PlaceStories,
    settings: &AiSettings,
    person: &PersonRecord,
) -> Result<PersonStory, PersonFailure> {
    let messages = person_messages(&brief(person));
    let limits = CallLimits {
        max_tokens: stories.config.max_tokens,
        timeout: stories.config.model_timeout,
    };
    let started = std::time::Instant::now();
    let response = call_structured(&messages, settings, person_schema(), limits)
        .await
        .map_err(PersonFailure::Model)?;
    let usage = response.usage.as_ref();
    tracing::info!(
        target: "presenter::study::places",
        person = %person.id,
        model = %settings.model,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        prompt_tokens = usage.and_then(|u| u.prompt_tokens),
        completion_tokens = usage.and_then(|u| u.completion_tokens),
        cost_usd = usage.and_then(|u| u.cost),
        "person text answered"
    );
    let text = response
        .choices
        .first()
        .and_then(|choice| choice.message.content.as_deref())
        .ok_or_else(|| PersonFailure::Answer("no content".into()))?;
    parse_person(text).map_err(|err| PersonFailure::Answer(err.to_string()))
}
