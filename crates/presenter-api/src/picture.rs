//! What a television of the stage says about the camera picture it plays. The
//! picture itself comes by WHEP, the browsers' own exchange, and is not here;
//! neither is `/ndi/ice-servers`, a list the page hands to the browser unread.

use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// The clock the times inside the picture are in (#510).
    ReadClock = Get "/ndi/time" () => Clock;
    /// Every 15 s, for the journal: how the picture runs on which television.
    ReportPicture = Post "/ndi/client-stats" (ask: Picture);
    /// Every 5 s, kept with the connection and shown in `/ndi/snapshot` (#768).
    /// 404: the server has no such connection any more.
    ReportConnection = Post "/ndi/sessions/{session_id}/client-stats" (at: String, ask: Connection);
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clock {
    /// Milliseconds of the pipeline's clock, not of the day.
    pub server_time_ms: f64,
}

/// What the browser does not know is `None`: a 0 is a measured 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    pub source_id: String,
    /// The television, the same word after a restart (its `ndiDisplayId`).
    pub display_id: Option<String>,
    pub codec: Option<String>,
    /// How careful its watchdog is, `default` or `compat`; the picture is the same.
    pub profile: Option<String>,
    /// `1920x1080`: tells the models apart.
    pub screen: Option<String>,
    pub user_agent: Option<String>,
    pub frames_received: Option<f64>,
    pub frames_decoded: Option<f64>,
    pub frames_dropped: Option<f64>,
    /// Decoded pictures a second.
    pub fps: Option<f64>,
    pub freeze_count: Option<f64>,
    pub jitter_buffer_ms: Option<f64>,
    /// The longest time one picture stood on the screen since the last report.
    /// Big beside a good `fps`: the television shows late, it does not decode late.
    pub max_present_gap_ms: Option<f64>,
    /// How many pictures stood longer than 100 ms.
    pub present_gaps_over100: Option<f64>,
    /// Pictures that reached the screen, a second.
    pub presented_fps: Option<f64>,
    /// #509: the browser's `estimatedPlayoutTimestamp`; 0 before the first report of the sender.
    pub estimated_playout_timestamp: Option<f64>,
    /// The time of the browser's own numbers, beside which the one above is judged.
    pub report_timestamp: Option<f64>,
    /// #514: the delay from the server to the screen the television shows; `None` = n/a.
    pub video_latency_ms: Option<f64>,
    pub clock_offset_ms: Option<f64>,
    pub clock_rtt_ms: Option<f64>,
    /// #525: `ffmpeg` = decoded by the processor, else the name of the hardware's decoder.
    pub decoder_implementation: Option<String>,
    pub power_efficient_decoder: Option<bool>,
    /// #1021: only in the one report of a television that connects anew because
    /// it decoded half of the pictures, and says why.
    pub reconnect_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub presented_fps: f64,
    pub max_present_gap_ms: f64,
    pub jitter_buffer_ms: Option<f64>,
    pub frames_decoded: f64,
    pub frames_live: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measured_nothing_is_not_an_unknown() {
        let report = r#"{"sourceId":"src-1","estimatedPlayoutTimestamp":0.0,"clockRttMs":null}"#;
        let read: Picture = serde_json::from_str(report).unwrap();
        assert_eq!(read.estimated_playout_timestamp, Some(0.0));
        assert_eq!((read.clock_rtt_ms, read.fps), (None, None));
    }
}
