use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::stage_client::{NdiVideoDiag, StageClientSnapshot};
use crate::{BibleBroadcast, BibleSlideOutput, StageDisplaySnapshot, TimersOverview};

/// How the part that owns something tells the open pages that it changed.
pub type Tell = Arc<dyn Fn(LiveEvent) + Send + Sync>;

/// Events broadcast over the `/live/ws` WebSocket to all connected clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum LiveEvent {
    Timers {
        overview: TimersOverview,
    },
    Stage {
        snapshot: StageDisplaySnapshot,
    },
    Heartbeat {
        id: Uuid,
        timestamp: DateTime<Utc>,
    },
    StageConnection {
        snapshot: StageClientSnapshot,
    },
    /// Every display known to the server, told once to a page that opens: what
    /// is not in it is gone.
    StageConnections {
        items: Vec<StageClientSnapshot>,
    },
    Bible {
        broadcast: BibleBroadcast,
    },
    /// Single-source-of-truth Bible slide event.
    BibleSlide {
        output: BibleSlideOutput,
    },
    BibleCleared,
    StageLayout {
        code: String,
    },
    BroadcastLive {
        enabled: bool,
    },
    /// #799: the API stage layouts' text mode changed (original /
    /// translation / both). Operator surfaces update their picker from it;
    /// stage displays read the mode from the republished api snapshot
    /// (`StageDisplaySnapshot::text_mode`), so a reconnect resync covers it.
    StageTextMode {
        mode: crate::StageTextMode,
    },
    /// Bible presentation slides changed (content edit, add, delete, reorder).
    BibleSlidesChanged {
        presentation_id: String,
    },
    /// #789: the NDI name is the source's only identity — no separate label.
    NdiSourceActivated {
        source_id: String,
        ndi_name: String,
    },
    NdiSourceDeactivated,
    NdiConnectionStatus {
        status: String,
    },
    /// Stream-graphics show-state for one output (epic #718, ADR 0009 §6).
    /// Fired on every ACTIVATION change (base set/clear, overlay on/off/clear)
    /// — a lightweight "apply directly" event. Activation does NOT bump
    /// `config_revision` (`.claude/rules/stream-graphics.md`), so a client
    /// applies this in place; it refetches the full def only when
    /// `config_revision` advances (see `StreamConfigChanged`).
    StreamState {
        output: String,
        active_scene_id: Option<i64>,
        active_overlay_ids: Vec<i64>,
        config_revision: u64,
    },
    /// Stream-graphics CONFIG change for one output (epic #718, ADR 0009 §6).
    /// Fired on every config write (output / scene / element create / rename /
    /// patch / delete + scene reorder) — all of which bump `config_revision`.
    /// The client refetches `GET /stream/api/outputs/{slug}/def` in response.
    StreamConfigChanged {
        output: String,
        config_revision: u64,
    },
    /// Lower-third nameplate ACTIVATION for one output (#779). Fired when a plate
    /// is shown, swapped, or hidden. `active: None` = nothing on air (hide /
    /// auto-hide). Applied inline (activation-class, like `StreamState`); it does
    /// NOT bump `config_revision`. The resolved texts travel WITH the event so the
    /// output page needs no lookup.
    StreamNameplate {
        output: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active: Option<crate::stream::ActiveNameplate>,
    },
    /// The lower-third nameplate LIST changed for one output (#779) — a plate was
    /// added / edited / deleted / reordered. Prompts the editor + Companion to
    /// refetch the plate list (the choices + variables + presets). Distinct from
    /// `StreamNameplate` (which is show-state) and from `StreamConfigChanged`
    /// (the element/scene def).
    StreamNameplatesChanged {
        output: String,
    },
    /// #1022: the preset list or the active preset changed (create / rename /
    /// delete / switch). The editor reloads its preset bar, Companion its
    /// catalog. A switch ALSO publishes
    /// `StreamConfigChanged` + `StreamState` for every output.
    StreamPresetsChanged {
        active_preset_id: Option<i64>,
    },
    /// #852 šepkár tips: the FULL active list for the interpreter page (newest
    /// first, at most `TIP_LIVE_LIST_CAP`), published after every create /
    /// dismiss / restore / dismiss-all and when midnight or the 4 h window
    /// changed it. Full-list semantics: a client that keeps only the latest
    /// event never loses a tip.
    InterpreterTips {
        service_date: String,
        tips: Vec<crate::interpreter_tips::TipDto>,
    },
    /// #852 C4 verse suggestions: the FULL current list (newest first, at
    /// most `MAX_SUGGESTIONS`), published after every detection that changed
    /// it, an expiry and a show that marked a card. Full-list semantics like
    /// `InterpreterTips`: the latest event is the whole state.
    BibleSuggestions {
        items: Vec<crate::listen::detect::suggestions::SuggestionDto>,
    },
    /// #1042: the Bible places the GUEST named, for the interpreter's screen
    /// — the FULL list (newest first, at most `MAX_PLACES`), published on
    /// every change (a new or refined place, an open sentence's guess, a
    /// translation named, an expiry). Full-list semantics.
    InterpreterPlaces {
        items: Vec<crate::listen::places::PlaceDto>,
    },
    /// #1043: who needs the live transcript — the operators with AI tips on
    /// today, the open interpreter screens, and whether it runs. Published
    /// on every change, the midnight reset of every switch included.
    TranscriptionDemand {
        demand: crate::listen::ai_tips::TranscriptionDemand,
    },
    /// #1009: the wall's newest change, right after its `Bible` + `BibleSlide`
    /// or `BibleCleared`: when it was made, by the server's own clock, and
    /// the tap that made it (`None` for every other source). The tablet
    /// proves with it which of its taps are newer.
    BibleWall {
        wall: crate::bible::wall_tap::WallState,
    },
}

