//! The summaries of recorded talks (#1080): a YouTube link, its English captions
//! (a pinned standalone yt-dlp the deploy installs) or the audio's transcript,
//! ONE structured call to the AI, then points, verses and meaning in Slovak,
//! stored and read on the study page.
//!
//! A summary runs in its OWN task, one at a time: a two-hour talk takes
//! longer than the Cloudflare tunnel holds a request (100 s), so the start
//! answers with the row in `running` and the page reads it again.
//!
//! Settings:
//! - `PRESENTER_TALK_SUMMARY`: `on` = this site runs summaries (paid AI); any
//!   other value or unset = off (PP until the owner allows paid AI there).
//! - `PRESENTER_TALK_YTDLP`: the yt-dlp binary (default `yt-dlp` next to the
//!   server's binary, as the deploy installs it; tests a fake script).
//! - the audio path of a video without captions: `speech.rs` (the Soniox key
//!   of `listen.env`, `PRESENTER_TALK_STT_MODEL`, `PRESENTER_TALK_STT_URL`).

mod captions;
mod source;
mod speech;
mod summarize;
#[cfg(any(test, feature = "test-helpers"))]
pub(crate) mod test_support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use presenter_ai::{Ai, AiInUse, Limits};
use presenter_core::bible::resolver::Versification;
use presenter_core::missing;
use presenter_core::talk_summary::{
    bind_answer, video_id, SummaryBody, SummaryStatus, TalkSummary, TalkSummaryList,
};
use presenter_kit::{Env, Refusal, Why};
use presenter_persistence::Repository;
use presenter_scripture::{Scripture, KJV};

pub use self::speech::SpeechConfig;

use self::source::talk_text;
use self::summarize::summarize;
use crate::jobs::{local_midnight, JobBoard, Watch};
use crate::Given;

const LOG_TARGET: &str = "presenter::study::talk";
/// The list shows this many summaries.
const LIST_LIMIT: u64 = 50;
/// At most this many summaries are started per local day (paid AI), unless
/// `PRESENTER_TALK_DAILY_MAX` says otherwise.
const DEFAULT_DAILY_MAX: u32 = 20;
/// A summary a restart cut off.
const CUT_OFF: &str = "Zhrnutie prerušil reštart servera — skús znova.";
/// A `running` row no job of this server holds (its end could not be stored).
const ORPHANED: &str = "Zhrnutie sa nedokončilo — skús znova.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalksConfig {
    pub enabled: bool,
    pub ytdlp: PathBuf,
    /// How long yt-dlp may take for the captions.
    pub fetch_timeout: Duration,
    /// How long the model may take for the summary.
    pub model_timeout: Duration,
    /// The model's reply cap.
    pub max_tokens: u32,
    /// Summaries started per local day at most (each is a paid call).
    pub daily_max: u32,
    /// How long yt-dlp may take for the audio of a video without captions.
    pub audio_timeout: Duration,
    /// Speech-to-text of a video without captions (no key = none).
    pub speech: SpeechConfig,
}

impl TalksConfig {
    pub(crate) fn read(env: &Env, given: &Given) -> Self {
        let config = Self {
            enabled: env.text("PRESENTER_TALK_SUMMARY").as_deref() == Some("on"),
            ytdlp: env
                .path("PRESENTER_TALK_YTDLP")
                .unwrap_or_else(default_ytdlp),
            fetch_timeout: Duration::from_secs(180),
            model_timeout: Duration::from_secs(300),
            max_tokens: 32_000,
            daily_max: env
                .parsed("PRESENTER_TALK_DAILY_MAX")
                .unwrap_or(DEFAULT_DAILY_MAX),
            audio_timeout: Duration::from_secs(300),
            speech: SpeechConfig::read(env, given),
        };
        tracing::info!(
            target: LOG_TARGET,
            enabled = config.enabled,
            ytdlp = %config.ytdlp.display(),
            daily_max = config.daily_max,
            audio_path = config.speech.account.is_some(),
            stt_model = %config.speech.model,
            stt_url = %config.speech.api_url,
            "talk summaries configured"
        );
        config
    }
}

/// `yt-dlp` next to the running binary (the deploy puts it there), else the
/// bare name (PATH).
fn default_ytdlp() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("yt-dlp")))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("yt-dlp"))
}

