//! The guest preacher's mic for the interpreter's column (#1031 round 2).
//!
//! Every handheld is transcribed (#852 T1) and each has a spoken language
//! (#852 T2, [`crate::listen::language`]). That language alone cannot decide
//! the column: the interpreter's handheld hears the guest at the same level,
//! so on 2.12.2026 its language flipped 1135 times in 102 min, foreign 44 %
//! of the time (comment 7457953197). The column therefore follows ONE mic,
//! chosen here: a mic that has been foreign for the large majority of a long
//! window and has stopped changing language.
//!
//! [`GuestMicChoice::observe`] is fed every shown mic's language and whether
//! it is streaming (connected and voiced), with a monotonic time in ms. The
//! time since the previous observation is credited to what each mic was then,
//! and only STREAMING time counts: a silent handheld keeps its last speaker's
//! language (possibly yesterday's), which must never make it the guest.
//!
//! - **Qualify** (over the last [`WINDOW_MS`]): streaming ≥
//!   [`MIN_OBSERVED_MS`], foreign ≥ [`QUALIFY_FOREIGN`] of it, at most
//!   [`QUALIFY_CHANGES`] language changes, none in the last
//!   [`SETTLED_MS`], and foreign now. Among several, the most foreign wins,
//!   then the first in the given order.
//! - **Stay**: the chosen mic stays while it is shown and either streamed
//!   less than [`MIN_STAY_OBSERVED_MS`] in the window (a pause in the sermon:
//!   a few words after it decide nothing) or is foreign ≥ [`STAY_FOREIGN`]
//!   with at most [`STAY_CHANGES`] changes. A chosen mic in such a pause
//!   gives way to a mic that qualifies.
//!
//! Pure: no clock, no I/O; the transcription supervisor owns one, resets it
//! at a new day and logs the [`GuestMicChange`]s.

use std::collections::{BTreeMap, VecDeque};

use crate::listen::language::SpokenLanguage;

/// How far back a mic's language is judged (minutes: sticky by design).
pub const WINDOW_MS: u64 = 180_000;
/// Streaming time a mic needs in the window before it can be chosen.
pub const MIN_OBSERVED_MS: u64 = 60_000;
/// No language change for this long before a mic can be chosen.
pub const SETTLED_MS: u64 = 60_000;
/// Share of the streaming time a mic must be foreign to be chosen.
pub const QUALIFY_FOREIGN: f64 = 0.85;
/// Language changes in the window a mic may have and still be chosen.
pub const QUALIFY_CHANGES: usize = 2;
/// Streaming time in the window below which the chosen mic is judged to be
/// pausing, never let go for what it said.
pub const MIN_STAY_OBSERVED_MS: u64 = 30_000;
/// Share of the streaming time the chosen mic must stay foreign.
pub const STAY_FOREIGN: f64 = 0.5;
/// Language changes in the window the chosen mic may have and stay.
pub const STAY_CHANGES: usize = 6;
/// The longest stretch one observation is credited with (a stalled caller
/// must not credit a whole gap to one moment).
pub const MAX_STEP_MS: u64 = 5_000;

/// One shown mic at one observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicSample<'a> {
    pub mic_id: &'a str,
    /// Its spoken language (`None`: not known yet).
    pub language: Option<SpokenLanguage>,
    /// Connected and voiced now (`streaming`): only this time is judged.
    pub streaming: bool,
}

/// The chosen mic changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestMicChange {
    pub from: Option<String>,
    pub to: Option<String>,
}

/// One stretch of streaming time.
#[derive(Debug, Clone, Copy)]
struct Stretch {
    end_ms: u64,
    len_ms: u64,
    foreign: bool,
}

/// What was observed of one mic.
#[derive(Debug, Clone, Default)]
struct MicHistory {
    /// The previous observation: credited with the time until the next one.
    last: Option<(Option<SpokenLanguage>, bool)>,
    stretches: VecDeque<Stretch>,
    /// When its known language changed (`Some(a)` → `Some(b)`).
    changes: VecDeque<u64>,
}

/// A mic's judgement over the window.
#[derive(Debug, Clone, Copy)]
struct Judgement {
    observed_ms: u64,
    foreign_ms: u64,
    changes: usize,
    last_change_ms: Option<u64>,
}

impl Judgement {
    fn foreign_share(self) -> f64 {
        if self.observed_ms == 0 {
            return 0.0;
        }
        self.foreign_ms as f64 / self.observed_ms as f64
    }
}

/// The sticky choice of the guest preacher's mic.
#[derive(Debug, Clone, Default)]
pub struct GuestMicChoice {
    last_ms: Option<u64>,
    mics: BTreeMap<String, MicHistory>,
    chosen: Option<String>,
}

impl GuestMicChoice {
    /// The mic the column follows now.
    pub fn chosen(&self) -> Option<&str> {
        self.chosen.as_deref()
    }

