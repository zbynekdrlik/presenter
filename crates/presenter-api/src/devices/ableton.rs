//! Ableton: its notes switch the slides (OSC), AbleSet says which song plays.

use chrono::{DateTime, Utc};
use presenter_core::{
    AbleSetSettings, AbleSetSettingsDraft, AbleSetStatusSnapshot, OscSettings, OscSettingsDraft,
    VelocityMode,
};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ReadNotes = Get "/integrations/osc/settings" () => OscSettings;
    SetNotes = Put "/integrations/osc/settings" (ask: OscSettingsDraft) => OscSettings;
    /// Whether it listens, and the last note that came.
    ReadLastNote = Get "/integrations/osc/status" () => OscStatusSnapshot;
    ReadAbleSet = Get "/integrations/ableset/settings" () => AbleSetSettings;
    SetAbleSet = Put "/integrations/ableset/settings" (ask: AbleSetSettingsDraft) => AbleSetSettings;
    /// The song AbleSet plays, and how sure Presenter is of it.
    ReadSongPlayed = Get "/integrations/ableset/status" () => AbleSetStatusSnapshot;
    /// Whether the operator's page goes to the song that plays.
    FollowSong = Post "/integrations/ableset/follow" (ask: Follow) => AbleSetStatusSnapshot;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Follow {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OscStatusSnapshot {
    pub enabled: bool,
    pub listening: bool,
    pub listen_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_port: Option<u16>,
    #[serde(default)]
    pub address_pattern: String,
    #[serde(default)]
    pub velocity_mode: VelocityMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_note: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_velocity: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}
