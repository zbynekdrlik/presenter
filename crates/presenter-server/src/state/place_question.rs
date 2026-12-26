//! The readers' questions about a place (#1101) on `AppState`: the stored
//! list, a start (one paid job per question, under the place stories' lock,
//! daily cap and job limit) and the job itself.

use presenter_core::bible::place_story::{PlaceQuestion, QuestionAnswer, StoryStatus};
use presenter_core::bible::places::PlaceRecord;
use presenter_persistence::PlaceQuestionRow;

use super::AppState;
use crate::ai::AiSettings;
use crate::place_story::question::make_answer;
use crate::place_story::{LiveGuard, StoryRefusal, CUT_OFF};

/// A row is stored a moment before its job holds it as live.
const STARTING: chrono::Duration = chrono::Duration::seconds(10);

fn live_key(id: i32) -> String {
    format!("question:{id}")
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
        let cut_off = row.status == StoryStatus::Running
            && !self.bible.stories.is_live(&live_key(row.id))
            && chrono::Utc::now().signed_duration_since(row.asked_at) > STARTING;
        let (state, error) = if cut_off {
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
        let _deciding = stories.start.lock().await;
        let running = self
            .place_question_list(&place.id)
            .await?
            .iter()
            .any(|asked| asked.state == StoryStatus::Running && asked.question == question);
        if running {
            return Ok(());
        }
        self.within_daily_cap().await?;
        let row = self
            .repository()
            .begin_place_question(&place.id, &question, replaces)
            .await?;
        let guard = stories.hold(&live_key(row.id));
        tracing::info!(target: "presenter::study::places", place = %place.id, id = row.id, "place question asked");
        let state = self.clone();
        tokio::spawn(async move {
            state
                .answer_place_question(place, row.id, question, settings, guard)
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
        _live: LiveGuard,
    ) {
        let stories = self.bible.stories.clone();
        let Ok(_turn) = stories.jobs.clone().acquire_owned().await else {
            return;
        };
        let answer = make_answer(&stories, &settings, place, &question)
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
