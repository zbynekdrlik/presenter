//! The talk summaries (#1080) on `AppState`: start one (or hand back the
//! stored one of that video), list them, read one, and the job itself, which
//! runs in its own task, one at a time.

use presenter_core::bible::resolver::Versification;
use presenter_core::talk_summary::{
    bind_answer, video_id, SummaryBody, TalkSummary, TalkSummaryList,
};

use super::AppState;
use crate::ai::client::CallLimits;
use crate::ai::AiSettings;
use crate::talk_summary::captions::{self, CaptionFailure};
use crate::talk_summary::summarize::{summarize, SummaryFailure};
use crate::talk_summary::{TalkRefusal, CUT_OFF};

/// The list shows this many summaries.
const LIST_LIMIT: u64 = 50;
/// Verses fall back to this translation when the main one lacks them.
const FALLBACK_TRANSLATION: &str = "eng-kjv";

impl AppState {
    pub(crate) fn talk_summaries_enabled(&self) -> bool {
        self.bible.talk.config.enabled
    }

    pub(crate) async fn list_talk_summaries(&self) -> anyhow::Result<TalkSummaryList> {
        Ok(TalkSummaryList {
            enabled: self.talk_summaries_enabled(),
            summaries: self.repository().list_talk_summaries(LIST_LIMIT).await?,
        })
    }

    pub(crate) async fn talk_summary(&self, id: i64) -> anyhow::Result<Option<TalkSummary>> {
        self.repository().talk_summary(id).await
    }

    /// At start (never in validate mode): the summaries a restart cut off
    /// fail; a database error is logged, never a reason not to serve.
    pub async fn close_cut_off_talk_summaries(&self, mode: super::startup_mode::StartupMode) {
        if !mode.starts_integrations() {
            return;
        }
        if let Err(err) = self.fail_cut_off_talk_summaries().await {
            tracing::warn!(target: "presenter::study::talk", ?err, "cut-off talk summaries not closed");
        }
    }

    /// A restart ends every job: rows still `running` from before it fail.
    pub(crate) async fn fail_cut_off_talk_summaries(&self) -> anyhow::Result<()> {
        let count = self
            .repository()
            .fail_running_talk_summaries(CUT_OFF)
            .await?;
        if count > 0 {
            tracing::warn!(target: "presenter::study::talk", count, "talk summaries cut off by a restart");
        }
        Ok(())
    }

    /// Start a summary of `url`, or hand back the stored (or running) one of
    /// that video unless `again`. `settings` = the AI backend the job uses.
    pub(crate) async fn start_talk_summary(
        &self,
        url: &str,
        again: bool,
        created_by: Option<&str>,
        settings: AiSettings,
    ) -> anyhow::Result<TalkSummary> {
        if !self.talk_summaries_enabled() {
            return Err(TalkRefusal::Off.into());
        }
        let id = video_id(url).ok_or(TalkRefusal::NotYoutube)?;
        if !again {
            if let Some(stored) = self.repository().latest_talk_summary_of_video(&id).await? {
                tracing::info!(target: "presenter::study::talk", video = %id, summary = stored.id, "stored summary handed back");
                return Ok(stored);
            }
        }
        let made = self
            .repository()
            .create_talk_summary(url.trim(), &id, created_by)
            .await?;
        tracing::info!(target: "presenter::study::talk", video = %id, summary = made.id, again, "talk summary started");
        let state = self.clone();
        let (summary, video) = (made.id, id);
        tokio::spawn(async move { state.run_talk_summary(summary, &video, settings).await });
        Ok(made)
    }

    /// The job: one at a time; its end is always stored (ready or failed).
    async fn run_talk_summary(&self, id: i64, video: &str, settings: AiSettings) {
        let job = self.bible.talk.job.clone();
        let _turn = job.lock().await;
        let started = std::time::Instant::now();
        let outcome = self.make_talk_summary(id, video, &settings).await;
        let stored = match &outcome {
            Ok(body) => self.repository().finish_talk_summary(id, body).await,
            Err(reason) => self.repository().fail_talk_summary(id, reason).await,
        };
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match (&outcome, stored) {
            (Ok(body), Ok(())) => tracing::info!(
                target: "presenter::study::talk",
                video, summary = id, points = body.points.len(), ms, "talk summary ready"
            ),
            (Err(reason), Ok(())) => tracing::warn!(
                target: "presenter::study::talk",
                video, summary = id, reason = %reason, ms, "talk summary failed"
            ),
            (_, Err(err)) => tracing::error!(
                target: "presenter::study::talk",
                video, summary = id, error = %err, "talk summary end not stored"
            ),
        }
    }

    /// Captions → model → verses bound; `Err` = the Slovak reason to store.
    async fn make_talk_summary(
        &self,
        id: i64,
        video: &str,
        settings: &AiSettings,
    ) -> Result<SummaryBody, String> {
        let config = &self.bible.talk.config;
        let got = captions::fetch(&config.ytdlp, video, &captions::work_dir(), config.fetch_timeout)
            .await
            .map_err(|err: CaptionFailure| {
                tracing::warn!(target: "presenter::study::talk", video, error = ?err, "captions not fetched");
                err.to_string()
            })?;
        if let Err(err) = self
            .repository()
            .set_talk_summary_video(id, &got.title, got.duration_s)
            .await
        {
            tracing::warn!(target: "presenter::study::talk", summary = id, error = %err, "video title not stored");
        }
        let limits = CallLimits {
            max_tokens: config.max_tokens,
            timeout: config.model_timeout,
        };
        let answer = summarize(settings, &got.title, &got.json3, got.duration_s, limits)
            .await
            .map_err(|err: SummaryFailure| {
                tracing::warn!(target: "presenter::study::talk", video, error = ?err, "model gave no summary");
                err.to_string()
            })?;
        let structures = self.verse_structures().await.map_err(|err| {
            tracing::warn!(target: "presenter::study::talk", error = %err, "Bible structures unreadable");
            "Štruktúra Biblie sa nedala načítať.".to_string()
        })?;
        let sources: Vec<(&str, &Versification)> = structures
            .iter()
            .map(|(code, structure)| (code.as_str(), structure))
            .collect();
        Ok(bind_answer(&answer, &sources))
    }

    /// The main translation's structure, then the KJV's.
    async fn verse_structures(&self) -> anyhow::Result<Vec<(String, Versification)>> {
        let mut codes = Vec::new();
        if let Some(main) = self.get_bible_preferences().await?.main_translation {
            codes.push(self.resolve_translation(&main).await?);
        }
        if !codes.iter().any(|code| code == FALLBACK_TRANSLATION) {
            codes.push(FALLBACK_TRANSLATION.to_string());
        }
        let mut structures = Vec::new();
        for code in codes {
            let rows = self.bible_book_chapter_summaries(&code).await?;
            structures.push((code, Versification::from_chapter_summaries(&rows)));
        }
        Ok(structures)
    }

    #[cfg(test)]
    pub(crate) fn set_test_talk_summaries(&mut self, talk: crate::talk_summary::TalkSummaries) {
        self.bible.talk = std::sync::Arc::new(talk);
    }
}
