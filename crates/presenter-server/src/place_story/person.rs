//! What a person of the Bible is known for (#1102): one structured call with
//! no web search. Whom it is about comes from our table (relatives and
//! references); no Bible text is sent.

use presenter_ai::{Ai, Answer};
use presenter_core::bible::people::{FatherIs, PersonRecord};
use presenter_core::bible::place_story::{
    parse_person, person_messages, person_schema, PersonBrief, PersonStory,
};

use super::article::english_references;
use super::PlaceStories;
use crate::ai::question::{ask, Words};
use crate::state::study_people;

const WORDS: Words = Words {
    failed: "AI text o osobe zlyhal — skús znova.",
    unusable: "AI nevrátila použiteľný text — skús znova.",
};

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
    ai: &Ai,
    person: &PersonRecord,
) -> Result<PersonStory, &'static str> {
    let messages = person_messages(&brief(person));
    let question = stories.config.question(&messages, person_schema());
    let read = |answer: Answer| parse_person(&answer.text);
    ask(ai, question, read)
        .await
        .map_err(|none| none.told(&WORDS))
}
