//! The displays connected to the source that is on.

use std::time::Duration;

use presenter_kit::to_the_end;
use presenter_ndi::manager::{NdiSessionError, WhepOp, WhepReply};
use presenter_ndi::pipeline::client_stats::ClientStatsSample;
use presenter_ndi::pipeline::health::PipelineDropHealth;
use presenter_ndi::PipelineSnapshot;
use tracing::{info, warn};

use crate::receiver::Receiver;
use crate::turn::Started;
use crate::Cameras;

/// There is no video without it, and no display can be connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("NDI SDK not available")]
pub struct NoLibrary;

/// The receivers, for whoever watches over the server.
#[derive(Debug)]
pub struct Health {
    /// `None` = they could not be read in time. That is not "there are none": a
    /// display that believes so loads its page again.
    pub receivers: Option<Vec<PipelineDropHealth>>,
    /// The sources that are parked, and how long.
    pub parked: Vec<(String, Duration)>,
}

impl Cameras {
    fn receiver(&self) -> Result<&Receiver, NoLibrary> {
        self.0.receiver.as_ref().ok_or(NoLibrary)
    }

    /// Whether this computer has the NDI library.
    #[must_use]
    pub fn has_library(&self) -> bool {
        self.0.receiver.is_some()
    }

    /// The names in the NDI network now. Before the first look at it there are
    /// none; [`status`](Self::status) tells the two apart.
    ///
    /// # Errors
    /// There is no NDI library.
    pub fn network(&self) -> Result<Vec<String>, NoLibrary> {
        Ok(self.receiver()?.network().unwrap_or_default())
    }

    /// One step of a display's connection to `source`.
    ///
    /// The step that opens it wakes a source that is parked and waits for its
    /// start (#979). It can be parked again between the two, then it is woken once
    /// more.
    ///
    /// # Errors
    /// An [`NdiSessionError`], [`NoLibrary`], or what the receiver says.
    pub async fn connect(&self, source: &str, step: WhepOp) -> anyhow::Result<WhepReply> {
        let receiver = self.receiver()?;
        if !matches!(step, WhepOp::Post { id: None, .. }) {
            return receiver.connect(source, step).await;
        }
        self.wake(source).await;
        let answer = receiver.connect(source, step.clone()).await;
        let refused = answer.as_ref().err();
        let not_there = matches!(
            refused.and_then(|refused| refused.downcast_ref()),
            Some(NdiSessionError::SourceNotActive)
        );
        if !not_there || !receiver.is_parked(source) {
            return answer;
        }
        info!(
            source_id = source,
            "a display opened a source that was parked meanwhile, it is woken again (#979)"
        );
        self.wake(source).await;
        receiver.connect(source, step).await
    }

    /// The start goes on also when the display that asked for it has left:
    /// another one may wait for it.
    async fn wake(&self, source: &str) {
        let parked = |receiver: &Receiver| receiver.is_parked(source);
        if !self.0.receiver.as_ref().is_some_and(parked) {
            return;
        }
        let (cameras, source) = (self.clone(), source.to_string());
        let woken = to_the_end(async move {
            cameras.wake_parked(&source).await;
            Ok(())
        });
        if let Err(err) = woken.await {
            warn!(%err, "waking a parked NDI source ended in the middle (#979)");
        }
    }

    async fn wake_parked(&self, id: &str) {
        let Some(receiver) = &self.0.receiver else {
            return;
        };
        let turn = self.turn().await;
        // Two displays opened it, or it was switched off meanwhile.
        let parked = receiver.parked();
        let Some((_, parked_for)) = parked.into_iter().find(|(of, _)| of == id) else {
            return;
        };
        let Some(source) = turn.source().filter(|on| on.id.to_string() == id) else {
            warn!(
                source_id = id,
                "a parked NDI source is not on, not woken (#979)"
            );
            return;
        };
        info!(
            source_id = id,
            ndi_name = %source.ndi_name,
            parked_secs = parked_for.as_secs(),
            "NDI source woken: a stage opened it, starting the receiver (#979)"
        );
        match turn.start(&source).await {
            Ok(Started::Streams) => {}
            Ok(Started::NotYet) => info!(
                source_id = id,
                "NDI wake: the sender is not producing yet — the stage keeps retrying (#979)"
            ),
            Err(err) => {
                warn!(source_id = id, %err, "NDI wake: starting the receiver failed (#979)");
            }
        }
    }

    pub async fn health(&self) -> Health {
        let Some(receiver) = &self.0.receiver else {
            return Health {
                receivers: Some(Vec::new()),
                parked: Vec::new(),
            };
        };
        Health {
            receivers: receiver.health().await,
            parked: receiver.parked(),
        }
    }

    /// The receiver of `source` with its displays; `None` = there is none.
    ///
    /// # Errors
    /// [`NoLibrary`], or it could not be read in time.
    pub async fn snapshot(&self, source: &str) -> anyhow::Result<Option<PipelineSnapshot>> {
        Ok(self.receiver()?.snapshot(source).await?)
    }

    /// A display says how the picture of its `connection` goes (#768).
    ///
    /// # Errors
    /// An [`NdiSessionError`], or [`NoLibrary`].
    pub async fn report(&self, connection: &str, sample: ClientStatsSample) -> anyhow::Result<()> {
        Ok(self.receiver()?.report(connection, sample).await?)
    }

    /// The receiver of `source` breaks, like when its sender disappears; `false` =
    /// there is none.
    ///
    /// # Errors
    /// There is no NDI library.
    #[cfg(feature = "test-helpers")]
    pub async fn break_receiver(&self, source: &str, why: &str) -> Result<bool, NoLibrary> {
        Ok(self.receiver()?.break_it(source, why).await)
    }
}
