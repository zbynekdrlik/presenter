//! #1092 (Requested by dcontroller#294): the rig-service contract v2 status,
//! `GET /api/status` (`dcontroller/docs/rig-service-contract.md`).
//!
//! dcontroller's venue readiness takes each thing's verdict from its own
//! project's status and never judges it itself. Presenter's verdict for each
//! stage TV lives INSIDE this one status (dcontroller's service id is
//! `host:port`, the read is always `/api/status`): `stage_displays.<page id>`,
//! keyed by the TV page's persistent `client_id` (#1062 binding = its
//! `/stage/connections` id), read by an event set as
//! `pointer /stage_displays/<id>/health`, `equals "ok"`. Presenter's own
//! `health` stays its own: a TV off between events must not paint it red.
//! No new probe: the tracker, the selected layout and the launcher's last
//! adb read are what the server already holds. `links` names the NDI source
//! the TVs play (#1143) and the LED walls; `walls` holds the verdict for each
//! wall (#1148).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use axum::{extract::State, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tracing::{info, instrument, warn};
use uuid::Uuid;

use super::{AppError, VERSION};
use crate::failure_streak::FailureStreak;
use crate::state::{AppState, VideoSourceStatusEntry};
use presenter_api::devices::displays::{
    AndroidStageDisplayState, AndroidStageDisplayStatusSnapshot,
};
use presenter_core::{
    judge_display, wants_video, AndroidStageDisplay, AndroidStageDisplayId, DisplayReading,
    DisplayVerdict, LauncherReading, ResolumeHost, StageClientSnapshot,
};

mod links;
mod walls;

/// The machine identity file mediabox writes on the boxes it sets up
/// (contract §2). Elsewhere it is absent and `machine` is left out (§7).
const MACHINE_FILE: &str = "/etc/mediabox/machine.json";

/// One id per server start (contract §1 `run_id`).
static RUN_ID: LazyLock<String> = LazyLock::new(|| Uuid::new_v4().to_string());

/// Read once per process: root writes it when the box is set up, and a
/// polled route must not WARN about a bad file on every read.
static MACHINE: OnceCell<Option<Machine>> = OnceCell::const_new();

/// Failed reads of the Settings rows in a row: dcontroller polls this route
/// every round, so a broken database must not say it on every read.
static READ_FAILURES: FailureStreak = FailureStreak::new();

