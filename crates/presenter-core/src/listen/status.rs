//! `GET /listen/status`: the Dante device, what each microphone receives, the
//! recorder and the transcription. Counters only grow; a person reads them before
//! and after a service and compares.

use crate::listen::mics::Mic;
use crate::listen::recorder::RecorderStatus;
use crate::listen::transcription::TranscriptionStatus;
use serde::{Deserialize, Serialize};

/// The Dante device's life cycle (#852, #933): Presenter's own `dlink` device
/// with the four fixed RX channels `mic 1` … `mic 4`, always on while the box
/// names a Dante interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DanteState {
    /// The receiver was never started (validate mode, tests).
    #[default]
    NotStarted,
    /// The box names no Dante interface: no device and no microphones (dev, CI).
    NoInterface,
    Running,
    /// Starting failed or the device ended; retried with a growing pause.
    Retrying,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanteStatus {
    pub state: DanteState,
    /// The device's name in Dante Controller.
    pub device: Option<String>,
    /// The network interface it runs on.
    pub interface: Option<String>,
    /// Slovak, for the operator.
    pub error: Option<String>,
}

/// One microphone's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicState {
    /// Nothing heard since the server started.
    Waiting,
    Receiving,
    /// Nothing for 3 s ("žiadny zvuk", C-S1).
    NoAudio,
}

/// One microphone. The device hands over a piece of sound ("packet") every 20 ms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStatus {
    #[serde(flatten)]
    pub mic: Mic,
    pub state: MicState,
    /// What the channel is subscribed to, `channel@device`, with Dante's word on it.
    pub sender: Option<String>,
    pub packets: u64,
    pub packets_per_sec: f32,
    pub last_packet_age_ms: Option<u64>,
    /// Stretches of up to 1 s the device skipped, heard as silence.
    pub lost_packets: u64,
    /// Longer ones, and new starts of the device's clock: nothing was put in.
    pub resyncs: u64,
    /// 100 ms frames of 16 kHz produced.
    pub frames_out: u64,
    /// The last frame's RMS level; only while receiving.
    pub level_dbfs: Option<f32>,
    pub voiced: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenStatus {
    pub dante: DanteStatus,
    pub mics: Vec<MicStatus>,
    /// The recorder (#852 C1b): the per-day toggle, the folder, each mic's file.
    pub recorder: RecorderStatus,
    /// The live transcript (#852 C3).
    pub transcription: TranscriptionStatus,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_status_wire_shape_is_exact() {
        let status = ListenStatus {
            dante: DanteStatus {
                state: DanteState::Running,
                device: Some("presenter-listen".into()),
                interface: Some("enp2s0.70".into()),
                error: None,
            },
            mics: vec![MicStatus {
                mic: crate::listen::mics::fixed_mics().remove(0),
                state: MicState::NoAudio,
                sender: Some("Mic 1@stagebox-1 (prijíma)".into()),
                packets: 936,
                packets_per_sec: 0.0,
                last_packet_age_ms: Some(3_200),
                lost_packets: 1,
                resyncs: 0,
                frames_out: 49,
                level_dbfs: None,
                voiced: false,
            }],
            recorder: RecorderStatus::default(),
            transcription: TranscriptionStatus::default(),
        };
        let wire = serde_json::to_value(&status).unwrap();
        assert_eq!(
            wire,
            json!({
                "dante": {"state": "running", "device": "presenter-listen",
                    "interface": "enp2s0.70", "error": null},
                "mics": [{
                    "id": "dante-mic-1", "name": "Dante mic 1", "channel": "mic 1",
                    "state": "no_audio", "sender": "Mic 1@stagebox-1 (prijíma)",
                    "packets": 936, "packetsPerSec": 0.0, "lastPacketAgeMs": 3200,
                    "lostPackets": 1, "resyncs": 0, "framesOut": 49,
                    "levelDbfs": null, "voiced": false
                }],
                "recorder": {"enabled": false, "enabledFor": null, "root": "", "mics": []},
                "transcription": {"keyConfigured": false, "model": "",
                    "setting": {"enabled": false, "dailyCapMinutes": 240},
                    "mode": "auto", "mics": []}
            })
        );
        let back: ListenStatus = serde_json::from_value(wire).unwrap();
        assert_eq!(back, status);
        let word = |state| serde_json::to_value(state).unwrap();
        assert_eq!(word(DanteState::NoInterface), json!("no_interface"));
        assert_eq!(word(DanteState::NotStarted), json!("not_started"));
    }
}
