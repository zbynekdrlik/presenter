//! A reader's own questions about a place (#1101): the stored list and the
//! answers, each one paid call with web search. Every request answers with the
//! whole list; a question asked is answered in its own time.

use std::sync::Arc;

use presenter_ai::told::Words;
use presenter_ai::{Ai, Answer};
use presenter_api::study::stories::Question;
use presenter_core::bible::place_story::{
    clean_question, parse_answer, question_messages, question_schema, PlaceQuestion,
    QuestionAnswer, QuestionList, StoryStatus, MAX_QUESTION, MIN_QUESTION,
};
use presenter_core::bible::places::PlaceRecord;
use presenter_kit::Refusal;
use presenter_persistence::PlaceQuestionRow;

use super::article::{cited_sources, references};
use super::links::text_links;
use super::{Stories, CUT_OFF, LOG_TARGET};
use crate::reader::numbering;
use crate::tables;

const WORDS: Words = Words {
    failed: "AI na otázku neodpovedala — skús znova.",
    unusable: "AI nevrátila použiteľnú odpoveď — skús znova.",
};

pub(super) fn live_key(place_id: &str, question: &str) -> String {
    format!("question:{place_id}:{question}")
}

impl Stories {
    /// The place's questions, the references of the answers as links of
    /// `translation`.
    pub async fn questions(
        &self,
        place: &str,
        translation: Option<&str>,
    ) -> anyhow::Result<QuestionList> {
        let place = tables::place(place)?;
        let rows = self.repository.place_questions(&place.id).await?;
        let numbering = numbering(&self.scripture, translation).await?;
        let mut questions: Vec<PlaceQuestion> = Vec::with_capacity(rows.len());
        for row in rows {
            let mut question = self.shown_question(row);
            if let Some(answer) = &question.answer {
                question.links = text_links(&answer.text, numbering.as_deref());
            }
            questions.push(question);
        }
        Ok(QuestionList {
            allowed: self.config.enabled,
            questions,
        })
    }

    fn shown_question(&self, row: PlaceQuestionRow) -> PlaceQuestion {
        let answer = row
            .answer
            .as_deref()
            .and_then(|json| serde_json::from_str::<QuestionAnswer>(json).ok());
        let live = self.jobs.is_live(&live_key(&row.place_id, &row.question));
        let (state, error) = if row.status == StoryStatus::Running && !live {
            (StoryStatus::Failed, Some(CUT_OFF.to_string()))
        } else {
            (row.status, row.error)
        };
        PlaceQuestion {
            id: row.id,
            question: row.question,
            state,
            answer,
            links: Vec::new(),
            kept: row.kept,
            error,
        }
    }

    /// Ask a question. The same one a job answers now is not asked twice (a
    /// double tap).
    pub async fn ask(
        self: &Arc<Self>,
        place: &str,
        ask: &Question,
    ) -> anyhow::Result<QuestionList> {
        let place = tables::place(place)?;
        let question = clean_question(&ask.question).ok_or_else(|| {
            Refusal::unfit(format!(
                "Otázka má mať {MIN_QUESTION} až {MAX_QUESTION} znakov."
            ))
        })?;
        self.start_answer(place, question, ask.replaces).await?;
        self.questions(&place.id, ask.translation.as_deref()).await
    }

    async fn start_answer(
        self: &Arc<Self>,
        place: &'static PlaceRecord,
        question: String,
        replaces: Option<i32>,
    ) -> anyhow::Result<()> {
        // Before the turn is taken: another request may ask the other hall.
        self.on()?;
        let deciding = self.jobs.decide().await;
        let key = live_key(&place.id, &question);
        if self.jobs.is_live(&key) {
            return Ok(());
        }
        let ai = self.paid_ai().await?;
        let job = deciding.hold(key);
        let row = self
            .repository
            .begin_place_question(&place.id, &question, replaces)
            .await?;
        tracing::info!(target: LOG_TARGET, place = %place.id, id = row.id, "place question asked");
        let me = Arc::clone(self);
        job.run(async move { me.answer(place, row.id, &question, ai).await });
        Ok(())
    }

    pub async fn keep_question(
        &self,
        place: &str,
        question: i32,
        kept: bool,
        translation: Option<&str>,
    ) -> anyhow::Result<QuestionList> {
        let place = &tables::place(place)?.id;
        let store = &self.repository;
        let done = store.keep_place_question(place, question, kept).await?;
        self.changed(done, place, translation).await
    }

    pub async fn drop_question(
        &self,
        place: &str,
        question: i32,
        translation: Option<&str>,
    ) -> anyhow::Result<QuestionList> {
        let place = &tables::place(place)?.id;
        let done = self.repository.drop_place_question(place, question).await?;
        self.changed(done, place, translation).await
    }

    async fn changed(
        &self,
        done: bool,
        place: &str,
        translation: Option<&str>,
    ) -> anyhow::Result<QuestionList> {
        if !done {
            return Err(Refusal::not_there("Otázka neexistuje").into());
        }
        self.questions(place, translation).await
    }

    /// The job.
    async fn answer(&self, place: &PlaceRecord, id: i32, question: &str, ai: Ai) {
        let answer = make_answer(self, &ai, place, question).await;
        let outcome = (answer.map_err(str::to_string))
            .and_then(|answer| serde_json::to_string(&answer).map_err(|err| err.to_string()));
        let end = outcome.as_deref().map_err(String::as_str);
        tracing::info!(target: LOG_TARGET, place = %place.id, id, answered = end.is_ok(), "place question ended");
        let store = &self.repository;
        if let Err(err) = store.end_place_question(id, end, ai.model()).await {
            tracing::error!(target: LOG_TARGET, id, ?err, "place question's end not stored");
        }
    }
}

async fn make_answer(
    stories: &Stories,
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
    ai.ask(asked, read).await.map_err(|err| WORDS.told(&err))
}
