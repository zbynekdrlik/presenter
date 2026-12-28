//! Per-source silent-start streak (#858).
//!
//! A silent broadcaster (SNV's Resolume is off for hours between events) makes
//! every `start_pipeline` build + start a pipeline, wait ~8 s and time out as
//! `PipelineStartError::SourceSilent`; the 30 s reconnect ticker then repeats it.
//! Nothing counted the repeats, so nothing could rate-limit the log lines they
//! produce (5 INFO lines per tick, 600/h, the whole journal).
//!
//! The manager counts the repeats HERE — the consecutive `SourceSilent` outcomes
//! per source — and hands the count out as `SourceSilent { attempt }`. Every line
//! about a silent attempt is gated on it with [`presenter_kit::worth_a_line`] (a
//! 24 h night of 30 s ticks: 12 lines at INFO, the others at DEBUG), and the ONE line that ends a
//! streak, [`log_pipeline_streaming`], reports how long it was.
//!
//! A std mutex, held only for an increment / reset / retain and never across an
//! `.await` (the `active` map's rule, `ndi-manager-locking.md`, #741).

use std::collections::HashMap;
use std::sync::Mutex;

/// One source's silent streak: how many starts in a row were silent, and — for the
/// LAST of them — the advertised address our library did not reach (#925).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SilentStreak {
    /// Consecutive silent starts (`0` = none / it ended).
    pub attempts: u32,
    /// The address of a source that is on the network and that our library got no
    /// connection to after the last silent start (`link::reaches`). Set from
    /// [`SILENT_BUT_ADVERTISED_WARN_ATTEMPT`] on, so whoever has one says "cannot
    /// connect".
    pub unreached_address: Option<String>,
}

/// Consecutive silent start outcomes per source id.
#[derive(Default)]
pub(in crate::manager) struct SilentStreaks {
    streaks: Mutex<HashMap<String, SilentStreak>>,
}

impl SilentStreaks {
    /// Count one more silent attempt for `source_id` and return its 1-based number.
    pub(in crate::manager) fn bump(&self, source_id: &str) -> u32 {
        let mut streaks = self.streaks.lock().unwrap_or_else(|p| p.into_inner());
        let streak = streaks.entry(source_id.to_string()).or_default();
        streak.attempts = streak.attempts.saturating_add(1);
        streak.attempts
    }

    /// The address the attempt just counted did not reach. Asking for it takes
    /// seconds: a streak that ended meanwhile (the source was stopped, or it
    /// streams) does not come back.
    pub(in crate::manager) fn unreached(&self, source_id: &str, address: Option<String>) {
        let mut streaks = self.streaks.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(streak) = streaks.get_mut(source_id) {
            streak.unreached_address = address;
        }
    }

    /// End `source_id`'s streak (it reached Streaming, or was stopped); returns
    /// the length it had, `0` when there was none.
    pub(in crate::manager) fn reset(&self, source_id: &str) -> u32 {
        self.streaks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(source_id)
            .map_or(0, |streak| streak.attempts)
    }

    /// Forget every source's streak (`stop_all`).
    pub(in crate::manager) fn clear(&self) {
        self.streaks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    /// Forget every streak but `keep_id`'s (`stop_other_pipelines`, the #370 reap
    /// that runs after EVERY silent activation and must keep that source's count).
    pub(in crate::manager) fn retain_only(&self, keep_id: &str) {
        self.streaks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|id, _| id == keep_id);
    }

    /// The current streak of `source_id` (`attempts == 0` = none).
    pub(in crate::manager) fn streak(&self, source_id: &str) -> SilentStreak {
        self.streaks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(source_id)
            .cloned()
            .unwrap_or_default()
    }

    /// The current streak length of `source_id` (`0` = none).
    #[cfg(test)]
    fn get(&self, source_id: &str) -> u32 {
        self.streak(source_id).attempts
    }
}

/// The silent attempt (1-based) from which on our library is asked whether it
/// reaches a source that is on the network, and on which the one WARN says it
/// (#925): attempt 2 = silent through a whole reconnect cycle (~40 s). A source
/// that is switched off leaves the finder's list; one that died without a goodbye
/// can stay in it for an hour.
pub const SILENT_BUT_ADVERTISED_WARN_ATTEMPT: u32 = 2;

/// `installed` / `not-installed` for the streaming line's `timestamp_guard` field.
fn timestamp_guard_label(installed: bool) -> &'static str {
    if installed {
        "installed"
    } else {
        "not-installed"
    }
}

