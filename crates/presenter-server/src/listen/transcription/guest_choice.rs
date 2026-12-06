//! The guest preacher's mic the interpreter's column follows (#1031 round
//! 2): the supervisor's owner of core [`GuestMicChoice`]. Every `show` feeds
//! it each shown mic's spoken language and whether it streams; the chosen
//! mic's session carries `guest`. One INFO line per change; a new day starts
//! from nothing.

use chrono::NaiveDate;
use presenter_core::listen::guest_mic::{GuestMicChoice, MicSample};
use presenter_core::listen::language::SpokenLanguage;
use tokio::time::Instant;

use super::ASR_TARGET;

/// One shown mic as `show` saw it.
pub(super) struct Observed {
    pub(super) mic_id: String,
    pub(super) language: Option<SpokenLanguage>,
    pub(super) streaming: bool,
}

/// The supervisor's guest-mic choice.
pub(super) struct GuestChoice {
    choice: GuestMicChoice,
    day: Option<NaiveDate>,
    started: Instant,
}

impl Default for GuestChoice {
    fn default() -> Self {
        Self {
            choice: GuestMicChoice::default(),
            day: None,
            started: Instant::now(),
        }
    }
}

impl GuestChoice {
    /// Observe the shown mics now; the mic the column follows.
    pub(super) fn observe(&mut self, today: NaiveDate, shown: &[Observed]) -> Option<String> {
        if self.day != Some(today) {
            if let Some(mic) = self.choice.chosen() {
                tracing::info!(target: ASR_TARGET, from = mic, to = "none", why = "a new day", "guest mic changed");
            }
            self.choice.reset();
            self.day = Some(today);
        }
        let samples: Vec<MicSample<'_>> = shown
            .iter()
            .map(|mic| MicSample {
                mic_id: &mic.mic_id,
                language: mic.language,
                streaming: mic.streaming,
            })
            .collect();
        let at_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if let Some(change) = self.choice.observe(at_ms, &samples) {
            tracing::info!(
                target: ASR_TARGET,
                from = change.from.as_deref().unwrap_or("none"),
                to = change.to.as_deref().unwrap_or("none"),
                "guest mic changed"
            );
        }
        self.choice.chosen().map(str::to_owned)
    }
}
