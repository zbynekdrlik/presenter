//! The guest preacher's mic the interpreter's column follows (#1031 round
//! 2): the supervisor's owner of core [`GuestMicChoice`]. Every `show` feeds
//! it each shown mic's spoken language and whether it streams; the chosen
//! mic's session carries `guest`. One INFO line per change; a new day starts
//! from nothing.

use chrono::NaiveDate;
use presenter_core::listen::guest_mic::{GuestMicChoice, MicSample};
use presenter_core::listen::language::SpokenLanguage;
use presenter_core::listen::transcription::TranscriptionState;
use tokio::time::Instant;

use super::{Transcription, ASR_TARGET};

/// One shown mic as `show` saw it.
struct Observed {
    mic_id: String,
    language: Option<SpokenLanguage>,
    streaming: bool,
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
    fn observe(&mut self, today: NaiveDate, shown: &[Observed]) -> Option<String> {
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

/// Feed the shown mics to the guest-mic choice and mark the chosen one
/// (#1031 round 2): only a streaming mic's time is judged. The chosen mic.
pub(super) fn mark_guest(
    transcription: &Transcription,
    guest: &mut GuestChoice,
    today: NaiveDate,
) -> Option<String> {
    let observed: Vec<Observed> = transcription.with_view(|view| {
        view.sessions
            .iter()
            .map(|s| Observed {
                mic_id: s.mic_id.clone(),
                language: s.spoken_language,
                streaming: s.state == TranscriptionState::Streaming,
            })
            .collect()
    });
    let chosen = guest.observe(today, &observed);
    transcription.with_view(|view| {
        for session in &mut view.sessions {
            session.guest = chosen.as_deref() == Some(session.mic_id.as_str());
        }
    });
    chosen
}
