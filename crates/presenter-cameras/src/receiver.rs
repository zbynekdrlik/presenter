//! The seam to the hardware: the NDI library and the encoder of the graphics
//! card. A test's computer has neither, so the tests have a
//! [stand-in](stand_in::StandIn) here, and nowhere else.

use std::sync::Arc;
use std::time::Duration;

use presenter_ndi::manager::{NdiSessionError, SilentStreak, WhepOp, WhepReply};
use presenter_ndi::pipeline::client_stats::ClientStatsSample;
use presenter_ndi::pipeline::health::PipelineDropHealth;
use presenter_ndi::pipeline::PipelineState;
use presenter_ndi::{NdiManager, PipelineSnapshot, PipelineStartError};
use tracing::warn;

#[cfg(any(test, feature = "test-helpers"))]
pub(crate) mod stand_in;

pub(crate) enum Receiver {
    Real(Arc<NdiManager>),
    #[cfg(any(test, feature = "test-helpers"))]
    StandIn(Arc<stand_in::StandIn>),
}

/// What the real one does, and what the stand-in does.
macro_rules! ask {
    ($receiver:expr, $real:ident => $answer:expr, $stand_in:ident => $test_answer:expr) => {
        match $receiver {
            Receiver::Real($real) => $answer,
            #[cfg(any(test, feature = "test-helpers"))]
            Receiver::StandIn($stand_in) => $test_answer,
        }
    };
}

impl Receiver {
    /// `None` = there is no NDI library here.
    pub(crate) fn of_this_computer() -> Option<Self> {
        match NdiManager::try_new() {
            Ok(library) => Some(Self::Real(Arc::new(library))),
            Err(error) => {
                warn!(
                    target: "presenter::cameras::probe",
                    "no video sources here, the NDI library did not start: {error:#}"
                );
                None
            }
        }
    }

    /// Whether the picture can be encoded on the graphics card. Asked anew each
    /// time: the card may come after the server (#443).
    pub(crate) fn has_encoder(&self) -> bool {
        ask!(self,
            _real => presenter_ndi::init().is_ok() && presenter_ndi::hw_h264_encoder().is_some(),
            test => test.has_encoder())
    }

    /// Ends when the picture comes, or when it is clear that it does not: after
    /// 8 s, and 5 s more for a source that is on the network and does not answer.
    pub(crate) async fn start(&self, id: &str, ndi_name: &str) -> Result<(), PipelineStartError> {
        ask!(self,
            real => real.start_pipeline(id, ndi_name).await,
            test => test.start(id, ndi_name).await)
    }

    pub(crate) async fn stop(&self, id: &str) {
        ask!(self, real => real.stop_pipeline(id).await, test => test.stop(id));
    }

    /// Every one but the one of `id`.
    pub(crate) async fn stop_others(&self, id: &str) {
        ask!(self, real => real.stop_other_pipelines(id).await, test => test.stop_others(id));
    }

    pub(crate) async fn stop_all(&self) {
        ask!(self, real => real.stop_all().await, test => test.stop_all());
    }

    pub(crate) fn is_parked(&self, id: &str) -> bool {
        ask!(self, real => real.is_parked(id), test => test.is_parked(id))
    }

    /// Who is parked, and how long.
    pub(crate) fn parked(&self) -> Vec<(String, Duration)> {
        ask!(self, real => real.parked_sources(), test => test.parked())
    }

    /// `true` = no display has watched it for `after`, so this call parked it.
    pub(crate) async fn park_if_idle(&self, id: &str, after: Duration) -> bool {
        ask!(self, real => real.park_if_idle(id, after).await, test => test.park_if_idle(id))
    }

    /// The names in the network; `None` = nobody has looked yet.
    pub(crate) fn network(&self) -> Option<Vec<String>> {
        ask!(self,
            real => {
                let sources = real.discovery_snapshot()?;
                Some(sources.into_iter().map(|source| source.name).collect())
            },
            test => test.network())
    }

    pub(crate) fn silent_streak(&self, id: &str) -> SilentStreak {
        ask!(self, real => real.silent_streak(id), test => test.silent_streak(id))
    }

    /// `None` = they could not be read in time. `reader` is named in the log when
    /// that goes on.
    pub(crate) async fn pipelines(
        &self,
        reader: &'static str,
    ) -> Option<Vec<(String, PipelineState)>> {
        ask!(self,
            real => real.pipeline_snapshots_checked(reader).await,
            test => test.pipelines())
    }

    /// `None` = they could not be read in time.
    pub(crate) async fn health(&self) -> Option<Vec<PipelineDropHealth>> {
        ask!(self, real => real.pipeline_health_snapshots().await, test => test.health())
    }

    pub(crate) async fn snapshot(
        &self,
        id: &str,
    ) -> Result<Option<PipelineSnapshot>, NdiSessionError> {
        ask!(self, real => real.pipeline_snapshot(id).await, test => test.snapshot())
    }

    pub(crate) async fn connect(&self, id: &str, step: WhepOp) -> anyhow::Result<WhepReply> {
        ask!(self, real => real.whep_signaller_call(id, step).await, test => test.connect(id))
    }

    pub(crate) async fn report(
        &self,
        connection: &str,
        sample: ClientStatsSample,
    ) -> Result<(), NdiSessionError> {
        ask!(self,
        real => real.record_client_stats(connection, sample).await,
        _test => Err(NdiSessionError::SessionNotFound {
            session_id: connection.to_string(),
        }))
    }

    #[cfg(feature = "test-helpers")]
    pub(crate) async fn break_it(&self, id: &str, why: &str) -> bool {
        ask!(self,
            real => real.simulate_pipeline_error(id, why).await,
            test => test.break_it(id, why))
    }
}
