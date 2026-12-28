//! The video source of the stage displays (#1142), and the one place that
//! changes it: which NDI source is on, whether its picture comes, its receiver
//! and the displays connected to it.
//!
//! Who changes something has the [`Turn`] for the whole change: the row in the
//! database, what the displays are told and the receiver go together (#745,
//! #747). A start takes up to 8 s, one that finds out why there is no picture 13 s, and
//! nobody who only reads waits for it.
//!
//! What is on is published as a [`Video`]. Every page [follows](Cameras::follow)
//! it and is [`told`] what differs from the one it has.

mod displays;
#[cfg(test)]
mod fixture;
mod on_now;
mod receiver;
mod status;
#[cfg(test)]
mod tests;
mod turn;

use std::sync::Arc;

use presenter_core::{VideoSource, VideoSourceDraft, VideoSourceId};
use presenter_kit::to_the_end;
use presenter_ndi::manager::PARK_AFTER_IDLE;
use presenter_ndi::pipeline::PipelineState;
use presenter_persistence::{Repository, SettingsAuditSource};
use tokio::sync::{watch, Mutex};
use tracing::{debug, info, warn};

pub use displays::{Health, NoLibrary};
pub use on_now::{told, OnStage, Picture, Video};
pub use presenter_ndi::manager::{NdiSessionError, SilentStreak};
pub use presenter_ndi::manager::{WhepOp, WhepReply};
pub use presenter_ndi::pipeline::client_stats::ClientStatsSample;
pub use presenter_ndi::pipeline::health::PipelineDropHealth;
pub use presenter_ndi::{PipelineSnapshot, StreamProfile};
#[cfg(any(test, feature = "test-helpers"))]
pub use receiver::stand_in::{Answer, Asked, StandIn, Start};
pub use status::{SourceNow, SourcesNow};

use receiver::Receiver;
use turn::{Started, Turn};

/// The state of a source's receiver, as `/healthz` says it.
pub use presenter_ndi::pipeline::PipelineState as ReceiverState;

#[derive(Clone)]
pub struct Cameras(Arc<Inner>);

struct Inner {
    repository: Repository,
    /// `None` = this computer has no NDI library.
    receiver: Option<Receiver>,
    one_at_a_time: Mutex<()>,
    on: watch::Sender<Video>,
}

impl Cameras {
    /// With no source on. [`restore`](Self::restore) brings back the one that was.
    #[must_use]
    pub fn new(repository: Repository) -> Self {
        Self::with(repository, Receiver::of_this_computer())
    }

    fn with(repository: Repository, receiver: Option<Receiver>) -> Self {
        Self(Arc::new(Inner {
            repository,
            receiver,
            one_at_a_time: Mutex::new(()),
            on: watch::channel(None).0,
        }))
    }

    /// With a stand-in for the library and the encoder, which a test's computer
    /// need not have; `None` = a computer without the library.
    #[cfg(any(test, feature = "test-helpers"))]
    #[must_use]
    pub fn on_a_test(repository: Repository, receiver: Option<Arc<StandIn>>) -> Self {
        Self::with(repository, receiver.map(Receiver::StandIn))
    }

    /// What is on, and then every change of it.
    #[must_use]
    pub fn follow(&self) -> watch::Receiver<Video> {
        self.0.on.subscribe()
    }

