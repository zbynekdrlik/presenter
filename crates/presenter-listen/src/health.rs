//! What `GET /listen/status` reports: the Dante device, each microphone's
//! counters and the recorder's writers. Ages are computed at read time: "no
//! audio" (C-S1) appears exactly 3 s after a microphone was last heard.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDateTime;
use presenter_core::audio::level::is_voiced;
use presenter_core::listen::mics::Mic;
use presenter_core::listen::recorder::{MicRecording, RecorderStatus, RecordingState};
use presenter_core::listen::status::{DanteStatus, ListenStatus, MicState, MicStatus};
use presenter_core::listen::transcription::TranscriptionStatus;
use tokio::time::Instant;

use super::minute_summary::{MinuteMeter, MinuteSummary};
use super::NO_AUDIO_AFTER;

/// One piece of a microphone's sound that arrived.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Heard<'a> {
    /// The 100 ms frames it completed, and the last one's level.
    pub(crate) frames: u64,
    pub(crate) level_dbfs: Option<f32>,
    /// What the channel is subscribed to.
    pub(crate) source: Option<&'a str>,
    pub(crate) at: Instant,
}

#[derive(Debug, Default)]
struct MicCounters {
    source: Option<String>,
    packets: u64,
    last_packet: Option<Instant>,
    packets_per_sec: f32,
    packets_at_tick: u64,
    tick_at: Option<Instant>,
    lost_packets: u64,
    resyncs: u64,
    frames_out: u64,
    level_dbfs: Option<f32>,
    /// The current minute's accumulators (#933 per-minute summary line).
    minute: MinuteMeter,
}

impl MicCounters {
    /// Waiting (never heard) → receiving → no audio 3 s after the last sound.
    fn state(&self, now: Instant) -> MicState {
        match self.last_packet {
            None => MicState::Waiting,
            Some(at) if now.saturating_duration_since(at) >= NO_AUDIO_AFTER => MicState::NoAudio,
            Some(_) => MicState::Receiving,
        }
    }

    fn status(&self, mic: &Mic, now: Instant) -> MicStatus {
        let state = self.state(now);
        let receiving = state == MicState::Receiving;
        let level_dbfs = self.level_dbfs.filter(|_| receiving);
        MicStatus {
            mic: mic.clone(),
            state,
            sender: self.source.clone(),
            packets: self.packets,
            packets_per_sec: if receiving { self.packets_per_sec } else { 0.0 },
            last_packet_age_ms: self.last_packet.map(|at| age_ms(at, now)),
            lost_packets: self.lost_packets,
            resyncs: self.resyncs,
            frames_out: self.frames_out,
            level_dbfs,
            voiced: level_dbfs.is_some_and(is_voiced),
        }
    }
}

/// The recorder's part of the status (#852 C1b): one entry per mic a writer ran
/// for.
#[derive(Debug, Default)]
pub(crate) struct RecorderHealth {
    mics: HashMap<String, MicRecorder>,
}

#[derive(Debug, Default)]
struct MicRecorder {
    state: RecordingState,
    file: Option<String>,
    bytes: u64,
    dropped_frames: u64,
    /// Times the writer fell behind: the #484 gate of the "fell behind" WARN.
    lag_events: u64,
    error: Option<String>,
    /// Failed writes in a row: the #484 gate of the "write failed" WARN and the
    /// restart pause (1, 2, 4 … 60 min).
    failures: u64,
    /// The wall time of the last failed write: the pause counts from it.
    failed_at: Option<NaiveDateTime>,
}

impl MicRecorder {
    fn stop(&mut self) {
        self.state = RecordingState::Off;
        self.error = None;
        self.failures = 0;
    }
}

impl RecorderHealth {
    /// A writer subscribed to the mic's frames: waiting for audio. A failed
    /// one keeps its error on show until a write succeeds.
    pub(crate) fn writer_started(&mut self, mic_id: &str) {
        let mic = self.mics.entry(mic_id.to_string()).or_default();
        if mic.state != RecordingState::Error {
            mic.state = RecordingState::Waiting;
        }
    }

