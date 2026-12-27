//! The answer to a reader's question about a place (#1101): one call with web
//! search and the strict answer schema, like the article's (`article.rs`).

use presenter_ai::{Ai, Answer};
use presenter_core::bible::place_story::{
    parse_answer, question_messages, question_schema, QuestionAnswer,
};
use presenter_core::bible::places::PlaceRecord;

use super::article::{cited_sources, references};
use super::PlaceStories;
use crate::ai::question::{ask, Words};

const WORDS: Words = Words {
    failed: "AI na otázku neodpovedala — skús znova.",
    unusable: "AI nevrátila použiteľnú odpoveď — skús znova.",
};

pub(crate) async fn make_answer(
    stories: &PlaceStories,
    ai: &Ai,
    place: &PlaceRecord,
    question: &str,
) -> Result<QuestionAnswer, &'static str> {
    let messages = question_messages(
        &place.name,
        &place.english,
        place.today.as_deref(),
        &references(place),
        question,
    );
    let asked = stories.config.web_question(&messages, question_schema());
    let read = |answer: Answer| parse_answer(&answer.text, question, cited_sources(answer.cited));
    ask(ai, asked, read).await.map_err(|none| none.told(&WORDS))
}