    async fn turn(&self) -> Turn<'_> {
        Turn::new(&self.0, self.0.one_at_a_time.lock().await)
    }

    /// The start of the server: the source that was on is on again. When it cannot
    /// be read, [`look_after`](Self::look_after) brings it back.
    ///
    /// Without a hardware encoder its receiver is not started. A pipeline without
    /// one ends with an error at once, the displays try again and again, and that
    /// took a hall down on 2026-05-24 (#333).
    ///
    /// # Errors
    /// The database cannot be read.
    pub async fn restore(&self) -> anyhow::Result<()> {
        let turn = self.turn().await;
        let Some(source) = self.0.repository.get_active_video_source().await? else {
            return Ok(());
        };
        turn.is_on(&source);
        let Some(receiver) = &self.0.receiver else {
            return Ok(());
        };
        let ndi_name = &source.ndi_name;
        if !receiver.has_encoder() {
            warn!(
                %ndi_name,
                "NDI auto-restore skipped: no hardware H264 encoder registered. The source that \
                 was on is not started. Look for a stale GStreamer registry or missing \
                 VAAPI/NVENC packages, then switch it on again in Settings (#333)"
            );
            return Ok(());
        }
        match turn.start(&source).await {
            Ok(_) => info!(%ndi_name, "NDI source restored on startup"),
            Err(err) => warn!(%ndi_name, %err, "NDI source not restored, tried again every 30 s"),
        }
        Ok(())
    }

    /// Every 30 s: a source that is on and is not received is started again, one
    /// that nobody has watched for a minute is parked (#979).
    ///
    /// The encoder is asked for every time, so a computer that finds it later
    /// needs no restart (#443).
    pub async fn look_after(&self) {
        let receiver = self.0.receiver.as_ref();
        let Some(receiver) = receiver.filter(|receiver| receiver.has_encoder()) else {
            return;
        };
        let turn = self.turn().await;
        let source = match turn.source() {
            Some(source) => source,
            // The database is asked too: the start may not have been able to read it.
            None => match self.0.repository.get_active_video_source().await {
                Ok(Some(source)) => source,
                Ok(None) => return,
                Err(err) => {
                    warn!(%err, "the video source that is on cannot be read, tried again in 30 s");
                    return;
                }
            },
        };
        let id = source.id.to_string();
        let Some(pipelines) = receiver.pipelines("NDI reconnect ticker").await else {
            debug!(source_id = %id, "NDI auto-reconnect: receiver busy, looked at again in 30 s");
            return;
        };
        let pipeline = pipelines.iter().find(|(of, _)| *of == id);
        let parked = match pipeline.map(|(_, state)| state) {
            Some(PipelineState::Starting) => return,
            Some(PipelineState::Streaming) => false,
            None if receiver.is_parked(&id) => true,
            Some(PipelineState::Errored(_) | PipelineState::Stopped) | None => {
                if let Ok(Started::Streams) = turn.start(&source).await {
                    debug!(
                        ndi_name = %source.ndi_name,
                        "NDI auto-reconnect: re-activated the source's pipeline"
                    );
                }
                return;
            }
        };
        if pipelines.iter().any(|(of, _)| *of != id) {
            warn!(
                source_id = %id,
                ndi_name = %source.ndi_name,
                "NDI auto-reconnect: a receiver of a source that is not on is stopped (#370)"
            );
            receiver.stop_others(&id).await;
        }
        let parked = parked || receiver.park_if_idle(&id, PARK_AFTER_IDLE).await;
        turn.picture(if parked {
            Picture::Parked
        } else {
            Picture::Comes
        });
    }

    /// The sources to choose from, by name.
    ///
    /// # Errors
    /// The database cannot be read.
    pub async fn list(&self) -> anyhow::Result<Vec<VideoSource>> {
        self.0.repository.list_video_sources().await
    }

    /// # Errors
    /// The name is empty, or the database cannot be written.
    pub async fn add(&self, draft: VideoSourceDraft, actor: &str) -> anyhow::Result<VideoSource> {
        let (repository, by) = (&self.0.repository, SettingsAuditSource::HttpSetter);
        repository.create_video_source(&draft, by, actor).await
    }

    /// A source that is on goes off with it.
    ///
    /// # Errors
    /// There is no such source, or the database cannot be written.
    pub async fn remove(&self, id: VideoSourceId, actor: &str) -> anyhow::Result<()> {
        let (cameras, actor) = (self.clone(), actor.to_string());
        to_the_end(async move {
            let turn = cameras.turn().await;
            let (repository, by) = (&cameras.0.repository, SettingsAuditSource::HttpSetter);
            repository.delete_video_source(id, by, &actor).await?;
            if turn.source().is_some_and(|on| on.id == id) {
                turn.none_is_on();
            }
            if let Some(receiver) = &cameras.0.receiver {
                receiver.stop(&id.to_string()).await;
            }
            Ok(())
        })
        .await
    }

    /// This source goes to the displays, and no other. A sender that is silent is
    /// no error: its picture comes when it starts to send (#448).
    ///
    /// # Errors
    /// There is no such source, the database cannot be written, or the receiver
    /// cannot be started; then the source is on and is tried again every 30 s.
    pub async fn switch_on(&self, id: VideoSourceId, actor: &str) -> anyhow::Result<VideoSource> {
        let (cameras, actor) = (self.clone(), actor.to_string());
        to_the_end(async move {
            let turn = cameras.turn().await;
            let (repository, by) = (&cameras.0.repository, SettingsAuditSource::HttpSetter);
            let source = repository.activate_video_source(id, by, &actor).await?;
            turn.start(&source).await?;
            Ok(source)
        })
        .await
    }

    /// The displays get no video.
    ///
    /// # Errors
    /// The database cannot be written.
    pub async fn switch_off(&self, actor: &str) -> anyhow::Result<()> {
        let (cameras, actor) = (self.clone(), actor.to_string());
        to_the_end(async move {
            let turn = cameras.turn().await;
            let (repository, by) = (&cameras.0.repository, SettingsAuditSource::HttpSetter);
            repository.deactivate_all_video_sources(by, &actor).await?;
            turn.none_is_on();
            if let Some(receiver) = &cameras.0.receiver {
                receiver.stop_all().await;
            }
            Ok(())
        })
        .await
    }
}
