//! #1092: the stage TVs in `GET /api/status`, one verdict per row of Settings.
//! dcontroller reads `stage_displays.<page id>.health` before an event and
//! draws the entry of `links` on its Map (#1154).

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use presenter_api::devices::displays::{
    AndroidStageDisplayState, AndroidStageDisplayStatusSnapshot,
};
use presenter_core::{
    judge_display, AndroidStageDisplay, AndroidStageDisplayId, DisplayReading, DisplayVerdict,
    LauncherReading, StageClientSnapshot,
};
use serde::Serialize;

use super::links::RigLink;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) struct StageDisplayStatus {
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
struct VideoStatus {
    flowing: bool,
    last_frame_age_ms: Option<f64>,
    frames_decoded: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
struct LauncherStatus {
    state: AndroidStageDisplayState,
    last_success: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

/// One entry per Android stage display row, keyed by its bound page id; a
/// row no page has bound (or a second row naming the same page) by
/// `row-<row id>`. The rows that are on take their page key first: an old
/// row switched off must not hide the live TV from dcontroller's pointer.
///
/// With them the line from presenter to each TV that is switched on, with the
/// same verdict (#1154).
pub(super) fn stage_displays(
    mut displays: Vec<AndroidStageDisplay>,
    statuses: &HashMap<AndroidStageDisplayId, AndroidStageDisplayStatusSnapshot>,
    connections: &[StageClientSnapshot],
    selected: &str,
    now: DateTime<Utc>,
) -> (BTreeMap<String, StageDisplayStatus>, Vec<RigLink>) {
    displays.sort_by_key(|display| !display.is_enabled);
    let mut entries = BTreeMap::new();
    let mut lines = Vec::new();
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
        if display.is_enabled {
            lines.push(line(&display, &verdict));
        }
        entries.insert(key, entry(display, launcher, verdict, selected));
    }
    (entries, lines)
}

/// The row's id, not the page's: a TV paired anew stays the same device.
fn line(display: &AndroidStageDisplay, verdict: &DisplayVerdict) -> RigLink {
    RigLink {
        id: format!("stage-{}", display.id),
        to: display.host.clone(),
        kind: "stage",
        direction: "down",
        state: "on",
        health: health(verdict),
        problems: verdict.problems.clone(),
        detail: display.label.clone(),
    }
}

fn health(verdict: &DisplayVerdict) -> &'static str {
    if verdict.ok {
        "ok"
    } else {
        "bad"
    }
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
        health: health(&verdict),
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
