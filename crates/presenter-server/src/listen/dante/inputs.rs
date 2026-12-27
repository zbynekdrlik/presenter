//! The receive side of the microphones (#852): each one's cutter and what its RX
//! channel did last. [`DanteInputs::drain`] never waits: it takes what each ring
//! holds, and only a LIVE channel's samples (its `written` count advanced within
//! [`LIVE_WINDOW`]) are cut, counted and sent on.

use std::sync::atomic::Ordering;

use presenter_core::audio::level::rms_dbfs;
use presenter_core::listen::mics::Mic;
use presenter_kit::worth_a_line;
use tokio::time::Instant;
use tracing::{info, warn};

use super::link::ChannelFlow;
use super::tap::TapOutputs;
use super::LIVE_WINDOW;
use crate::listen::frames::Cutter;
use crate::listen::health::Heard;
use crate::listen::{ListenService, MIC_TARGET, NO_AUDIO_AFTER};

/// One microphone's receive side.
struct DanteMic {
    id: String,
    /// Its RX channel's name.
    channel: String,
    cutter: Cutter,
    /// The channel's `written` count at the last read; `None` until the
    /// current device's first read (a new device counts from zero).
    last_written: Option<u64>,
    /// When the count last advanced.
    last_advance: Option<Instant>,
    /// "receives" was logged and "lost audio" not yet.
    receiving: bool,
}

impl DanteMic {
    fn new(mic: &Mic) -> Self {
        Self {
            id: mic.id.clone(),
            channel: mic.channel.clone(),
            cutter: Cutter::default(),
            last_written: None,
            last_advance: None,
            receiving: false,
        }
    }

    /// The channel's newest count; whether it is live now.
    fn is_live(&mut self, written: u64, now: Instant) -> bool {
        if self.last_written.is_some_and(|last| written > last) {
            self.last_advance = Some(now);
        }
        self.last_written = Some(written);
        self.last_advance
            .is_some_and(|at| now.saturating_duration_since(at) < LIVE_WINDOW)
    }
}

/// The device's loss counters already reported (the tap counts since start).
#[derive(Debug, Default)]
struct Reported {
    gaps: u64,
    resyncs: u64,
    overflow: u64,
    overflow_events: u64,
}

/// Every microphone's receive side and the current device's rings.
pub(super) struct DanteInputs {
    mics: Vec<DanteMic>,
    outputs: Option<TapOutputs>,
    reported: Reported,
}

impl DanteInputs {
    pub(super) fn new(mics: &[Mic]) -> Self {
        Self {
            mics: mics.iter().map(DanteMic::new).collect(),
            outputs: None,
            reported: Reported::default(),
        }
    }

    /// A new device's rings (in the same order as the mics).
    pub(super) fn attach(&mut self, outputs: TapOutputs) {
        self.outputs = Some(outputs);
        self.reported = Reported::default();
        for mic in &mut self.mics {
            mic.last_written = None;
            mic.last_advance = None;
            mic.receiving = false;
        }
    }

    /// Every ring's samples: a live channel's go to the mic's readers.
    pub(super) fn drain(&mut self, service: &ListenService, flows: &[ChannelFlow], now: Instant) {
        let Some(outputs) = self.outputs.as_mut() else {
            return;
        };
        for (index, (mic, flow)) in self.mics.iter_mut().zip(flows).enumerate() {
            let samples = outputs.drain(index);
            if !mic.is_live(flow.written, now) || samples.is_empty() {
                continue;
            }
            if !mic.receiving {
                mic.receiving = true;
                info!(target: MIC_TARGET, mic = mic.id.as_str(), channel = mic.channel.as_str(), "mic receives Dante");
            }
            let cut = mic.cutter.push(&samples);
            let heard = Heard {
                frames: cut.frames.len() as u64,
                level_dbfs: cut.frames.last().map(|frame| rms_dbfs(frame)),
                source: flow.source.as_deref(),
                at: now,
            };
            service.with_health(|health| health.heard(&mic.id, heard));
            service.send_on(&mic.id, cut);
        }
        self.report_losses(service);
    }

    /// Once a second: a receiving mic whose channel stopped advancing 3 s ago
    /// lost its audio.
    pub(super) fn on_tick(&mut self, now: Instant) {
        for mic in &mut self.mics {
            let stale = mic
                .last_advance
                .is_some_and(|at| now.saturating_duration_since(at) >= NO_AUDIO_AFTER);
            if mic.receiving && stale {
                mic.receiving = false;
                info!(target: MIC_TARGET, mic = mic.id.as_str(), channel = mic.channel.as_str(), "mic lost audio — its Dante channel stopped for 3 s");
            }
        }
    }

    /// The tap's new gaps / resyncs / overflows: counted on every mic, WARN
    /// through the #484 gate on the device's counts.
    fn report_losses(&mut self, service: &ListenService) {
        let Some(outputs) = self.outputs.as_ref() else {
            return;
        };
        let counters = &outputs.counters;
        let gaps = counters.gaps.load(Ordering::Relaxed);
        let resyncs = counters.resyncs.load(Ordering::Relaxed);
        let overflow = counters.overflow_samples.load(Ordering::Relaxed);
        for (now, before, gap) in [
            (gaps, &mut self.reported.gaps, true),
            (resyncs, &mut self.reported.resyncs, false),
        ] {
            while *before < now {
                *before += 1;
                service.with_health(|health| health.lost(gap));
                if worth_a_line(*before) {
                    warn!(target: MIC_TARGET, events = *before, gap, "the Dante device skipped audio (gap = silence inserted, else a resync)");
                }
            }
        }
        if overflow > self.reported.overflow {
            self.reported.overflow = overflow;
            self.reported.overflow_events += 1;
            if worth_a_line(self.reported.overflow_events) {
                warn!(target: MIC_TARGET, samples = overflow, events = self.reported.overflow_events, "a Dante ring was full — samples dropped");
            }
        }
    }
}
