//! The readers' questions about a place (#1101) on `AppState`: the stored
//! list, a start (one paid job per question, under the place stories' lock,
//! daily cap and job limit) and the job itself.

use presenter_core::bible::place_story::{PlaceQuestion, QuestionAnswer, StoryStatus};
use presenter_core::bible::places::PlaceRecord;
use presenter_persistence::PlaceQuestionRow;

use super::AppState;
use crate::ai::AiSettings;
use crate::place_story::question::make_answer;
use crate::place_story::{StoryRefusal, CUT_OFF};

fn live_key(place_id: &str, question: &str) -> String {
    format!("question:{place_id}:{question}")
}

impl AppState {
    /// The place's questions as the sheet reads them, without links.
    pub(crate) async fn place_question_list(
        &self,
        place_id: &str,
    ) -> anyhow::Result<Vec<PlaceQuestion>> {
        let rows = self.repository().place_questions(place_id).await?;
        Ok(rows
            .into_iter()
            .map(|row| self.present_question(row))
            .collect())
    }

    fn present_question(&self, row: PlaceQuestionRow) -> PlaceQuestion {
        let answer = row
            .answer
            .as_deref()
            .and_then(|json| serde_json::from_str::<QuestionAnswer>(json).ok());
        let live = live_key(&row.place_id, &row.question);
        let live = self.bible.stories.jobs.is_live(&live);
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

    /// Ask `question` (already cleaned). The same question a job answers now
    /// is not asked twice (a double tap).
    pub(crate) async fn ask_about_place(
        &self,
        place: &'static PlaceRecord,
        question: String,
        replaces: Option<i32>,
        settings: Option<AiSettings>,
    ) -> anyhow::Result<()> {
        let stories = self.bible.stories.clone();
        let settings = match settings {
            Some(settings) if self.place_stories_enabled() => settings,
            _ => return Err(StoryRefusal::Off.into()),
        };
        let deciding = stories.jobs.decide().await;
        let key = live_key(&place.id, &question);
        if stories.jobs.is_live(&key) {
            return Ok(());
        }
        self.within_daily_cap().await?;
        let job = deciding.hold(key);
        let row = self
            .repository()
            .begin_place_question(&place.id, &question, replaces)
            .await?;
        tracing::info!(target: "presenter::study::places", place = %place.id, id = row.id, "place question asked");
        let state = self.clone();
        job.run(async move {
            state
                .answer_place_question(place, row.id, question, settings)
                .await;
        });
        Ok(())
    }

    async fn answer_place_question(
        &self,
        place: &'static PlaceRecord,
        id: i32,
        question: String,
        settings: AiSettings,
    ) {
        let answer = make_answer(&self.bible.stories, &settings, place, &question)
            .await
            .inspect_err(|err| {
                tracing::warn!(target: "presenter::study::places", place = %place.id, id, ?err, "place question failed");
            });
        let outcome = self
            .ai_told(answer)
            .and_then(|answer| serde_json::to_string(&answer).map_err(|err| err.to_string()));
        let end = outcome.as_deref().map_err(String::as_str);
        if let Err(err) = self
            .repository()
            .end_place_question(id, end, &settings.model)
            .await
        {
            tracing::error!(target: "presenter::study::places", id, ?err, "place question's end not stored");
        }
    }
}
