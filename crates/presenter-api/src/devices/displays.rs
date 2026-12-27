//! The televisions of the stage: Presenter keeps its stage page open on them.

use chrono::{DateTime, Utc};
use presenter_core::{AndroidStageDisplayId, DEFAULT_ADB_PORT};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListDisplays = Get "/integrations/android-stage/displays" () => Vec<Display>;
    AddDisplay = Post "/integrations/android-stage/displays" (ask: DisplayDraft) => Display;
    EditDisplay = Put "/integrations/android-stage/displays/{id}" (at: AndroidStageDisplayId, ask: DisplayDraft) => Display;
    DeleteDisplay = Delete "/integrations/android-stage/displays/{id}" (at: AndroidStageDisplayId);
    /// Open the stage page on it now, whatever it shows.
    LaunchDisplay = Post "/integrations/android-stage/displays/{id}/launch-now" (at: AndroidStageDisplayId);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub id: AndroidStageDisplayId,
    pub label: String,
    pub host: String,
    pub port: u16,
    pub launch_component: String,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub status: AndroidStageDisplayStatusSnapshot,
    /// #1062: a display is bound to this row, which then follows its address.
    pub device_bound: bool,
    /// #1062: where and when the bound display last announced itself.
    pub announced_host: Option<String>,
    pub announced_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayDraft {
    pub label: String,
    pub host: String,
    #[serde(default = "adb_port")]
    pub port: u16,
    /// What is opened on it. None = as it is, on a new one our stage app (#879).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_component: Option<String>,
    #[serde(default = "enabled")]
    pub is_enabled: bool,
}

const fn adb_port() -> u16 {
    DEFAULT_ADB_PORT
}

const fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AndroidStageDisplayState {
    Disabled,
    Connecting,
    Launching,
    Running,
    Error,
}

impl AndroidStageDisplayState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Connecting => "connecting",
            Self::Launching => "launching",
            Self::Running => "running",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidStageDisplayStatusSnapshot {
    pub state: AndroidStageDisplayState,
    pub last_attempt: Option<DateTime<Utc>>,
    pub last_success: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl AndroidStageDisplayStatusSnapshot {
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            state: AndroidStageDisplayState::Disabled,
            last_attempt: None,
            last_success: None,
            last_error: None,
        }
    }
}