pub struct Talks {
    config: TalksConfig,
    repository: Repository,
    scripture: Scripture,
    ai: Arc<dyn AiInUse>,
    /// One at a time, a second waits and shows as running. The key is the video.
    jobs: JobBoard,
}

/// A `running` row no job of this server holds ended without its end being
/// stored: it reads as failed (and may be made again), never as a page that
/// polls forever.
fn present(mut row: TalkSummary, watch: &Watch<'_>) -> TalkSummary {
    if row.status == SummaryStatus::Running && !watch.has_job(&row.video_id) {
        row.status = SummaryStatus::Failed;
        row.error = Some(ORPHANED.to_string());
    }
    row
}

impl Talks {
    pub(crate) fn new(
        config: TalksConfig,
        repository: Repository,
        scripture: Scripture,
        ai: Arc<dyn AiInUse>,
    ) -> Self {
        Self {
            config,
            repository,
            scripture,
            ai,
            jobs: JobBoard::new(1),
        }
    }

    /// The newest ones, without their texts.
    pub async fn list(&self) -> anyhow::Result<TalkSummaryList> {
        let watch = self.jobs.watch();
        let rows = self.repository.list_talk_summaries(LIST_LIMIT).await?;
        Ok(TalkSummaryList {
            enabled: self.config.enabled,
            summaries: rows.into_iter().map(|row| present(row, &watch)).collect(),
        })
    }

    pub async fn read(&self, id: i64) -> anyhow::Result<TalkSummary> {
        let watch = self.jobs.watch();
        let row = self.repository.talk_summary(id).await?;
        let row = row.ok_or_else(|| Refusal::not_there(missing::SUMMARY))?;
        Ok(present(row, &watch))
    }

    /// At start: what a restart cut off has failed.
    pub(crate) async fn close_cut_off(&self) {
        match self.repository.fail_running_talk_summaries(CUT_OFF).await {
            Ok(0) => {}
            Ok(count) => {
                tracing::warn!(target: LOG_TARGET, count, "talk summaries cut off by a restart");
            }
            Err(err) => {
                tracing::warn!(target: LOG_TARGET, ?err, "cut-off talk summaries not closed");
            }
        }
    }

    /// Start a summary of `url`, or hand back the one of that video a job
    /// runs now (even with `again`: one paid run per video at a time) or the
    /// stored one unless `again`. Decided under one lock, so two taps never
    /// start two runs.
    pub async fn start(
        self: &Arc<Self>,
        url: &str,
        again: bool,
        created_by: Option<&str>,
    ) -> anyhow::Result<TalkSummary> {
        if !self.config.enabled {
            let words = "Zhrnutie videa tu nie je zapnuté (platená AI, zapína ju len správca).";
            return Err(Refusal::new(Why::Off, words).into());
        }
        let id = video_id(url)
            .ok_or_else(|| Refusal::unfit("Toto nie je odkaz na video na YouTube."))?;
        let ai = self.ai.now().await?;
        let deciding = self.jobs.decide().await;
        if let Some(stored) = self.stored_of_video(&id, again).await? {
            tracing::info!(target: LOG_TARGET, video = %id, summary = stored.id, "summary handed back");
            return Ok(stored);
        }
        let daily_max = self.config.daily_max;
        let today = self.repository.count_talk_summaries_since(local_midnight());
        let started_today = today.await?;
        if started_today >= u64::from(daily_max) {
            tracing::warn!(target: LOG_TARGET, video = %id, started_today, "daily cap reached");
            let words = format!(
                "Dnes už bolo urobených {daily_max} zhrnutí (denný limit platenej AI) — skús zajtra."
            );
            return Err(Refusal::new(Why::Spent, words).into());
        }
        let job = deciding.hold(&id);
        let made = self
            .repository
            .create_talk_summary(url.trim(), &id, created_by)
            .await?;
        tracing::info!(target: LOG_TARGET, video = %id, summary = made.id, again, "talk summary started");
        let me = Arc::clone(self);
        let summary = made.id;
        job.run(async move { me.write(summary, &id, ai).await });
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
        let store = &self.repository;
        let watch = self.jobs.watch();
        let Some(stored) = store.latest_talk_summary_of_video(video).await? else {
            return Ok(None);
        };
        match stored.status {
            SummaryStatus::Running if watch.has_job(video) => Ok(Some(stored)),
            SummaryStatus::Running => {
                store.fail_talk_summary(stored.id, ORPHANED).await?;
                Ok(None)
            }
            SummaryStatus::Ready if !again => Ok(Some(stored)),
            _ => Ok(None),
        }
    }