    /// A batch reached the file: recording, `bytes` of audio in it.
    pub(crate) fn wrote(&mut self, mic_id: &str, file: &str, bytes: u32) {
        let mic = self.mics.entry(mic_id.to_string()).or_default();
        mic.state = RecordingState::Recording;
        mic.file = Some(file.to_string());
        mic.bytes = u64::from(bytes);
        mic.error = None;
        mic.failures = 0;
    }

    /// The writer fell behind and lost `frames`: (lag events, frames lost) so far.
    pub(crate) fn dropped(&mut self, mic_id: &str, frames: u64) -> (u64, u64) {
        let mic = self.mics.entry(mic_id.to_string()).or_default();
        mic.dropped_frames += frames;
        mic.lag_events += 1;
        (mic.lag_events, mic.dropped_frames)
    }

    /// A write failed (`error` in Slovak); the failures in a row.
    pub(crate) fn failed(&mut self, mic_id: &str, error: &str) -> u64 {
        let mic = self.mics.entry(mic_id.to_string()).or_default();
        mic.state = RecordingState::Error;
        mic.error = Some(error.to_string());
        mic.failures += 1;
        mic.failures
    }

    /// The wall time of the failure `failed` just counted.
    pub(crate) fn failed_at(&mut self, mic_id: &str, at: NaiveDateTime) {
        self.mics.entry(mic_id.to_string()).or_default().failed_at = Some(at);
    }

    /// When the mic's last write failed and how many failed in a row; `None`
    /// once a write succeeded or the recorder was switched off.
    pub(crate) fn last_failure(&self, mic_id: &str) -> Option<(NaiveDateTime, u64)> {
        let mic = self.mics.get(mic_id)?;
        mic.failed_at
            .filter(|_| mic.failures > 0)
            .map(|at| (at, mic.failures))
    }

    /// The writer ended (switched off, the day over): off; the last file and
    /// its size stay on show.
    pub(crate) fn writer_stopped(&mut self, mic_id: &str) {
        if let Some(mic) = self.mics.get_mut(mic_id) {
            mic.stop();
        }
    }

    /// The recorder was switched off (or its day ended): every mic off, every
    /// error and failure streak forgotten.
    pub(crate) fn all_stopped(&mut self) {
        self.mics.values_mut().for_each(MicRecorder::stop);
    }

