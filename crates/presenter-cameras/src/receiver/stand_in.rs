//! The receiver of a test's computer. It keeps what the real one keeps: its
//! pipelines, who is parked, how often a sender was silent. A test says how a
//! start ends and what the network has, and reads what it was asked for.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use presenter_ndi::manager::{unreached_address, NdiSessionError, SilentStreak, WhepReply};
use presenter_ndi::pipeline::health::PipelineDropHealth;
use presenter_ndi::pipeline::PipelineState;
use presenter_ndi::{PipelineSnapshot, PipelineStartError};
use tokio::sync::Notify;

/// How a start ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Streams,
    Silent,
    /// "simulated start failure"
    Fails,
    /// Something stopped it from outside while it waited.
    Superseded,
}

/// Why a display is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    NotActive,
    Full {
        max: usize,
    },
    /// The source is parked at the very moment the display asks.
    ParkedMeanwhile,
}

/// What the receiver was asked for, the ids of the sources in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Start(String, String),
    Stop(String),
    /// Every one but this one.
    StopOthers(String),
    StopAll,
    /// Asked whether somebody watches it, and nobody did.
    Park(String),
    Connect(String),
}

#[derive(Default)]
pub struct StandIn(Mutex<State>);

#[derive(Default)]
struct State {
    asked: Vec<Asked>,
    no_encoder: bool,
    start: Start,
    held: Option<Held>,
    pipelines: BTreeMap<String, PipelineState>,
    busy: bool,
    /// `None` = the network was not looked at yet.
    network: Option<Vec<String>>,
    advertised: Option<String>,
    dialled: Option<String>,
    silent: HashMap<String, SilentStreak>,
    unwatched: BTreeSet<String>,
    parked: BTreeSet<String>,
    answer: Option<Answer>,
}

/// The start of one source waits until the test lets it go.
#[derive(Clone)]
struct Held {
    source: String,
    reached: Arc<Notify>,
    go: Arc<Notify>,
}

/// What a test does.
impl StandIn {
    /// Starts succeed, and the network is empty.
    #[must_use]
    pub fn new() -> Arc<Self> {
        let stand_in = Self::default();
        stand_in.state().network = Some(Vec::new());
        Arc::new(stand_in)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the graphics card can encode; at first it can.
    pub fn has_an_encoder(&self, has: bool) {
        self.state().no_encoder = !has;
    }

    /// How every start from now on ends.
    pub fn starts(&self, start: Start) {
        self.state().start = start;
    }

    /// The next start of `source` waits: the first one is told when it got there,
    /// the second one lets it go.
    pub fn hold_the_start_of(&self, source: &str) -> (Arc<Notify>, Arc<Notify>) {
        let held = Held {
            source: source.to_string(),
            reached: Arc::default(),
            go: Arc::default(),
        };
        self.state().held = Some(held.clone());
        (held.reached, held.go)
    }

    /// The address the network gives for a sender, and the one that was dialled.
    pub fn addresses(&self, advertised: Option<&str>, dialled: Option<&str>) {
        let mut state = self.state();
        state.advertised = advertised.map(str::to_string);
        state.dialled = dialled.map(str::to_string);
    }

    /// `None` = it was not looked at yet.
    pub fn sees(&self, network: Option<&[&str]>) {
        let names = |names: &[&str]| names.iter().map(ToString::to_string).collect();
        self.state().network = network.map(names);
    }

    /// The pipeline of `source` changed by itself; `None` = it is gone.
    pub fn has_the_pipeline(&self, source: &str, pipeline: Option<PipelineState>) {
        let pipelines = &mut self.state().pipelines;
        match pipeline {
            Some(pipeline) => pipelines.insert(source.to_string(), pipeline),
            None => pipelines.remove(source),
        };
    }

    /// The server it belonged to has ended, and a new one starts.
    pub fn is_new(&self) {
        let mut state = self.state();
        state.asked.clear();
        state.pipelines.clear();
        state.silent.clear();
        state.parked.clear();
    }

    /// The pipelines cannot be read in time.
    pub fn is_busy(&self, busy: bool) {
        self.state().busy = busy;
    }

    /// No display watches `source`: the next look parks it.
    pub fn nobody_watches(&self, source: &str) {
        self.state().unwatched.insert(source.to_string());
    }

    /// As if an earlier look had parked it.
    pub fn park(&self, source: &str) {
        let mut state = self.state();
        state.pipelines.remove(source);
        state.parked.insert(source.to_string());
    }

    /// What the next display is answered.
    pub fn answers(&self, answer: Answer) {
        self.state().answer = Some(answer);
    }

    /// Everything asked for since the last call of this.
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut self.state().asked)
    }
}

/// What a [`Receiver`](super::Receiver) does.
impl StandIn {
    pub(super) fn has_encoder(&self) -> bool {
        !self.state().no_encoder
    }