    /// The job. Its end is always stored (ready or failed), a failed store is
    /// tried once more as a failure.
    async fn write(&self, id: i64, video: &str, ai: Ai) {
        let started = Instant::now();
        let outcome = self.make(id, video, &ai).await;
        let mut stored = match &outcome {
            Ok(body) => self.repository.finish_talk_summary(id, body).await,
            Err(reason) => self.repository.fail_talk_summary(id, reason).await,
        };
        if stored.is_err() {
            stored = self.repository.fail_talk_summary(id, ORPHANED).await;
        }
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match (&outcome, stored) {
            (Ok(body), Ok(())) => tracing::info!(
                target: LOG_TARGET,
                video, summary = id, points = body.points.len(), ms, "talk summary ready"
            ),
            (Err(reason), Ok(())) => tracing::warn!(
                target: LOG_TARGET,
                video, summary = id, reason = %reason, ms, "talk summary failed"
            ),
            (_, Err(err)) => tracing::error!(
                target: LOG_TARGET,
                video, summary = id, error = %err, "talk summary end not stored"
            ),
        }
    }

    /// The talk's words, the model, the verses bound; `Err` = the Slovak
    /// reason to store.
    async fn make(&self, id: i64, video: &str, ai: &Ai) -> Result<SummaryBody, String> {
        let config = &self.config;
        let text = talk_text(config, video, &captions::work_dir()).await?;
        let titled = self
            .repository
            .set_talk_summary_video(id, &text.title, text.duration_s);
        if let Err(err) = titled.await {
            tracing::warn!(target: LOG_TARGET, summary = id, error = %err, "video title not stored");
        }
        let limits = Limits {
            max_tokens: config.max_tokens,
            timeout: config.model_timeout,
        };
        let answer = summarize(ai, &text.title, &text.lines, text.duration_s, limits).await?;
        let structures = self.verse_structures().await.map_err(|err| {
            tracing::warn!(target: LOG_TARGET, error = %err, "Bible structures unreadable");
            "Štruktúra Biblie sa nedala načítať.".to_string()
        })?;
        let sources: Vec<(&str, &Versification)> = structures
            .iter()
            .map(|(code, structure)| (code.as_str(), structure))
            .collect();
        let mut body = bind_answer(&answer, &sources);
        body.source = text.source;
        Ok(body)
    }

    /// The main translation's structure, then the KJV's.
    async fn verse_structures(&self) -> anyhow::Result<Vec<(String, Versification)>> {
        let mut codes = Vec::new();
        if let Some(main) = self.scripture.preferences().await?.main_translation {
            codes.push(self.scripture.translation(&main).await?.code);
        }
        // For the verses the main one lacks.
        if !codes.iter().any(|code| code == KJV) {
            codes.push(KJV.to_string());
        }
        let mut structures = Vec::new();
        for code in codes {
            let structure = self.scripture.versification(&code).await?;
            structures.push((code, structure));
        }
        Ok(structures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(variables: &[(&str, &str)]) -> TalksConfig {
        TalksConfig::read(&Env::of(variables), &Given::default())
    }

    #[test]
    fn only_on_turns_it_on() {
        let enabled = |value| config(&[("PRESENTER_TALK_SUMMARY", value)]).enabled;
        assert!(enabled("on"));
        assert!(enabled(" on "));
        for value in ["", "off", "1", "ON!"] {
            assert!(!enabled(value), "{value:?}");
        }
        assert!(!config(&[]).enabled);
    }

    #[test]
    fn the_binary_is_the_setting_or_a_default() {
        let set = config(&[("PRESENTER_TALK_YTDLP", "/opt/x/yt-dlp")]);
        assert_eq!(set.ytdlp, PathBuf::from("/opt/x/yt-dlp"));
        let unset = config(&[("PRESENTER_TALK_YTDLP", "  ")]);
        assert!(unset.ytdlp.ends_with("yt-dlp"));
    }

    #[test]
    fn the_daily_cap_is_the_setting_or_the_default() {
        let cap = |value| config(&[("PRESENTER_TALK_DAILY_MAX", value)]).daily_max;
        assert_eq!(config(&[]).daily_max, DEFAULT_DAILY_MAX);
        assert_eq!(cap(" 3 "), 3);
        assert_eq!(cap("x"), DEFAULT_DAILY_MAX);
    }
}
