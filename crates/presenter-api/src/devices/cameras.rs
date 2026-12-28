//! The NDI sources of the stage displays. The NDI name is a source's only
//! identity (#789).

use presenter_core::{VideoSource, VideoSourceDraft, VideoSourceId};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListCameras = Get "/integrations/video-sources" () => Vec<VideoSource>;
    AddCamera = Post "/integrations/video-sources" (ask: VideoSourceDraft) => VideoSource;
    DeleteCamera = Delete "/integrations/video-sources/{id}" (at: VideoSourceId);
    /// This one goes to the stage, and no other.
    ActivateCamera = Post "/integrations/video-sources/{id}/activate" (at: VideoSourceId) => VideoSource;
    DeactivateCameras = Post "/integrations/video-sources/deactivate" ();
    /// What is in the network, and how each source of the list is doing (#546).
    ReadCameras = Get "/integrations/video-sources/status" () => Cameras;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cameras {
    /// Whether this server can see the NDI network at all.
    pub ndi_available: bool,
    /// The NDI names in the network now.
    pub discovered: Vec<String>,
    pub sources: Vec<CameraStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraStatus {
    pub id: VideoSourceId,
    pub ndi_name: String,
    pub is_active: bool,
    pub state: VideoSourceState,
    /// Why, in the words of the pipeline or of the failed start.
    pub detail: Option<String>,
    /// #925: where the source is, but this server cannot connect to; only with
    /// [`VideoSourceState::Unreachable`].
    pub unreachable_address: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoSourceState {
    /// This server has no NDI SDK, so it cannot see the network at all. We say so —
    /// we never claim a source is missing from a network we cannot look at.
    Unknown,
    /// The mapped name is NOT on the network: the sending machine is off, or its
    /// NDI output is off, or the name was renamed.
    NotFound,
    /// On the network, but the operator has not activated it.
    Ready,
    /// Activated, pipeline still coming up.
    Connecting,
    /// On the network AND activated — but no frames are arriving. The broadcaster is
    /// silent (#448), or the pipeline stopped/errored.
    NotBroadcasting,
    /// On the network at an address the finder reports, activated, and silent for a
    /// whole reconnect cycle (#925): this server most likely cannot connect to that
    /// address (SNV: the sender's Dante address). The Settings row names the address.
    Unreachable,
    /// Activated, but no stage screen watches it, so its receiver is parked and
    /// no video is pulled (#979). The first screen that opens it starts it again.
    Parked,
    /// Activated, and this server could not start receiving it: no encoder, a broken
    /// pipeline. The fault is here and not at the sender; the words are in `detail`.
    Failed,
    /// Activated and streaming. Video is flowing.
    Live,
}

impl VideoSourceState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::NotFound => "not-found",
            Self::Ready => "ready",
            Self::Connecting => "connecting",
            Self::NotBroadcasting => "not-broadcasting",
            Self::Unreachable => "unreachable",
            Self::Failed => "failed",
            Self::Parked => "parked",
            Self::Live => "live",
        }
    }
}
