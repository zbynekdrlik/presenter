//! What the displays are told of the video source: which one is on, and whether
//! its picture comes. An open page hears each change, a page that opens now
//! hears what is true now ([`AppState::told_of_the_video`]).

use std::sync::{Arc, Mutex, PoisonError};

use presenter_core::{VideoSource, VideoSourceId};
use tracing::warn;

use super::AppState;
use crate::live::{LiveEvent, LiveHub};

#[derive(Clone)]
pub(super) struct VideoNow {
    hub: LiveHub,
    /// How the start of this source ended. The database knows which source is
    /// on, and nobody else knows this.
    status: Arc<Mutex<Option<(VideoSourceId, String)>>>,
}

impl VideoNow {
    pub(super) fn new(hub: LiveHub) -> Self {
        Self {
            hub,
            status: Arc::default(),
        }
    }

    /// `source` is on.
    pub(super) fn is(&self, source: &VideoSource) {
        self.hub.publish(activated(source));
    }

    /// The picture of `source` comes, or why it does not.
    pub(super) fn status(&self, source: &VideoSource, status: impl Into<String>) {
        let status = status.into();
        self.keep(Some((source.id, status.clone())));
        self.hub.publish(LiveEvent::NdiConnectionStatus { status });
    }

    /// Nobody looks, so nobody knows whether the picture would come (#979). The
    /// page that opens now wakes the source up and hears then.
    pub(super) fn is_parked(&self) {
        self.keep(None);
    }

    /// No source is on.
    pub(super) fn off(&self) {
        self.keep(None);
        self.hub.publish(LiveEvent::NdiSourceDeactivated);
    }

    fn keep(&self, status: Option<(VideoSourceId, String)>) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    fn status_of(&self, source: &VideoSource) -> Option<LiveEvent> {
        let kept = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, status) = kept.as_ref().filter(|(id, _)| *id == source.id)?;
        let status = status.clone();
        Some(LiveEvent::NdiConnectionStatus { status })
    }
}

fn activated(source: &VideoSource) -> LiveEvent {
    LiveEvent::NdiSourceActivated {
        source_id: source.id.to_string(),
        ndi_name: source.ndi_name.clone(),
    }
}

impl AppState {
    /// What a page that opens now is told of the video.
    pub(crate) async fn told_of_the_video(&self) -> Vec<LiveEvent> {
        match self.repository.get_active_video_source().await {
            Ok(Some(source)) => {
                let mut told = vec![activated(&source)];
                told.extend(self.video.status_of(&source));
                told
            }
            Ok(None) => vec![LiveEvent::NdiSourceDeactivated],
            Err(err) => {
                warn!(%err, "a page opened and the video source could not be read");
                Vec::new()
            }
        }
    }
}