    pub(super) async fn start(&self, id: &str, ndi_name: &str) -> Result<(), PipelineStartError> {
        let held = {
            let mut state = self.state();
            state.asked.push(Asked::Start(id.into(), ndi_name.into()));
            state.parked.remove(id);
            state.pipelines.insert(id.into(), PipelineState::Starting);
            state.held.take_if(|held| held.source == id)
        };
        if let Some(held) = held {
            held.reached.notify_one();
            held.go.notified().await;
        }
        let mut state = self.state();
        state.pipelines.remove(id);
        match state.start {
            Start::Streams => {
                state.silent.remove(id);
                state.pipelines.insert(id.into(), PipelineState::Streaming);
                Ok(())
            }
            Start::Silent => {
                let (advertised, dialled) = (state.advertised.clone(), state.dialled.clone());
                let streak = state.silent.entry(id.into()).or_default();
                streak.attempts += 1;
                streak.unreached_address =
                    unreached_address(advertised.as_deref(), dialled.as_deref());
                Err(PipelineStartError::SourceSilent {
                    ndi_name: ndi_name.into(),
                    attempt: streak.attempts,
                    advertised_address: advertised,
                    connect_address: dialled,
                })
            }
            Start::Fails => {
                let why = anyhow::anyhow!("simulated start failure");
                Err(PipelineStartError::Failed(why))
            }
            Start::Superseded => Err(PipelineStartError::Superseded),
        }
    }

    pub(super) fn stop(&self, id: &str) {
        self.keep(|of| of != id, Asked::Stop(id.into()));
    }

    pub(super) fn stop_others(&self, id: &str) {
        self.keep(|of| of == id, Asked::StopOthers(id.into()));
    }

    pub(super) fn stop_all(&self) {
        self.keep(|_| false, Asked::StopAll);
    }

    fn keep(&self, keeps: impl Fn(&str) -> bool, asked: Asked) {
        let mut state = self.state();
        state.asked.push(asked);
        state.pipelines.retain(|of, _| keeps(of));
        state.silent.retain(|of, _| keeps(of));
        state.parked.retain(|of| keeps(of));
    }

    pub(super) fn is_parked(&self, id: &str) -> bool {
        self.state().parked.contains(id)
    }

    pub(super) fn parked(&self) -> Vec<(String, Duration)> {
        let state = self.state();
        let parked = state.parked.iter();
        parked.map(|of| (of.clone(), Duration::ZERO)).collect()
    }

    pub(super) fn park_if_idle(&self, id: &str) -> bool {
        if !self.state().unwatched.remove(id) {
            return false;
        }
        self.park(id);
        self.state().asked.push(Asked::Park(id.into()));
        true
    }

    pub(super) fn network(&self) -> Option<Vec<String>> {
        self.state().network.clone()
    }

    pub(super) fn silent_streak(&self, id: &str) -> SilentStreak {
        self.state().silent.get(id).cloned().unwrap_or_default()
    }

    pub(super) fn pipelines(&self) -> Option<Vec<(String, PipelineState)>> {
        let state = self.state();
        (!state.busy).then(|| state.pipelines.clone().into_iter().collect())
    }

    /// It has no picture, so nothing is ever lost of it.
    pub(super) fn health(&self) -> Option<Vec<PipelineDropHealth>> {
        let advertised = self.state().advertised.clone();
        let healthy = |(source_id, state)| PipelineDropHealth {
            source_id,
            state,
            drop_ratio: 0.0,
            consumers: 0,
            drop_ratio_30s: None,
            pushed_fps_30s: None,
            timestamp_lead_ms_30s: None,
            encoder_timestamp_correction_ms: 0,
            encoder_timestamp_guard: false,
            drift_rebuilds: 0,
            advertised_address: advertised.clone(),
            connect_address: None,
        };
        Some(self.pipelines()?.into_iter().map(healthy).collect())
    }

    /// It has no encoder to describe.
    pub(super) fn snapshot(&self) -> Result<Option<PipelineSnapshot>, NdiSessionError> {
        if self.state().busy {
            return Err(NdiSessionError::Busy);
        }
        Ok(None)
    }

    pub(super) fn connect(&self, id: &str) -> anyhow::Result<WhepReply> {
        let answer = {
            let mut state = self.state();
            state.asked.push(Asked::Connect(id.into()));
            state.answer.take()
        };
        match answer {
            Some(Answer::Full { max }) => Err(NdiSessionError::ConsumerCapReached { max }.into()),
            Some(Answer::NotActive) => Err(NdiSessionError::SourceNotActive.into()),
            Some(Answer::ParkedMeanwhile) => {
                self.park(id);
                Err(NdiSessionError::SourceNotActive.into())
            }
            None if self.state().pipelines.get(id) == Some(&PipelineState::Streaming) => {
                Ok(WhepReply {
                    status: 201,
                    headers: Vec::new(),
                    body: Some(b"an answer".to_vec()),
                })
            }
            None => Err(NdiSessionError::SourceNotActive.into()),
        }
    }

    #[cfg(feature = "test-helpers")]
    pub(super) fn break_it(&self, id: &str, why: &str) -> bool {
        let mut state = self.state();
        let Some(pipeline) = state.pipelines.get_mut(id) else {
            return false;
        };
        *pipeline = PipelineState::Errored(why.into());
        true
    }
}
