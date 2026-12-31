//! #1148: the LED walls in `GET /api/status`, one verdict per Resolume host of
//! Settings. dcontroller reads `walls.<host id>.health` before an event and
//! draws the entry of `links` on its Map.
//!
//! The worker of each host keeps the connection's state; here it only gets the
//! contract's words. The songs wall has our clips only in the decks of some
//! songs, so a connected wall without them is no fault.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use presenter_core::{ResolumeHost, ResolumeHostId};
use serde::Serialize;

use super::links::{slug, RigLink};
use crate::resolume::{ResolumeConnectionSnapshot, ResolumeConnectionState, ResolumeErrorKind};

type Snapshots = HashMap<ResolumeHostId, ResolumeConnectionSnapshot>;

/// The contract's wire is snake_case, like the rest of `/api/status`.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) struct WallStatus {
    label: String,
    enabled: bool,
    connected: bool,
    health: &'static str,
    problems: Vec<String>,
}

/// Every wall of Settings under its row's id, which a rename does not change.
/// One that is switched off stays: an event that needs it must see it is off.
pub(super) fn walls(
    hosts: &[ResolumeHost],
    snapshots: &Snapshots,
    now: DateTime<Utc>,
) -> BTreeMap<String, WallStatus> {
    hosts
        .iter()
        .map(|host| {
            let problem = if host.is_enabled {
                fault(host, snapshots.get(&host.id), now)
            } else {
                Some("stena je vypnutá v Nastaveniach Presentera".to_string())
            };
            let wall = WallStatus {
                label: host.label.clone(),
                enabled: host.is_enabled,
                connected: problem.is_none(),
                health: health(&problem),
                problems: problem.into_iter().collect(),
            };
            (host.id.to_string(), wall)
        })
        .collect()
}

/// The line from presenter to each wall that is switched on.
pub(super) fn wall_links(
    hosts: &[ResolumeHost],
    snapshots: &Snapshots,
    now: DateTime<Utc>,
) -> Vec<RigLink> {
    hosts
        .iter()
        .filter(|host| host.is_enabled)
        .map(|host| {
            let problem = fault(host, snapshots.get(&host.id), now);
            RigLink {
                id: format!("resolume-{}", slug(&host.label)),
                to: format!("{}:{}", host.host, host.port),
                kind: "resolume",
                direction: "down",
                state: "on",
                health: health(&problem),
                problems: problem.into_iter().collect(),
                detail: host.label.clone(),
            }
        })
        .collect()
}

fn health(problem: &Option<String>) -> &'static str {
    if problem.is_none() {
        "ok"
    } else {
        "bad"
    }
}

/// Why nothing reaches the wall; `None` = it is connected.
fn fault(
    host: &ResolumeHost,
    snapshot: Option<&ResolumeConnectionSnapshot>,
    now: DateTime<Utc>,
) -> Option<String> {
    let snapshot = match snapshot {
        Some(snapshot) if snapshot.state == ResolumeConnectionState::Connected => return None,
        Some(snapshot) if snapshot.last_error.is_some() => snapshot,
        _ => return Some("presenter sa k stene ešte len pripája".to_string()),
    };
    let ResolumeHost {
        host: name, port, ..
    } = host;
    let reason = match snapshot.last_error_kind {
        Some(ResolumeErrorKind::ConnectRefused) => {
            format!("na počítači {name} nebeží Arena na porte {port}")
        }
        // A computer that runs without Arena may drop the connection instead
        // of refusing it, so silence says nothing about the computer (#1208).
        Some(ResolumeErrorKind::Timeout) => format!("Arena na {name}:{port} neodpovedá"),
        Some(ResolumeErrorKind::ConnectOther) => {
            format!("na počítač {name} sa nedá pripojiť")
        }
        _ => format!(
            "Arena na {name}:{port} odpovedá chybou: {}",
            snapshot.last_error.as_deref().unwrap_or_default()
        ),
    };
    let since = match snapshot.last_success {
        Some(at) => format!("naposledy pred {}", ago(now.signed_duration_since(at))),
        None => "od štartu presentera ani raz".to_string(),
    };
    Some(format!("stena nie je pripojená: {reason} ({since})"))
}