    /// Forget everything (a new day).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Observe every shown mic at `at_ms` (monotonic); `Some` when the chosen
    /// mic changed.
    pub fn observe(&mut self, at_ms: u64, mics: &[MicSample<'_>]) -> Option<GuestMicChange> {
        let step = self
            .last_ms
            .map_or(0, |last| at_ms.saturating_sub(last).min(MAX_STEP_MS));
        self.last_ms = Some(self.last_ms.map_or(at_ms, |last| last.max(at_ms)));
        let at_ms = self.last_ms.unwrap_or(at_ms);
        self.mics
            .retain(|mic, _| mics.iter().any(|sample| sample.mic_id == mic));
        for sample in mics {
            let history = self.mics.entry(sample.mic_id.to_string()).or_default();
            history.record(at_ms, step, sample);
        }
        let next = self.decide(at_ms, mics);
        if next == self.chosen {
            return None;
        }
        let from = std::mem::replace(&mut self.chosen, next.clone());
        Some(GuestMicChange { from, to: next })
    }

    fn decide(&self, at_ms: u64, mics: &[MicSample<'_>]) -> Option<String> {
        let current = self
            .chosen
            .as_deref()
            .and_then(|mic| mics.iter().find(|s| s.mic_id == mic))
            .map(|sample| (sample.mic_id, self.judge(sample.mic_id, at_ms)));
        if let Some((mic, judgement)) = current {
            if !pausing(judgement) && stays(judgement) {
                return Some(mic.to_string());
            }
        }
        let best = mics
            .iter()
            .map(|sample| (sample, self.judge(sample.mic_id, at_ms)))
            .filter(|(sample, judgement)| qualifies(sample, *judgement, at_ms))
            .fold(None::<(&str, f64)>, |best, (sample, judgement)| {
                let share = judgement.foreign_share();
                match best {
                    Some((_, best_share)) if best_share >= share => best,
                    _ => Some((sample.mic_id, share)),
                }
            });
        match (best, current) {
            (Some((mic, _)), _) => Some(mic.to_string()),
            // a pause in the sermon keeps the guest's mic
            (None, Some((mic, judgement))) if pausing(judgement) => Some(mic.to_string()),
            (None, _) => None,
        }
    }

    fn judge(&self, mic: &str, at_ms: u64) -> Judgement {
        let since = at_ms.saturating_sub(WINDOW_MS);
        let Some(history) = self.mics.get(mic) else {
            return Judgement {
                observed_ms: 0,
                foreign_ms: 0,
                changes: 0,
                last_change_ms: None,
            };
        };
        let mut observed_ms = 0;
        let mut foreign_ms = 0;
        for stretch in &history.stretches {
            let start = stretch.end_ms.saturating_sub(stretch.len_ms).max(since);
            let len = stretch.end_ms.saturating_sub(start);
            observed_ms += len;
            if stretch.foreign {
                foreign_ms += len;
            }
        }
        let changes = history.changes.iter().filter(|at| **at > since).count();
        Judgement {
            observed_ms,
            foreign_ms,
            changes,
            last_change_ms: history.changes.back().copied(),
        }
    }
}

impl MicHistory {
    fn record(&mut self, at_ms: u64, step: u64, sample: &MicSample<'_>) {
        if let Some((language, streaming)) = self.last {
            if streaming && step > 0 {
                self.stretches.push_back(Stretch {
                    end_ms: at_ms,
                    len_ms: step,
                    foreign: language == Some(SpokenLanguage::Foreign),
                });
            }
            if language.is_some() && sample.language.is_some() && language != sample.language {
                self.changes.push_back(at_ms);
            }
        }
        self.last = Some((sample.language, sample.streaming));
        let since = at_ms.saturating_sub(WINDOW_MS);
        while self.stretches.front().is_some_and(|s| s.end_ms <= since) {
            let _old = self.stretches.pop_front();
        }
        // the newest change is kept for the settling rule
        while self.changes.len() > 1 && self.changes.front().is_some_and(|at| *at <= since) {
            let _old = self.changes.pop_front();
        }
    }
}

fn qualifies(sample: &MicSample<'_>, judgement: Judgement, at_ms: u64) -> bool {
    sample.language == Some(SpokenLanguage::Foreign)
        && judgement.observed_ms >= MIN_OBSERVED_MS
        && judgement.foreign_share() >= QUALIFY_FOREIGN
        && judgement.changes <= QUALIFY_CHANGES
        && judgement
            .last_change_ms
            .is_none_or(|at| at_ms.saturating_sub(at) >= SETTLED_MS)
}

fn pausing(judgement: Judgement) -> bool {
    judgement.observed_ms < MIN_STAY_OBSERVED_MS
}

fn stays(judgement: Judgement) -> bool {
    judgement.foreign_share() >= STAY_FOREIGN && judgement.changes <= STAY_CHANGES
}

/// The text of `mic_id` tagged `language` is the guest's — what the
/// interpreter's column shows AND where his Bible places come from (#1031,
/// #1042: one rule, never two). Never a text tagged Slovak (the interpreter
/// heard on the guest's handheld; an untagged one counts) — with or without
/// a chosen guest (#1031 round 3, ROZHODNUTÉ 15.12.2026: the fallback showed
/// his Slovak once the choice let go). With a chosen guest mic (`guest` on
/// its session; on a switch the newest received, i.e. the last, wins): only
/// that mic's. Without one: a mic whose speaker speaks a foreign language
/// (`spokenLanguage`); unknown = no.
pub fn interpreter_hears(
    sessions: &[crate::listen::transcription::MicTranscription],
    mic_id: &str,
    language: Option<&str>,
) -> bool {
    let not_slovak =
        language.is_none_or(|code| SpokenLanguage::from_code(code) == SpokenLanguage::Foreign);
    let mic_heard = match sessions.iter().rev().find(|s| s.guest) {
        Some(guest) => guest.mic_id == mic_id,
        None => sessions
            .iter()
            .any(|s| s.mic_id == mic_id && s.spoken_language == Some(SpokenLanguage::Foreign)),
    };
    mic_heard && not_slovak
}

#[cfg(test)]
mod tests;