    /// Every mic, `off` for one no writer ran for. `ListenService`
    /// fills in `enabled`, `enabledFor` and `root`.
    fn snapshot(&self, mics: &[Mic]) -> RecorderStatus {
        let mics = mics
            .iter()
            .map(|mic| match self.mics.get(&mic.id) {
                Some(recorder) => MicRecording {
                    id: mic.id.clone(),
                    state: recorder.state,
                    file: recorder.file.clone(),
                    bytes: recorder.bytes,
                    dropped_frames: recorder.dropped_frames,
                    error: recorder.error.clone(),
                },
                None => MicRecording::off(&mic.id),
            })
            .collect();
        RecorderStatus {
            mics,
            ..RecorderStatus::default()
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ListenHealth {
    mics: BTreeMap<String, MicCounters>,
    pub(crate) recorder: RecorderHealth,
    pub(crate) dante: DanteStatus,
}

impl ListenHealth {
    pub(crate) fn new(mics: &[Mic]) -> Self {
        Self {
            mics: mics
                .iter()
                .map(|mic| (mic.id.clone(), MicCounters::default()))
                .collect(),
            ..Self::default()
        }
    }

    /// Sound of a microphone's live channel arrived.
    pub(crate) fn heard(&mut self, mic_id: &str, heard: Heard<'_>) {
        let Some(mic) = self.mics.get_mut(mic_id) else {
            return;
        };
        mic.packets += 1;
        mic.last_packet = Some(heard.at);
        mic.source = heard.source.map(str::to_string);
        mic.frames_out += heard.frames;
        if let Some(level) = heard.level_dbfs {
            mic.level_dbfs = Some(level);
            mic.minute.frame(level);
        }
    }

    /// The device skipped sound, on every channel at once: `gap` = a stretch put
    /// in as silence, else a jump over 1 s.
    pub(crate) fn lost(&mut self, gap: bool) {
        for mic in self.mics.values_mut() {
            if gap {
                mic.lost_packets += 1;
            } else {
                mic.resyncs += 1;
            }
        }
    }

    /// Packets per second over the time since the last tick.
    pub(crate) fn on_tick(&mut self, now: Instant) {
        for mic in self.mics.values_mut() {
            if let Some(at) = mic.tick_at {
                let seconds = now.saturating_duration_since(at).as_secs_f32();
                if seconds > 0.0 {
                    let packets = mic.packets.saturating_sub(mic.packets_at_tick) as f32;
                    mic.packets_per_sec = (packets / seconds * 10.0).round() / 10.0;
                }
            }
            mic.packets_at_tick = mic.packets;
            mic.tick_at = Some(now);
        }
    }

    /// Close the minute of every mic (#933): `(mic id, state, summary)` for each
    /// one with a line to log.
    pub(crate) fn take_minute_summaries(
        &mut self,
        now: Instant,
    ) -> Vec<(String, MicState, MinuteSummary)> {
        self.mics
            .iter_mut()
            .filter_map(|(id, mic)| {
                let summary = mic.minute.take(mic.packets, mic.lost_packets)?;
                Some((id.clone(), mic.state(now), summary))
            })
            .collect()
    }

    /// `ListenService::status` fills in the switch and the transcription.
    pub(crate) fn snapshot(&self, mics: &[Mic], now: Instant) -> ListenStatus {
        ListenStatus {
            dante: self.dante.clone(),
            mics: mics
                .iter()
                .filter_map(|mic| Some(self.mics.get(&mic.id)?.status(mic, now)))
                .collect(),
            recorder: self.recorder.snapshot(mics),
            transcription: TranscriptionStatus::default(),
        }
    }
}

fn age_ms(at: Instant, now: Instant) -> u64 {
    u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::listen::mics::fixed_mics;
    use std::time::Duration;

    fn heard(at: Instant, level_dbfs: f32) -> Heard<'static> {
        Heard {
            frames: 1,
            level_dbfs: Some(level_dbfs),
            source: Some("Mic 1@stagebox-1 (prijíma)"),
            at,
        }
    }

    #[test]
    fn a_mic_waits_then_receives_and_has_no_audio_three_seconds_after_its_last_sound() {
        let mics = fixed_mics();
        let mut health = ListenHealth::new(&mics);
        let start = Instant::now();
        let first = |health: &ListenHealth, now| health.snapshot(&mics, now).mics[0].clone();
        let waiting = first(&health, start);
        assert_eq!(
            (waiting.state, waiting.last_packet_age_ms),
            (MicState::Waiting, None)
        );

        health.heard("dante-mic-1", heard(start, -20.0));
        let later = start + NO_AUDIO_AFTER - Duration::from_millis(1);
        let receiving = first(&health, later);
        assert_eq!(receiving.state, MicState::Receiving);
        assert_eq!(
            (receiving.level_dbfs, receiving.voiced),
            (Some(-20.0), true)
        );
        assert_eq!(receiving.last_packet_age_ms, Some(2_999));

        let silent = first(&health, start + NO_AUDIO_AFTER);
        assert_eq!(silent.state, MicState::NoAudio);
        assert_eq!((silent.level_dbfs, silent.voiced), (None, false));
        assert_eq!(silent.frames_out, 1, "the counters stay");
        assert_eq!(health.snapshot(&mics, start).mics[1].packets, 0);
    }

    #[test]
    fn the_rate_is_counted_between_two_ticks_and_shown_only_while_receiving() {
        let mics = fixed_mics();
        let mut health = ListenHealth::new(&mics);
        let start = Instant::now();
        health.on_tick(start);
        for _ in 0..50 {
            health.heard("dante-mic-1", heard(start, -20.0));
        }
        let tick = start + Duration::from_secs(1);
        health.on_tick(tick);
        let rate = |health: &ListenHealth, now| health.snapshot(&mics, now).mics[0].packets_per_sec;
        assert_eq!(rate(&health, tick), 50.0);
        assert_eq!(rate(&health, start + NO_AUDIO_AFTER), 0.0);
    }

    #[test]
    fn what_the_device_skipped_counts_on_every_mic() {
        let mics = fixed_mics();
        let mut health = ListenHealth::new(&mics);
        health.lost(true);
        health.lost(true);
        health.lost(false);
        let status = health.snapshot(&mics, Instant::now());
        assert!(status
            .mics
            .iter()
            .all(|mic| (mic.lost_packets, mic.resyncs) == (2, 1)));
    }
}