/// The contract's wire is snake_case (`run_id`, `latency_ms`), unlike our camelCase API.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct RigStatus {
    app: &'static str,
    version: &'static str,
    run_id: String,
    contract: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    machine: Option<Machine>,
    state: &'static str,
    switchable: bool,
    health: &'static str,
    problems: Vec<String>,
    stage_displays: BTreeMap<String, StageDisplayStatus>,
    walls: BTreeMap<String, walls::WallStatus>,
    links: Vec<links::RigLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Machine {
    name: String,
    #[serde(default)]
    addresses: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct StageDisplayStatus {
    label: String,
    enabled: bool,
    health: &'static str,
    problems: Vec<String>,
    connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<String>,
    selected_layout: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    video: Option<VideoStatus>,
    launcher: LauncherStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct VideoStatus {
    flowing: bool,
    last_frame_age_ms: Option<f64>,
    frames_decoded: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct LauncherStatus {
    state: AndroidStageDisplayState,
    last_success: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

#[instrument(skip_all)]
pub(super) async fn rig_status(State(state): State<AppState>) -> Result<Json<RigStatus>, AppError> {
    let now = Utc::now();
    let Rows {
        displays,
        sources,
        hosts,
    } = read_rows(&state).await?;
    let statuses = state.android_stage_status_snapshot().await;
    let connections = state.stage_connections_snapshot().await;
    let selected = state.stage_layout_code().await;
    let watched = connections.iter().any(|page| wants_video(page, now));
    let snapshots = state.resolume_status_snapshot().await;
    let mut links = links::ndi_links(&sources, watched);
    links.extend(walls::wall_links(&hosts, &snapshots, now));
    Ok(Json(RigStatus {
        app: "presenter",
        version: VERSION,
        run_id: RUN_ID.clone(),
        contract: 2,
        machine: machine().await,
        state: "on",
        switchable: false,
        health: "ok",
        problems: Vec::new(),
        stage_displays: stage_displays(displays, &statuses, &connections, &selected, now),
        walls: walls::walls(&hosts, &snapshots, now),
        links,
    }))
}

/// What of Settings the status speaks of.
struct Rows {
    displays: Vec<AndroidStageDisplay>,
    sources: Vec<VideoSourceStatusEntry>,
    hosts: Vec<ResolumeHost>,
}

async fn read_rows(state: &AppState) -> Result<Rows, AppError> {
    let read = async {
        anyhow::Ok(Rows {
            displays: state.list_android_stage_displays().await?,
            sources: state.video_source_status().await?.sources,
            hosts: state.list_resolume_hosts().await?,
        })
    };
    match read.await {
        Ok(rows) => {
            if let Some(failed) = READ_FAILURES.recovered() {
                info!(failed, "rig status: the Settings rows read again (#1092)");
            }
            Ok(rows)
        }
        Err(err) => {
            if let Some(streak) = READ_FAILURES.failed() {
                warn!(%err, streak, "rig status: reading the Settings rows failed (#1092)");
            }
            Err(err.into())
        }
    }
}

/// The machine identity, read on the blocking pool once. Only a finished
/// read is kept: a read that did not finish is tried again next time (the
/// read cannot panic, so that is only a runtime shutting down: no gate). A
/// file that appears later is seen after a restart.
async fn machine() -> Option<Machine> {
    let read = MACHINE
        .get_or_try_init(|| async {
            tokio::task::spawn_blocking(|| read_machine(Path::new(MACHINE_FILE))).await
        })
        .await;
    match read {
        Ok(machine) => machine.clone(),
        Err(err) => {
            warn!(%err, "machine identity file read did not finish (#1092)");
            None
        }
    }
}

/// One entry per Android stage display row, keyed by its bound page id; a
/// row no page has bound (or a second row naming the same page) by
/// `row-<row id>`. The rows that are on take their page key first: an old
/// row switched off must not hide the live TV from dcontroller's pointer.
fn stage_displays(
    mut displays: Vec<AndroidStageDisplay>,
    statuses: &HashMap<AndroidStageDisplayId, AndroidStageDisplayStatusSnapshot>,
    connections: &[StageClientSnapshot],
    selected: &str,
    now: DateTime<Utc>,
) -> BTreeMap<String, StageDisplayStatus> {
    displays.sort_by_key(|display| !display.is_enabled);
    let mut entries = BTreeMap::new();
    for display in displays {
        let launcher = statuses
            .get(&display.id)
            .cloned()
            .unwrap_or_else(AndroidStageDisplayStatusSnapshot::disabled);
        let connection = display.device_id.as_deref().and_then(|page| {
            connections
                .iter()
                .find(|connection| connection.id.to_string().eq_ignore_ascii_case(page))
        });
        let verdict = judge_display(&DisplayReading {
            enabled: display.is_enabled,
            bound: display.device_id.is_some(),
            connection,
            selected_layout: selected,
            launcher: LauncherReading {
                running: launcher.state == AndroidStageDisplayState::Running,
                last_success: launcher.last_success,
                last_error: launcher.last_error.as_deref(),
            },
            now,
        });
        let key = match &display.device_id {
            Some(page) if !entries.contains_key(page) => page.clone(),
            _ => format!("row-{}", display.id),
        };
        entries.insert(key, entry(display, launcher, verdict, selected));
    }
    entries
}

fn entry(
    display: AndroidStageDisplay,
    launcher: AndroidStageDisplayStatusSnapshot,
    verdict: DisplayVerdict,
    selected: &str,
) -> StageDisplayStatus {
    StageDisplayStatus {
        label: display.label,
        enabled: display.is_enabled,
        health: if verdict.ok { "ok" } else { "bad" },
        problems: verdict.problems,
        connected: verdict.connected,
        layout: verdict.layout,
        selected_layout: selected.to_string(),
        video: verdict.video.map(|video| VideoStatus {
            flowing: video.flowing,
            last_frame_age_ms: video.last_frame_age_ms,
            frames_decoded: video.frames_decoded,
        }),
        launcher: LauncherStatus {
            state: launcher.state,
            last_success: launcher.last_success,
            last_error: launcher.last_error,
        },
    }
}

/// The machine identity file, or `None` when there is none; a file that is
/// there but unreadable is said once (the read is cached).
fn read_machine(path: &Path) -> Option<Machine> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            warn!(path = %path.display(), %err, "machine identity file unreadable (#1092)");
            return None;
        }
    };
    match serde_json::from_str::<Machine>(&text) {
        Ok(machine) if !machine.name.trim().is_empty() => Some(machine),
        Ok(_) => {
            warn!(path = %path.display(), "machine identity file has no name (#1092)");
            None
        }
        Err(err) => {
            warn!(path = %path.display(), %err, "machine identity file is not valid JSON (#1092)");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::asked::raw;
    use axum::http::{Method, StatusCode};
    use presenter_core::{AndroidStageDisplayDraft, NdiVideoDiag, ResolumeHostDraft};
    use presenter_persistence::{AndroidStageAnnounce, SettingsAuditSource};
    use serde_json::Value;

    pub(super) async fn read_status(state: &AppState) -> Value {
        let (status, rig) = raw(state, Method::GET, "/api/status", None).await;
        assert_eq!(status, StatusCode::OK);
        rig
    }

    async fn add_display(state: &AppState, label: &str, page: Option<Uuid>) -> AndroidStageDisplay {
        add_row(state, label, true, page).await
    }

    async fn add_row(
        state: &AppState,
        label: &str,
        enabled: bool,
        page: Option<Uuid>,
    ) -> AndroidStageDisplay {
        let repository = state.repository();
        let mut draft =
            AndroidStageDisplayDraft::new(label.to_string(), format!("{label}.invalid"));
        draft.is_enabled = enabled;
        let display = repository
            .create_android_stage_display(&draft, SettingsAuditSource::HttpSetter, "test")
            .await
            .unwrap();
        let Some(page) = page else { return display };
        repository
            .record_android_stage_announce(
                display.id,
                &AndroidStageAnnounce {
                    expected_host: display.host.clone(),
                    expected_device_id: None,
                    bind: Some(page.to_string()),
                    new_host: None,
                    announced_host: "192.0.2.10".to_string(),
                    announced_at: Utc::now(),
                },
                "test",
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_status_speaks_contract_two_and_keeps_its_run_id() {
        let state = AppState::in_memory().await.unwrap();
        let first = read_status(&state).await;
        assert_eq!(first["app"], "presenter");
        assert_eq!(first["version"], VERSION);
        assert_eq!(first["contract"], 2);
        assert_eq!(first["state"], "on");
        assert_eq!(first["switchable"], false);
        // The seeded Stage SD rows have no page bound: each is bad, presenter is not.
        let displays = first["stage_displays"].as_object().unwrap();
        assert!(!displays.is_empty());
        assert!(displays
            .iter()
            .all(|(key, tv)| key.starts_with("row-") && tv["health"] == "bad"));
        assert_eq!(first["health"], "ok");
        assert_eq!(first["problems"], serde_json::json!([]));
        let run_id = first["run_id"].as_str().unwrap();
        assert!(Uuid::parse_str(run_id).is_ok(), "{run_id}");
        assert_eq!(read_status(&state).await["run_id"], run_id);
    }

    #[tokio::test]
    async fn each_tv_is_judged_under_its_page_id_and_goes_bad_when_its_page_drops() {
        let state = AppState::in_memory().await.unwrap();
        let page = Uuid::new_v4();
        let bound = add_display(&state, "stage", Some(page)).await;
        let unbound = add_display(&state, "lobby", None).await;
        let connections = state.stage_connections_handle();
        let selected = state.stage_layout_code().await;
        connections.register(page, &selected, Utc::now()).await;
        connections
            .record_heartbeat_ack(page, None, Some(&selected), Utc::now())
            .await;

        let status = read_status(&state).await;
        let tv = &status["stage_displays"][page.to_string()];
        assert_eq!(tv["label"], "stage");
        assert_eq!(tv["health"], "ok", "{tv}");
        assert_eq!(tv["problems"], serde_json::json!([]));
        assert_eq!(tv["connected"], true);
        assert_eq!(tv["layout"], selected.as_str());
        assert_eq!(tv["selected_layout"], selected.as_str());
        let lobby = &status["stage_displays"][format!("row-{}", unbound.id)];
        assert_eq!(lobby["health"], "bad");
        assert_eq!(
            lobby["problems"][0],
            "k displeju sa ešte nespárovala žiadna stránka"
        );
        assert_eq!(
            status["health"], "ok",
            "a TV's verdict is not presenter's own"
        );
        assert_eq!(bound.device_id.as_deref(), Some(page.to_string().as_str()));

        connections.mark_disconnected(page).await;
        let tv = read_status(&state).await["stage_displays"][page.to_string()].clone();
        assert_eq!(tv["health"], "bad");
        assert_eq!(tv["connected"], false);
        assert_eq!(tv["problems"][0], "stránka displeja nie je pripojená");
    }

    /// A page named by two rows (an old row switched off, a new one for the
    /// same TV): the page key belongs to the row that is on, whatever the
    /// label order, or dcontroller's pointer would read the switched-off one.
    #[tokio::test]
    async fn a_page_named_by_two_rows_keys_the_row_that_is_on() {
        let state = AppState::in_memory().await.unwrap();
        let page = Uuid::new_v4();
        let old = add_row(&state, "a-old", false, Some(page)).await;
        add_row(&state, "b-stage", true, Some(page)).await;
        let connections = state.stage_connections_handle();
        let selected = state.stage_layout_code().await;
        connections.register(page, &selected, Utc::now()).await;
        connections
            .record_heartbeat_ack(page, None, Some(&selected), Utc::now())
            .await;

        let status = read_status(&state).await;
        let tv = &status["stage_displays"][page.to_string()];
        assert_eq!(tv["label"], "b-stage", "{status}");
        assert_eq!(tv["health"], "ok", "{tv}");
        let off = &status["stage_displays"][format!("row-{}", old.id)];
        assert_eq!(off["enabled"], false);
        assert_eq!(off["health"], "bad");
        assert_eq!(
            off["problems"],
            serde_json::json!(["displej je vypnutý v Nastaveniach Presentera"]),
            "a row the launcher never dials has no adb reason"
        );
    }

    /// #1154: dcontroller draws a line only from `links`.
    #[tokio::test]
    async fn every_tv_that_is_on_has_a_line_with_its_verdict() {
        let state = AppState::in_memory().await.unwrap();
        let page = Uuid::new_v4();
        let stage = add_display(&state, "stage", Some(page)).await;
        let lobby = add_display(&state, "lobby", None).await;
        let off = add_row(&state, "attic", false, None).await;
        let connections = state.stage_connections_handle();
        let selected = state.stage_layout_code().await;
        connections.register(page, &selected, Utc::now()).await;
        connections
            .record_heartbeat_ack(page, None, Some(&selected), Utc::now())
            .await;

        let status = read_status(&state).await;
        let line = |tv: &AndroidStageDisplay| {
            let links = status["links"].as_array().unwrap();
            let id = format!("stage-{}", tv.id);
            links.iter().find(|link| link["id"] == id.as_str()).cloned()
        };
        assert_eq!(
            line(&stage),
            Some(serde_json::json!({
                "id": format!("stage-{}", stage.id),
                "to": "stage.invalid",
                "kind": "stage",
                "direction": "down",
                "state": "on",
                "health": "ok",
                "problems": [],
                "detail": "stage",
            }))
        );
        let dark = line(&lobby).unwrap();
        assert_eq!(dark["state"], "on");
        assert_eq!(dark["health"], "bad");
        let entry = &status["stage_displays"][format!("row-{}", lobby.id)];
        assert_eq!(dark["problems"], entry["problems"]);
        assert_eq!(line(&off), None, "a TV that is switched off has no line");
    }

    #[tokio::test]
    async fn a_video_tv_reports_its_frames_and_its_launcher() {
        let state = AppState::in_memory().await.unwrap();
        state.set_stage_layout_code("api-ambient").await.unwrap();
        let page = Uuid::new_v4();
        add_display(&state, "stage", Some(page)).await;
        let connections = state.stage_connections_handle();
        let now = Utc::now();
        connections.register(page, "api-ambient", now).await;
        connections
            .record_heartbeat_ack(page, None, Some("api-ambient"), now)
            .await;
        let diag = NdiVideoDiag {
            paused: Some(false),
            frames_decoded: Some(7805.0),
            last_frame_age_ms: Some(12.0),
            cover_visible: Some(false),
            layout_code: Some("api-ambient".to_string()),
            ..NdiVideoDiag::default()
        };
        connections.record_diag(page, diag, now).await;

        let status = read_status(&state).await;
        let tv = &status["stage_displays"][page.to_string()];
        assert_eq!(tv["health"], "ok", "{tv}");
        assert_eq!(tv["layout"], "api-ambient");
        assert_eq!(
            tv["video"],
            serde_json::json!({"flowing": true, "last_frame_age_ms": 12.0, "frames_decoded": 7805.0})
        );
        // The in-memory state runs no launcher: the row reads as one it does not dial.
        assert_eq!(
            tv["launcher"],
            serde_json::json!({"state": "disabled", "last_success": null, "last_error": null})
        );

        connections
            .record_diag(
                page,
                NdiVideoDiag {
                    last_frame_age_ms: Some(9000.0),
                    ..NdiVideoDiag::default()
                },
                Utc::now(),
            )
            .await;
        let tv = read_status(&state).await["stage_displays"][page.to_string()].clone();
        assert_eq!(tv["health"], "bad");
        assert_eq!(tv["video"]["flowing"], false);
        assert_eq!(tv["problems"][0], "posledný snímok videa pred 9 s");
    }

    /// #1148: the LED wall at SNV was not connected for four days, and this
    /// answer said nothing of it.
    #[tokio::test]
    async fn a_wall_that_is_not_connected_is_said() {
        let state = AppState::in_memory().await.unwrap();
        let add = |label: &str, is_enabled| ResolumeHostDraft {
            is_enabled,
            // Nothing listens on port 1.
            ..ResolumeHostDraft::new(label, "127.0.0.1", 1)
        };
        let mut walls = Vec::new();
        for draft in [add("Bridge SNV", true), add("event only", false)] {
            walls.push(
                state
                    .create_resolume_host(draft, SettingsAuditSource::HttpSetter, "test")
                    .await
                    .unwrap(),
            );
        }

        let status = read_status(&state).await;
        let wall = &status["walls"][walls[0].id.to_string()];
        assert_eq!(wall["label"], "Bridge SNV", "{status}");
        assert_eq!(wall["enabled"], true);
        assert_eq!(wall["connected"], false);
        assert_eq!(wall["health"], "bad");
        let off = &status["walls"][walls[1].id.to_string()];
        assert_eq!(off["enabled"], false);
        assert_eq!(off["health"], "bad");
        assert_eq!(
            off["problems"],
            serde_json::json!(["stena je vypnutá v Nastaveniach Presentera"])
        );

        let lines: Vec<&Value> = status["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|link| link["kind"] == "resolume")
            .collect();
        assert_eq!(lines.len(), 1, "a wall that is switched off has no line");
        assert_eq!(lines[0]["id"], "resolume-bridge-snv");
        assert_eq!(lines[0]["to"], "127.0.0.1:1");
        assert_eq!(lines[0]["direction"], "down");
        assert_eq!(lines[0]["state"], "on");
        assert_eq!(lines[0]["health"], "bad");
        assert_eq!(status["health"], "ok", "a wall is not presenter's own");
    }

    #[test]
    fn the_machine_file_is_read_when_it_is_there_and_valid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.json");
        assert_eq!(read_machine(&path), None, "no file = no machine");
        std::fs::write(
            &path,
            r#"{"name":"linux-pp","venue":"pp","addresses":["192.0.2.4","198.51.100.4"]}"#,
        )
        .unwrap();
        assert_eq!(
            read_machine(&path),
            Some(Machine {
                name: "linux-pp".to_string(),
                addresses: vec!["192.0.2.4".to_string(), "198.51.100.4".to_string()],
            })
        );
        std::fs::write(&path, r#"{"name":" "}"#).unwrap();
        assert_eq!(read_machine(&path), None, "a nameless machine is none");
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(read_machine(&path), None);
    }
}