/// The ONE INFO line per real pipeline (#858): `source_id` was promoted to
/// Streaming. It ends the silent streak and reports its length, and it is the
/// anchor of the #854 "pipeline age" read (the build-time lines are DEBUG now).
/// Returns the silent attempts the source had before this pipeline.
pub(in crate::manager) fn log_pipeline_streaming(
    streaks: &SilentStreaks,
    source_id: &str,
    ndi_name: &str,
    encoder: &str,
    guard_installed: bool,
) -> u32 {
    let silent_attempts_before = streaks.reset(source_id);
    tracing::info!(
        source_id = %source_id,
        ndi_name = %ndi_name,
        encoder = %encoder,
        timestamp_guard = timestamp_guard_label(guard_installed),
        silent_attempts_before,
        "NDI pipeline streaming"
    );
    silent_attempts_before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_silent_attempts_are_numbered_from_one() {
        let streaks = SilentStreaks::default();
        assert_eq!(streaks.bump("a"), 1);
        assert_eq!(streaks.bump("a"), 2);
        assert_eq!(streaks.bump("a"), 3);
        assert_eq!(streaks.get("a"), 3);
    }

    #[test]
    fn streaks_are_counted_per_source() {
        let streaks = SilentStreaks::default();
        assert_eq!(streaks.bump("a"), 1);
        assert_eq!(streaks.bump("a"), 2);
        assert_eq!(streaks.bump("b"), 1, "b has its own streak");
        assert_eq!(streaks.bump("a"), 3, "b's attempt did not touch a");
        assert_eq!(streaks.get("b"), 1);
        assert_eq!(streaks.get("unknown"), 0);
    }

    #[test]
    fn reset_reports_the_streak_it_ended_and_restarts_the_numbering() {
        let streaks = SilentStreaks::default();
        for _ in 0..3 {
            streaks.bump("a");
        }
        assert_eq!(streaks.reset("a"), 3, "the streak that just ended");
        assert_eq!(streaks.get("a"), 0);
        assert_eq!(streaks.bump("a"), 1, "numbering restarts after a reset");
        assert_eq!(streaks.reset("a"), 1);
        assert_eq!(streaks.reset("a"), 0, "no streak to end");
        assert_eq!(streaks.reset("never-silent"), 0);
    }

    #[test]
    fn reset_touches_only_the_given_source() {
        let streaks = SilentStreaks::default();
        streaks.bump("a");
        streaks.bump("b");
        streaks.bump("b");
        assert_eq!(streaks.reset("a"), 1);
        assert_eq!(streaks.get("b"), 2, "b's streak is untouched");
    }

    #[test]
    fn clear_forgets_every_source() {
        let streaks = SilentStreaks::default();
        streaks.bump("a");
        streaks.bump("b");
        streaks.clear();
        assert_eq!(streaks.get("a"), 0);
        assert_eq!(streaks.get("b"), 0);
        assert_eq!(streaks.bump("a"), 1);
    }

    // `stop_other_pipelines(keep)` runs after EVERY silent activation (the #370
    // reap): it must keep the active source's streak and forget the siblings'.
    #[test]
    fn retain_only_keeps_just_the_given_source() {
        let streaks = SilentStreaks::default();
        streaks.bump("a");
        streaks.bump("b");
        streaks.bump("b");
        streaks.bump("c");
        streaks.retain_only("b");
        assert_eq!(streaks.get("a"), 0, "a was reaped");
        assert_eq!(streaks.get("b"), 2, "the kept source keeps its streak");
        assert_eq!(streaks.get("c"), 0, "c was reaped");
    }

    #[test]
    fn reaching_streaming_ends_the_streak() {
        let streaks = SilentStreaks::default();
        for _ in 0..3 {
            streaks.bump("id");
        }
        let before = log_pipeline_streaming(&streaks, "id", "NAME", "vah264enc", true);
        assert_eq!(before, 3, "the line reports the silent attempts before it");
        assert_eq!(streaks.get("id"), 0, "streaming ends the streak");
        assert_eq!(streaks.bump("id"), 1, "a new silence starts over at 1");
    }

    /// The question takes seconds, and the source may be stopped meanwhile.
    #[test]
    fn an_answer_that_comes_after_the_end_starts_no_streak() {
        let streaks = SilentStreaks::default();
        streaks.bump("id");
        streaks.reset("id");
        streaks.unreached("id", Some("192.0.2.7:5961".to_string()));
        assert_eq!(streaks.streak("id"), SilentStreak::default());
    }

    /// #925: what is known of the last attempt counts, and it ends with the streak.
    #[test]
    fn the_unreached_address_is_the_one_of_the_last_answer() {
        let streaks = SilentStreaks::default();
        let address = Some("192.0.2.7:5961".to_string());
        for known in [&address, &None, &address] {
            streaks.bump("id");
            streaks.unreached("id", known.clone());
            assert_eq!(&streaks.streak("id").unreached_address, known);
        }
        log_pipeline_streaming(&streaks, "id", "N", "x264enc", false);
        assert_eq!(streaks.streak("id"), SilentStreak::default());
    }

    #[test]
    fn a_pipeline_that_was_never_silent_reports_zero_attempts_before() {
        let streaks = SilentStreaks::default();
        assert_eq!(
            log_pipeline_streaming(&streaks, "id", "NAME", "x264enc", false),
            0
        );
    }

    #[test]
    fn timestamp_guard_label_names_both_states() {
        assert_eq!(timestamp_guard_label(true), "installed");
        assert_eq!(timestamp_guard_label(false), "not-installed");
    }
}
