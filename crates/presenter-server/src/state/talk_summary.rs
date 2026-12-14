//! The talk summaries (#1080) on `AppState`: start one (or hand back the
//! stored one of that video), list them, read one, and the job itself, which
//! runs in its own task, one at a time.

use presenter_core::bible::resolver::Versification;
use presenter_core::talk_summary::{
    bind_answer, video_id, SummaryBody, SummaryStatus, TalkSummary, TalkSummaryList,
};

use super::AppState;
use crate::ai::client::CallLimits;
use crate::ai::AiSettings;
use crate::talk_summary::captions::{self, CaptionFailure};
use crate::talk_summary::summarize::{summarize, SummaryFailure};
use crate::talk_summary::{LiveGuard, TalkRefusal, CUT_OFF, ORPHANED};

/// The list shows this many summaries.
const LIST_LIMIT: u64 = 50;
/// Verses fall back to this translation when the main one lacks them.
const FALLBACK_TRANSLATION: &str = "eng-kjv";

impl AppState {
    pub(crate) fn talk_summaries_enabled(&self) -> bool {
        self.bible.talk.config.enabled
    }

    pub(crate) async fn list_talk_summaries(&self) -> anyhow::Result<TalkSummaryList> {
        let rows = self.repository().list_talk_summaries(LIST_LIMIT).await?;
        Ok(TalkSummaryList {
            enabled: self.talk_summaries_enabled(),
            summaries: rows.into_iter().map(|row| self.present(row)).collect(),
        })
    }

    pub(crate) async fn talk_summary(&self, id: i64) -> anyhow::Result<Option<TalkSummary>> {
        let row = self.repository().talk_summary(id).await?;
        Ok(row.map(|row| self.present(row)))
    }

    /// A `running` row no job of this server holds ended without its end
    /// being stored: it reads as failed (and may be made again), never as a
    /// page that polls forever.
    fn present(&self, mut row: TalkSummary) -> TalkSummary {
        if row.status == SummaryStatus::Running && !self.bible.talk.is_live(row.id) {
            row.status = SummaryStatus::Failed;
            row.error = Some(ORPHANED.to_string());
        }
        row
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

    /// Start a summary of `url`, or hand back the one of that video a job
    /// runs now (even with `again`: one paid run per video at a time) or the
    /// stored one unless `again`. Decided under one lock, so two taps never
    /// start two runs. `settings` = the AI backend the job uses.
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
        let talk = self.bible.talk.clone();
        let _deciding = talk.start.lock().await;
        if let Some(stored) = self.stored_of_video(&id, again).await? {
            tracing::info!(target: "presenter::study::talk", video = %id, summary = stored.id, "summary handed back");
            return Ok(stored);
        }
        let started_today = self
            .repository()
            .count_talk_summaries_since(local_midnight())
            .await?;
        if started_today >= u64::from(talk.config.daily_max) {
            tracing::warn!(target: "presenter::study::talk", video = %id, started_today, "daily cap reached");
            return Err(TalkRefusal::DailyCap(talk.config.daily_max).into());
        }
        let made = self
            .repository()
            .create_talk_summary(url.trim(), &id, created_by)
            .await?;
        tracing::info!(target: "presenter::study::talk", video = %id, summary = made.id, again, "talk summary started");
        let guard = talk.hold(made.id);
        let state = self.clone();
        let (summary, video) = (made.id, id);
        tokio::spawn(async move {
            state
                .run_talk_summary(summary, &video, settings, guard)
                .await
        });
        Ok(made)
    }

    /// The summary of `video` to hand back instead of a new run: one a job
    /// runs now, else (unless `again`) a ready one. An orphaned `running` row
    /// is stored as failed on the way.
    async fn stored_of_video(
        &self,
        video: &str,
        again: bool,
    ) -> anyhow::Result<Option<TalkSummary>> {
        let Some(stored) = self
            .repository()
            .latest_talk_summary_of_video(video)
            .await?
        else {
            return Ok(None);
        };
        match stored.status {
            SummaryStatus::Running if self.bible.talk.is_live(stored.id) => Ok(Some(stored)),
            SummaryStatus::Running => {
                self.repository()
                    .fail_talk_summary(stored.id, ORPHANED)
                    .await?;
                Ok(None)
            }
            SummaryStatus::Ready if !again => Ok(Some(stored)),
            _ => Ok(None),
        }
    }

    /// The job: one at a time; its end is always stored (ready or failed),
    /// a failed store is tried once more as a failure. The guard keeps the
    /// summary live until the job ends (a panic or an abort too).
    async fn run_talk_summary(&self, id: i64, video: &str, settings: AiSettings, _live: LiveGuard) {
        let job = self.bible.talk.job.clone();
        let _turn = job.lock().await;
        let started = std::time::Instant::now();
        let outcome = self.make_talk_summary(id, video, &settings).await;
        let mut stored = match &outcome {
            Ok(body) => self.repository().finish_talk_summary(id, body).await,
            Err(reason) => self.repository().fail_talk_summary(id, reason).await,
        };
        if stored.is_err() {
            stored = self.repository().fail_talk_summary(id, ORPHANED).await;
        }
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

/// Today's start in the server's local time (the daily cap's day).
fn local_midnight() -> chrono::DateTime<chrono::FixedOffset> {
    let now = chrono::Local::now();
    now.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|start| start.and_local_timezone(chrono::Local).earliest())
        .map_or_else(|| now.fixed_offset(), |start| start.fixed_offset())
}