fn ago(time: chrono::TimeDelta) -> String {
    match time.num_minutes() {
        minutes @ ..120 => format!("{minutes} min"),
        _ => format!("{} h", time.num_hours()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    fn host() -> ResolumeHost {
        let now = Utc::now();
        ResolumeHost::new(
            ResolumeHostId::new(),
            "bridge snv".to_string(),
            "wall.invalid".to_string(),
            8090,
            true,
            now,
            now,
        )
    }

    /// What is said of one wall that is on, the same in both places.
    fn said(snapshot: Option<ResolumeConnectionSnapshot>, now: DateTime<Utc>) -> Vec<String> {
        let host = host();
        let snapshots: Snapshots = snapshot.map(|one| (host.id, one)).into_iter().collect();
        let hosts = [host];
        let wall = walls(&hosts, &snapshots, now)
            .remove(&hosts[0].id.to_string())
            .unwrap();
        let link = wall_links(&hosts, &snapshots, now).remove(0);
        assert_eq!(wall.problems, link.problems);
        assert_eq!(wall.health, link.health);
        assert_eq!(wall.connected, wall.health == "ok");
        assert_eq!(wall.connected, wall.problems.is_empty());
        wall.problems
    }

    fn failing(kind: ResolumeErrorKind) -> ResolumeConnectionSnapshot {
        ResolumeConnectionSnapshot {
            state: ResolumeConnectionState::Error,
            last_error: Some("500 Internal Server Error".to_string()),
            last_error_kind: Some(kind),
            ..ResolumeConnectionSnapshot::disabled()
        }
    }

    #[test]
    fn a_connected_wall_is_ok_also_without_our_clips() {
        let connected = ResolumeConnectionSnapshot {
            state: ResolumeConnectionState::Connected,
            missing_clips: vec!["#main-a".to_string()],
            ..ResolumeConnectionSnapshot::disabled()
        };
        assert!(said(Some(connected), Utc::now()).is_empty());
    }

    #[test]
    fn a_wall_that_is_not_connected_says_why() {
        for (kind, reason) in [
            // #1208: the computer may well run; only Arena's port is silent.
            (
                ResolumeErrorKind::Timeout,
                "Arena na wall.invalid:8090 neodpovedá",
            ),
            (
                ResolumeErrorKind::ConnectOther,
                "na počítač wall.invalid sa nedá pripojiť",
            ),
            (
                ResolumeErrorKind::ConnectRefused,
                "na počítači wall.invalid nebeží Arena na porte 8090",
            ),
            (
                ResolumeErrorKind::Other,
                "Arena na wall.invalid:8090 odpovedá chybou: 500 Internal Server Error",
            ),
        ] {
            assert_eq!(
                said(Some(failing(kind)), Utc::now()),
                [format!(
                    "stena nie je pripojená: {reason} (od štartu presentera ani raz)"
                )]
            );
        }
    }

    #[test]
    fn a_wall_says_when_it_answered_last() {
        let now = Utc::now();
        for (time, text) in [
            (TimeDelta::minutes(119), "pred 119 min"),
            (TimeDelta::minutes(120), "pred 2 h"),
            (TimeDelta::days(4), "pred 96 h"),
        ] {
            let lost = ResolumeConnectionSnapshot {
                last_success: Some(now - time),
                ..failing(ResolumeErrorKind::Timeout)
            };
            assert_eq!(
                said(Some(lost), now),
                [format!(
                    "stena nie je pripojená: Arena na wall.invalid:8090 neodpovedá (naposledy {text})"
                )]
            );
        }
    }

    /// A changed address starts anew; until the first answer it is not `ok`.
    #[test]
    fn a_wall_without_an_answer_yet_is_not_connected() {
        let first = ResolumeConnectionSnapshot {
            state: ResolumeConnectionState::Connecting,
            ..ResolumeConnectionSnapshot::disabled()
        };
        for snapshot in [None, Some(first)] {
            assert_eq!(
                said(snapshot, Utc::now()),
                ["presenter sa k stene ešte len pripája"]
            );
        }
    }
}