/// Messages sent from a WebSocket client to the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InboundMessage {
    StagePresence {
        client_id: String,
        layout_code: String,
        /// #732 diagnostics: `navigator.userAgent` of the connecting TV
        /// WebView, sent on connect. Additive + optional — an old client
        /// omits it and the server records `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_agent: Option<String>,
    },
    StageHeartbeatAck {
        client_id: String,
        #[serde(default)]
        heartbeat_id: Option<String>,
        /// #732 diagnostics: the NDI `<video>` state snapshot at this
        /// heartbeat. Additive + optional — the heartbeat cadence carrier
        /// for the diagnostics snapshot (`StageDiag` carries the on-change
        /// pushes between heartbeats). Omitted on the wire when absent
        /// (non-NDI layouts) so a heartbeat carries no `null` bloat.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ndi_video: Option<NdiVideoDiag>,
        /// #797: the layout the stage page currently DISPLAYS
        /// (`body[data-layout-code]`), sent on every heartbeat for every
        /// layout (diag frames exist only while an NDI video is mounted).
        /// Additive + optional — an old client omits it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout_code: Option<String>,
    },
    /// #732 diagnostics: an out-of-band NDI `<video>` state snapshot pushed
    /// immediately on a change of paused/error/cover between heartbeats. A
    /// server that predates the diagnostics protocol deserializes this as
    /// `Unknown` (via `#[serde(other)]`) and ignores it.
    StageDiag {
        client_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ndi_video: Option<NdiVideoDiag>,
    },
    StageDisconnect {
        client_id: String,
    },
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stream_state_wire_shape_is_exact() {
        let event = LiveEvent::StreamState {
            output: "stream".to_string(),
            active_scene_id: Some(7),
            active_overlay_ids: vec![3, 5],
            config_revision: 12,
        };
        // The LiveEvent enum is `tag = "type"`, snake_case — the variant tag
        // is `stream_state`, the fields flat.
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({
                "type": "stream_state",
                "output": "stream",
                "active_scene_id": 7,
                "active_overlay_ids": [3, 5],
                "config_revision": 12
            })
        );
    }

    #[test]
    fn stream_state_with_no_base_round_trips() {
        let event = LiveEvent::StreamState {
            output: "stream".to_string(),
            active_scene_id: None,
            active_overlay_ids: vec![],
            config_revision: 0,
        };
        let wire = serde_json::to_string(&event).unwrap();
        let back: LiveEvent = serde_json::from_str(&wire).unwrap();
        match back {
            LiveEvent::StreamState {
                output,
                active_scene_id,
                active_overlay_ids,
                config_revision,
            } => {
                assert_eq!(output, "stream");
                assert_eq!(active_scene_id, None);
                assert!(active_overlay_ids.is_empty());
                assert_eq!(config_revision, 0);
            }
            other => panic!("expected StreamState, got {other:?}"),
        }
    }

    #[test]
    fn stream_config_changed_wire_shape_is_exact() {
        let event = LiveEvent::StreamConfigChanged {
            output: "stream".to_string(),
            config_revision: 42,
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({
                "type": "stream_config_changed",
                "output": "stream",
                "config_revision": 42
            })
        );
        // Round-trips back to the same variant.
        let back: LiveEvent =
            serde_json::from_value(serde_json::to_value(&event).unwrap()).unwrap();
        assert!(matches!(
            back,
            LiveEvent::StreamConfigChanged {
                config_revision: 42,
                ..
            }
        ));
    }

    #[test]
    fn stream_nameplate_active_wire_shape_and_round_trip() {
        let event = LiveEvent::StreamNameplate {
            output: "stream".to_string(),
            active: Some(crate::stream::ActiveNameplate {
                source: crate::stream::NameplateSource::Person,
                nameplate_id: Some(7),
                primary: "Ján Novák".to_string(),
                secondary: "pastor".to_string(),
                seq: 4,
            }),
        };
        let v = serde_json::to_value(&event).unwrap();
        assert_eq!(v["type"], json!("stream_nameplate"));
        assert_eq!(v["output"], json!("stream"));
        assert_eq!(v["active"]["source"], json!("person"));
        assert_eq!(v["active"]["nameplateId"], json!(7));
        assert_eq!(v["active"]["primary"], json!("Ján Novák"));
        let back: LiveEvent = serde_json::from_value(v).unwrap();
        assert!(matches!(
            back,
            LiveEvent::StreamNameplate {
                active: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn stream_nameplate_hide_omits_active() {
        let event = LiveEvent::StreamNameplate {
            output: "stream".to_string(),
            active: None,
        };
        let v = serde_json::to_value(&event).unwrap();
        assert_eq!(v["type"], json!("stream_nameplate"));
        assert!(v.get("active").is_none());
        let back: LiveEvent = serde_json::from_value(v).unwrap();
        assert!(matches!(
            back,
            LiveEvent::StreamNameplate { active: None, .. }
        ));
    }

    #[test]
    fn stream_nameplates_changed_wire_shape() {
        let event = LiveEvent::StreamNameplatesChanged {
            output: "stream".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({ "type": "stream_nameplates_changed", "output": "stream" })
        );
    }

    #[test]
    fn interpreter_tips_wire_shape_is_exact() {
        use crate::interpreter_tips::TipDto;
        let created_at = DateTime::parse_from_rfc3339("2026-10-18T17:42:05Z")
            .unwrap()
            .with_timezone(&Utc);
        let event = LiveEvent::InterpreterTips {
            service_date: "2026-10-18".to_string(),
            tips: vec![TipDto {
                id: 17,
                service_date: "2026-10-18".to_string(),
                source_term: Some("atonement".to_string()),
                target_term: Some("zmierenie".to_string()),
                note: None,
                sender_name: "Peter".to_string(),
                created_at,
                dismissed_at: None,
            }],
        };
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(
            wire,
            json!({
                "type": "interpreter_tips",
                "service_date": "2026-10-18",
                "tips": [{
                    "id": 17, "serviceDate": "2026-10-18", "sourceTerm": "atonement",
                    "targetTerm": "zmierenie", "note": null, "senderName": "Peter",
                    "createdAt": "2026-10-18T17:42:05Z", "dismissedAt": null
                }]
            })
        );
        let back: LiveEvent = serde_json::from_value(wire).unwrap();
        assert!(matches!(back, LiveEvent::InterpreterTips { ref tips, .. } if tips.len() == 1));
    }
}
