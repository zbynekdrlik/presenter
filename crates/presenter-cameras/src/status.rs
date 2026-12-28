//! Does the source the operator chose work, and if not, where is the fault?
//! (#546)
//!
//! At PP a source was on whose sender sent nothing. The stage stayed blank,
//! nothing said why, and hours went into this server. It had all the facts: the
//! chosen sources, the names in the network and the receivers. They are put
//! together here. What cannot be seen is never held against the sender.

use std::collections::HashMap;

use presenter_api::devices::cameras::{CameraStatus, VideoSourceState};
use presenter_core::{VideoSource, VideoSourceId};
use presenter_kit::FailureStreak;
use presenter_ndi::manager::{unreachable_address, SilentStreak};
use presenter_ndi::pipeline::PipelineState;
use tracing::{info, warn};

use crate::on_now::Picture;
use crate::receiver::Receiver;
use crate::Cameras;

#[cfg(test)]
mod tests;

/// The network is asked for by the Settings page and by the hall's controller,
/// every few seconds (#1143).
static NETWORK_UNSEEN: FailureStreak = FailureStreak::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcesNow {
    /// Whether this server can see the NDI network at all.
    pub ndi_available: bool,
    /// The names in the network now. Next to the chosen name they show a sender
    /// that was renamed.
    pub discovered: Vec<String>,
    pub sources: Vec<SourceNow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceNow {
    pub camera: CameraStatus,
    /// The silent starts in a row, also while the next one is being tried (#1143).
    pub streak: SilentStreak,
}

/// What is known of the receiver of one source.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Receiving {
    /// The receivers could not be read in time: one of them starts or ends.
    Busy,
    /// There is none.
    Not,
    Starting,
    Streams,
    /// It ended, with its error when it had one. It is built again by itself.
    Ended(Option<String>),
    /// There is none on purpose (#979).
    Parked,
    /// This server could not start it, and why.
    Failed(String),
}

impl Cameras {
    /// How every source of the list does now. What cannot be read is said so, and
    /// the list comes in any case: it is needed most when the video does not work.
    ///
    /// # Errors
    /// The database cannot be read.
    pub async fn status(&self) -> anyhow::Result<SourcesNow> {
        let sources = self.list().await?;
        let Some(receiver) = &self.0.receiver else {
            let unknown = |source| judge(source, None, &Receiving::Not, SilentStreak::default());
            return Ok(SourcesNow {
                ndi_available: false,
                discovered: Vec::new(),
                sources: sources.into_iter().map(unknown).collect(),
            });
        };
        let network = network(receiver);
        let receivers = self.receivers(receiver).await;
        let now = |source: VideoSource| {
            let receiving = receivers.of(source.id);
            let streak = receiver.silent_streak(&source.id.to_string());
            judge(source, network.as_deref(), &receiving, streak)
        };
        Ok(SourcesNow {
            sources: sources.into_iter().map(now).collect(),
            ndi_available: network.is_some(),
            discovered: network.unwrap_or_default(),
        })
    }

    async fn receivers(&self, receiver: &Receiver) -> Receivers {
        let pipelines = receiver.pipelines("video-source status").await;
        let failed = self
            .0
            .on
            .borrow()
            .as_ref()
            .and_then(|on| match &on.picture {
                Picture::Failed(why) => Some((on.source.id, why.clone())),
                _ => None,
            });
        Receivers {
            pipelines: pipelines.map(|pipelines| pipelines.into_iter().collect()),
            parked: receiver.parked().into_iter().map(|(of, _)| of).collect(),
            failed,
        }
    }
}

struct Receivers {
    /// `None` = they could not be read in time.
    pipelines: Option<HashMap<String, PipelineState>>,
    parked: Vec<String>,
    failed: Option<(VideoSourceId, String)>,
}

impl Receivers {
    fn of(&self, source: VideoSourceId) -> Receiving {
        let id = source.to_string();
        if self.parked.contains(&id) {
            return Receiving::Parked;
        }
        let pipeline = self.pipelines.as_ref().map(|pipelines| pipelines.get(&id));
        if pipeline == Some(Some(&PipelineState::Streaming)) {
            return Receiving::Streams;
        }
        // Also while it is tried again: the reason holds until a start succeeds.
        if let Some((_, why)) = self.failed.as_ref().filter(|(of, _)| *of == source) {
            return Receiving::Failed(why.clone());
        }
        match pipeline {
            None => Receiving::Busy,
            Some(None) => Receiving::Not,
            Some(Some(PipelineState::Starting)) => Receiving::Starting,
            Some(Some(PipelineState::Streaming)) => Receiving::Streams,
            Some(Some(PipelineState::Stopped)) => Receiving::Ended(None),
            Some(Some(PipelineState::Errored(why))) => Receiving::Ended(Some(why.clone())),
        }
    }
}

/// The names in the network; `None` = nobody has looked yet. That is not an
/// empty network.
fn network(receiver: &Receiver) -> Option<Vec<String>> {
    let network = receiver.network();
    if network.is_some() {
        if let Some(failed) = NETWORK_UNSEEN.recovered() {
            info!(failed, "NDI finder has scanned the network (#546)");
        }
    } else if let Some(streak) = NETWORK_UNSEEN.failed() {
        warn!(
            streak,
            "NDI finder has not completed a scan — reporting the network as unseen rather than \
             empty (#546)"
        );
    }
    network
}

fn judge(
    source: VideoSource,
    network: Option<&[String]>,
    receiving: &Receiving,
    streak: SilentStreak,
) -> SourceNow {
    let address = unreachable_address(&streak);
    let state = state(&source, network, receiving, address.is_some());
    let detail = match receiving {
        Receiving::Failed(why) => Some(why.clone()),
        Receiving::Ended(why) => why.clone(),
        _ => None,
    };
    SourceNow {
        camera: CameraStatus {
            id: source.id,
            ndi_name: source.ndi_name,
            is_active: source.is_active,
            state,
            detail,
            unreachable_address: address
                .filter(|_| state == VideoSourceState::Unreachable)
                .map(str::to_string),
        },
        streak,
    }
}

/// The order of the questions decides who is told to do something.
fn state(
    source: &VideoSource,
    network: Option<&[String]>,
    receiving: &Receiving,
    no_address_answers: bool,
) -> VideoSourceState {
    // Our own fault, whatever the sender does.
    if source.is_active && matches!(receiving, Receiving::Failed(_)) {
        return VideoSourceState::Failed;
    }
    let Some(network) = network else {
        return VideoSourceState::Unknown;
    };
    // The picture proves the source is there. The list of names can be behind.
    if source.is_active && *receiving == Receiving::Streams {
        return VideoSourceState::Live;
    }
    if !network.contains(&source.ndi_name) {
        return VideoSourceState::NotFound;
    }
    if !source.is_active {
        return VideoSourceState::Ready;
    }
    match receiving {
        Receiving::Parked => VideoSourceState::Parked,
        Receiving::Busy | Receiving::Starting => VideoSourceState::Connecting,
        // Its own error is the better reason (#925).
        Receiving::Ended(Some(_)) => VideoSourceState::NotBroadcasting,
        _ if no_address_answers => VideoSourceState::Unreachable,
        _ => VideoSourceState::NotBroadcasting,
    }
}
