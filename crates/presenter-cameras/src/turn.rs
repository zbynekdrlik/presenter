//! One change of the source at a time.

use presenter_core::VideoSource;
use presenter_kit::worth_a_line;
use presenter_ndi::manager::should_warn_silent_but_advertised;
use presenter_ndi::PipelineStartError;
use tokio::sync::MutexGuard;
use tracing::{debug, error, info, warn};

use crate::on_now::{OnStage, Picture};
use crate::Inner;

/// Who has it is the only one who changes what is on. The receiver has a lock of
/// its own, and that one is always taken second.
pub(crate) struct Turn<'a> {
    cameras: &'a Inner,
    _alone: MutexGuard<'a, ()>,
}

/// How a start ended that did not fail.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Started {
    Streams,
    /// The sender is silent, or this computer has no receiver.
    NotYet,
}

impl<'a> Turn<'a> {
    pub(crate) fn new(cameras: &'a Inner, alone: MutexGuard<'a, ()>) -> Self {
        Self {
            cameras,
            _alone: alone,
        }
    }

    /// The source that is on.
    pub(crate) fn source(&self) -> Option<VideoSource> {
        let on = self.cameras.on.borrow();
        on.as_ref().map(|on| on.source.clone())
    }

    /// `source` is on. The one that was on already keeps what is known of its
    /// picture.
    pub(crate) fn is_on(&self, source: &VideoSource) {
        self.cameras.on.send_if_modified(|video| {
            if video.as_ref().is_some_and(|on| on.source.id == source.id) {
                return false;
            }
            *video = Some(OnStage {
                source: source.clone(),
                picture: Picture::Awaited,
            });
            true
        });
    }

    pub(crate) fn none_is_on(&self) {
        let on = &self.cameras.on;
        on.send_if_modified(|video| video.take().is_some());
    }

    /// Whether the picture of the source that is on comes; `true` = that is new.
    pub(crate) fn picture(&self, picture: Picture) -> bool {
        self.cameras.on.send_if_modified(|video| match video {
            Some(on) if on.picture != picture => {
                on.picture = picture;
                true
            }
            _ => false,
        })
    }

    /// `source` is on: its receiver starts and every other one ends. Only one
    /// picture is ever encoded (#370), also while this one does not come.
    ///
    /// # Errors
    /// The receiver cannot be started.
    pub(crate) async fn start(&self, source: &VideoSource) -> Result<Started, PipelineStartError> {
        self.is_on(source);
        let Some(receiver) = &self.cameras.receiver else {
            return Ok(Started::NotYet);
        };
        let id = source.id.to_string();
        let ended = match receiver.start(&id, &source.ndi_name).await {
            Ok(()) => {
                self.picture(Picture::Comes);
                Ok(Started::Streams)
            }
            Err(PipelineStartError::SourceSilent {
                attempt,
                advertised_address,
                connected,
                ..
            }) => {
                log_silent(source, attempt, advertised_address, connected);
                self.picture(Picture::Silent);
                Ok(Started::NotYet)
            }
            // Something stopped it from outside, so nothing is known of it (#741).
            Err(PipelineStartError::Superseded) => {
                info!(
                    source_id = %id,
                    ndi_name = %source.ndi_name,
                    "NDI start superseded, looked at again in 30 s (#741)"
                );
                return Ok(Started::NotYet);
            }
            Err(PipelineStartError::Failed(why)) => {
                let new = self.picture(Picture::Failed(why.to_string()));
                log_failed(source, &why, new);
                Err(PipelineStartError::Failed(why))
            }
        };
        receiver.stop_others(&id).await;
        ended
    }
}

/// It is tried again every 30 s, so the same reason is said once.
fn log_failed(source: &VideoSource, why: &anyhow::Error, new: bool) {
    let (source_id, ndi_name) = (source.id, &source.ndi_name);
    if new {
        error!(error = %why, %source_id, %ndi_name, "NDI pipeline start failed");
    } else {
        debug!(error = %why, %source_id, %ndi_name, "NDI pipeline start failed");
    }
}

/// A silent source is tried again every 30 s, for hours between the services, so
/// the line comes on the attempts 1, 2, 4, 8 … (#858).
///
/// A silent source that is in the network has its program running. Whether it
/// cannot be reached from here or sends no picture is said once, with the
/// address (#925).
fn log_silent(source: &VideoSource, attempt: u32, advertised: Option<String>, connected: bool) {
    let (source_id, ndi_name) = (source.id, &source.ndi_name);
    if should_warn_silent_but_advertised(attempt, advertised.as_deref()) {
        let advertised_address = advertised.as_deref().unwrap_or("-");
        if connected {
            warn!(
                %source_id, %ndi_name, attempt, %advertised_address,
                "NDI source is on the network and answers, but sends no picture"
            );
        } else {
            warn!(
                %source_id, %ndi_name, attempt, %advertised_address,
                "NDI source is on the network, but this server gets no connection to it (#925)"
            );
        }
    }
    let silent = "NDI source activated but not yet producing — broadcaster silent (#448)";
    if worth_a_line(attempt) {
        info!(%source_id, %ndi_name, attempt, "{silent}");
    } else {
        debug!(%source_id, %ndi_name, attempt, "{silent}");
    }
}
