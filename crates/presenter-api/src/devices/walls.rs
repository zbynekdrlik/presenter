//! Resolume Arena: the web servers Presenter writes the walls' texts to.

use chrono::{DateTime, Utc};
use presenter_core::{ResolumeHostDraft, ResolumeHostId};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListWalls = Get "/integrations/resolume/hosts" () => Vec<Wall>;
    AddWall = Post "/integrations/resolume/hosts" (ask: ResolumeHostDraft) => Wall;
    EditWall = Put "/integrations/resolume/hosts/{id}" (at: ResolumeHostId, ask: ResolumeHostDraft) => Wall;
    DeleteWall = Delete "/integrations/resolume/hosts/{id}" (at: ResolumeHostId);
    TestWall = Post "/integrations/resolume/hosts/{id}/test" (at: ResolumeHostId) => TestConnectionResult;
    /// Read the composition of the Arena again, after its clips were edited (#808).
    ReloadClips = Post "/integrations/resolume/hosts/{id}/refresh-mapping" (at: ResolumeHostId) => MappingRefreshResult;
    /// How each wall is connected; the header asks every few seconds.
    ReadWalls = Get "/integrations/resolume/status" () => Vec<WallStatus>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wall {
    pub id: ResolumeHostId,
    pub label: String,
    pub host: String,
    pub port: u16,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub status: ResolumeConnectionSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolumeConnectionState {
    Disabled,
    Connecting,
    Connected,
    Error,
}

impl ResolumeConnectionState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Error => "error",
        }
    }
}

/// Why a wall does not answer (#563c).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolumeErrorKind {
    Timeout,
    /// The computer answers, but nothing listens on the port: Resolume is
    /// starting, or the port is a wrong one.
    ConnectRefused,
    /// Any other failure to connect (DNS, no way to the network).
    ConnectOther,
    /// The other side closed the connection in the middle of a request.
    Reset,
    /// It answered, but with a wrong status or an unreadable body.
    Other,
}

impl ResolumeErrorKind {
    pub fn words(self) -> &'static str {
        match self {
            Self::Timeout => "vypršal čas",
            Self::ConnectRefused => "spojenie odmietnuté",
            Self::ConnectOther => "nedá sa pripojiť",
            Self::Reset => "spojenie prerušené",
            Self::Other => "požiadavka zlyhala",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolumeConnectionSnapshot {
    pub state: ResolumeConnectionState,
    pub last_success: Option<DateTime<Utc>>,
    pub last_latency_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_kind: Option<ResolumeErrorKind>,
    pub consecutive_failures: u32,
    pub last_attempt: Option<DateTime<Utc>>,
    pub error_since: Option<DateTime<Utc>>,
    /// #563d: when the next attempt may come, while it waits after a failure.
    /// A moment, not "seconds left", so [`Self::next_retry_in_secs`] is right
    /// whenever it is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_retry_at: Option<DateTime<Utc>>,
    /// #564: the port Resolume was found on when it is not the one that is
    /// set. None = the set one is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_port: Option<u16>,
    /// #563g/h: the clips the composition lacks (`#timer`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_clips: Vec<String>,
}

impl ResolumeConnectionSnapshot {
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            state: ResolumeConnectionState::Disabled,
            last_success: None,
            last_latency_ms: None,
            last_error: None,
            last_error_kind: None,
            consecutive_failures: 0,
            last_attempt: None,
            error_since: None,
            next_retry_at: None,
            active_port: None,
            missing_clips: Vec::new(),
        }
    }

    /// Never negative: an attempt that is due comes in 0 seconds.
    #[must_use]
    pub fn next_retry_in_secs(&self, now: DateTime<Utc>) -> Option<i64> {
        self.next_retry_at.map(|at| (at - now).num_seconds().max(0))
    }
}

/// The seconds are counted by the server: a page never compares its own clock
/// with the server's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallStatus {
    pub host_id: ResolumeHostId,
    pub label: String,
    pub is_enabled: bool,
    pub configured_port: u16,
    /// The port it answers at when that is another one.
    pub active_port: Option<u16>,
    pub state: ResolumeConnectionState,
    pub last_success: Option<DateTime<Utc>>,
    pub last_latency_ms: Option<f64>,
    pub last_error: Option<String>,
    pub last_error_kind: Option<ResolumeErrorKind>,
    pub consecutive_failures: u32,
    pub next_retry_in_secs: Option<i64>,
    pub failing_for_secs: Option<i64>,
    pub missing_clips: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionResult {
    pub success: bool,
    pub latency_ms: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingRefreshResult {
    pub success: bool,
    /// The clips the composition lacks (`#timer`).
    pub missing_clips: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
