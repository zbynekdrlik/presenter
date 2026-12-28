//! A hall for the tests: its sources, a stand-in for the hardware, and one page
//! that follows what is on.

use std::sync::Arc;

use presenter_core::{LiveEvent, VideoSource, VideoSourceDraft, VideoSourceId};
use presenter_ndi::manager::WhepOp;
use presenter_ndi::StreamProfile;
use presenter_persistence::Repository;
use sea_orm::ConnectionTrait;
use tokio::sync::watch;

use crate::receiver::stand_in::StandIn;
use crate::{told, Cameras, Video};

pub(crate) const CHURCH: &str = "HALL (church)";

pub(crate) struct Hall {
    pub(crate) repository: Repository,
    pub(crate) receiver: Arc<StandIn>,
    pub(crate) cameras: Cameras,
    video: watch::Receiver<Video>,
    page: Option<Video>,
}

impl Hall {
    pub(crate) async fn new() -> Self {
        let repository = Repository::connect_in_memory().await.expect("database");
        let receiver = StandIn::new();
        let cameras = Cameras::on_a_test(repository.clone(), Some(Arc::clone(&receiver)));
        Self {
            repository,
            receiver,
            video: cameras.follow(),
            cameras,
            page: None,
        }
    }

    /// With [`CHURCH`] on. The page was told, and what the receiver was asked for
    /// is read.
    pub(crate) async fn with_a_picture() -> (Self, VideoSource) {
        let mut hall = Self::new().await;
        let church = hall.source(CHURCH).await;
        hall.on(&church).await;
        hall.receiver.asked();
        hall.page_hears();
        (hall, church)
    }

    pub(crate) async fn source(&self, ndi_name: &str) -> VideoSource {
        let draft = VideoSourceDraft::new(ndi_name);
        self.cameras.add(draft, "test").await.expect("a source")
    }

    pub(crate) async fn on(&self, source: &VideoSource) {
        let on = self.cameras.switch_on(source.id, "test").await;
        assert_eq!(on.expect("switched on").id, source.id);
    }

    /// The server starts again with the same database.
    pub(crate) async fn restarted(&mut self) {
        self.starts_again().await.expect("restored");
    }

    /// The server starts while the database cannot say which source is on.
    pub(crate) async fn restarted_without_the_sources(&mut self) {
        self.sql("ALTER TABLE video_sources RENAME TO away").await;
        self.starts_again().await.expect_err("nothing to read");
        self.sql("ALTER TABLE away RENAME TO video_sources").await;
    }

    async fn starts_again(&mut self) -> anyhow::Result<()> {
        self.receiver.is_new();
        let receiver = Some(Arc::clone(&self.receiver));
        self.cameras = Cameras::on_a_test(self.repository.clone(), receiver);
        self.video = self.cameras.follow();
        self.page = None;
        self.cameras.restore().await
    }

    async fn sql(&self, command: &str) {
        let database = self.repository.connection();
        database.execute_unprepared(command).await.expect(command);
    }

    /// What the page is told since the last call of this.
    pub(crate) fn page_hears(&mut self) -> Vec<String> {
        let next = self.video.borrow_and_update().clone();
        let told = told(self.page.as_ref(), &next);
        self.page = Some(next);
        told.iter().map(word).collect()
    }

    /// What a page that opens now is told.
    pub(crate) fn a_new_page_hears(&self) -> Vec<String> {
        let video = self.video.borrow();
        told(None, &video).iter().map(word).collect()
    }

    /// The name of the source the database has as the one that is on.
    pub(crate) async fn stored(&self) -> Option<String> {
        let on = self.repository.get_active_video_source().await;
        on.expect("the source that is on").map(|on| on.ndi_name)
    }

    pub(crate) async fn settings_changed(&self) -> usize {
        let rows = self.repository.list_settings_audit(None, None, None, 1000);
        rows.await.expect("the changes of the settings").len()
    }
}

pub(crate) fn word(told: &LiveEvent) -> String {
    match told {
        LiveEvent::NdiSourceActivated { ndi_name, .. } => format!("on: {ndi_name}"),
        LiveEvent::NdiSourceDeactivated => "off".to_string(),
        LiveEvent::NdiConnectionStatus { status } => status.clone(),
        other => format!("{other:?}"),
    }
}

/// One that is not in a database.
pub(crate) fn a_source(ndi_name: &str, is_active: bool) -> VideoSource {
    let now = chrono::Utc::now();
    VideoSource::new(
        VideoSourceId::new(),
        ndi_name.to_string(),
        is_active,
        now,
        now,
    )
}

/// A display opens the picture.
pub(crate) fn opens() -> WhepOp {
    WhepOp::Post {
        id: None,
        body: b"an offer".to_vec(),
        profile: StreamProfile::Default,
        turn_server: None,
    }
}
