//! #1143: the `links` of `GET /api/status` (contract §1.6): the NDI source the
//! stage TVs play, one line on dcontroller's Map from its sender to presenter.
//!
//! What the source does is judged in one place (`state/video_source_status.rs`);
//! here it only gets the contract's words. A picture nobody wants is `off`,
//! never a fault: between events the sender is off and no TV is on.

use presenter_api::devices::cameras::VideoSourceState;
use presenter_core::ndi_name_parts;
use presenter_ndi::manager::unreachable_address;
use serde::Serialize;

use crate::state::VideoSourceStatusEntry;

/// The contract's wire is snake_case, like the rest of `/api/status`.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) struct RigLink {
    pub(super) id: String,
    /// An NDI stream's name without its machine, as its sender names it; a
    /// wall's `host:port`; a TV's address as it is set.
    pub(super) to: String,
    pub(super) kind: &'static str,
    pub(super) direction: &'static str,
    pub(super) state: &'static str,
    pub(super) health: &'static str,
    pub(super) problems: Vec<String>,
    pub(super) detail: String,
}

/// A link for the source that is switched on; the other mapped ones are only
/// choices in Settings. `watched`: a stage TV wants the picture now.
pub(super) fn ndi_links(sources: &[VideoSourceStatusEntry], watched: bool) -> Vec<RigLink> {
    sources
        .iter()
        .filter(|source| source.camera.is_active)
        .map(|source| ndi_link(source, watched))
        .collect()
}

fn ndi_link(source: &VideoSourceStatusEntry, watched: bool) -> RigLink {
    let (_, stream) = ndi_name_parts(&source.camera.ndi_name);
    let (state, health, problem) = match fault(source) {
        None if source.camera.state == VideoSourceState::Parked => ("off", "ok", None),
        None => ("on", "ok", None),
        Some(_) if !watched => ("off", "ok", None),
        Some((health, problem)) => ("on", health, Some(problem)),
    };
    RigLink {
        id: format!("ndi-{}", slug(stream)),
        to: stream.to_string(),
        kind: "ndi",
        direction: "up",
        state,
        health,
        problems: problem.into_iter().collect(),
        detail: source.camera.ndi_name.clone(),
    }
}

/// Why the picture would not come, and how bad that is; `None` = it comes, is
/// being connected for the first time, or is parked. A silent source is tried
/// again every 30 s and reads as connecting for some seconds: it is still the
/// silent one, with the same reason.
fn fault(source: &VideoSourceStatusEntry) -> Option<(&'static str, String)> {
    let problem = match source.camera.state {
        VideoSourceState::Live | VideoSourceState::Parked | VideoSourceState::Ready => return None,
        VideoSourceState::Connecting if source.streak.attempts == 0 => return None,
        VideoSourceState::Unknown => {
            return Some(("warn", "presenter nevidí sieť NDI".to_string()))
        }
        VideoSourceState::NotFound => "zdroj nie je v sieti NDI".to_string(),
        VideoSourceState::Connecting
        | VideoSourceState::NotBroadcasting
        | VideoSourceState::Unreachable => {
            match (&source.camera.detail, unreachable_address(&source.streak)) {
                (Some(error), _) => format!("obraz nejde: {error}"),
                (None, Some(address)) => {
                    format!("zdroj je v sieti, ale na adrese {address} neodpovedá")
                }
                (None, None) => "zdroj je v sieti, ale obraz z neho nejde".to_string(),
            }
        }
    };
    Some(("bad", problem))
}

/// "SP-program" → "sp-program".
pub(super) fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppState, FakeNdiControl, NdiManagerHandle, StartOutcome};
    use chrono::Utc;
    use presenter_api::devices::cameras::CameraStatus;
    use presenter_core::{VideoSourceDraft, VideoSourceId};
    use presenter_ndi::manager::SilentStreak;
    use presenter_ndi::pipeline::PipelineState;
    use presenter_persistence::SettingsAuditSource;
    use serde_json::{json, Value};
    use uuid::Uuid;

    const PROGRAM: &str = "RESOLUME-SNV (SP-program)";

    fn source(state: VideoSourceState) -> VideoSourceStatusEntry {
        VideoSourceStatusEntry {
            camera: CameraStatus {
                id: VideoSourceId::new(),
                ndi_name: PROGRAM.to_string(),
                is_active: true,
                state,
                detail: None,
                unreachable_address: None,
            },
            streak: SilentStreak::default(),
        }
    }

    /// (state, health, problem) of the one link.
    fn said(source: VideoSourceStatusEntry, watched: bool) -> (&'static str, &'static str, String) {
        let mut links = ndi_links(&[source], watched);
        assert_eq!(links.len(), 1);
        let link = links.remove(0);
        (link.state, link.health, link.problems.join(" | "))
    }

    #[test]
    fn a_picture_that_comes_or_is_being_connected_is_on() {
        for watched in [true, false] {
            for state in [VideoSourceState::Live, VideoSourceState::Connecting] {
                assert_eq!(
                    said(source(state), watched),
                    ("on", "ok", String::new()),
                    "{state:?}, watched: {watched}"
                );
            }
        }
    }

    #[test]
    fn a_picture_nobody_wants_is_off_and_no_fault() {
        for state in [
            VideoSourceState::Parked,
            VideoSourceState::NotFound,
            VideoSourceState::NotBroadcasting,
            VideoSourceState::Unreachable,
            VideoSourceState::Unknown,
        ] {
            assert_eq!(
                said(source(state), false),
                ("off", "ok", String::new()),
                "{state:?}"
            );
        }
        // A TV has just been switched on: its first request wakes the source.
        assert_eq!(
            said(source(VideoSourceState::Parked), true),
            ("off", "ok", String::new())
        );
    }

    #[test]
    fn a_picture_a_tv_waits_for_says_why_it_does_not_come() {
        let bad = |source, problem: &str| {
            assert_eq!(said(source, true), ("on", "bad", problem.to_string()));
        };
        bad(
            source(VideoSourceState::NotFound),
            "zdroj nie je v sieti NDI",
        );
        bad(
            source(VideoSourceState::NotBroadcasting),
            "zdroj je v sieti, ale obraz z neho nejde",
        );
        let mut failed = source(VideoSourceState::NotBroadcasting);
        failed.camera.detail = Some("no encoder".to_string());
        bad(failed, "obraz nejde: no encoder");
        assert_eq!(
            said(source(VideoSourceState::Unknown), true),
            ("on", "warn", "presenter nevidí sieť NDI".to_string()),
            "a blind server does not accuse the sender"
        );
    }

    /// Between two tries the row says `NotBroadcasting` or `Unreachable`, during
    /// a try `Connecting`: the line must not go bad, ok, bad every 30 s, and
    /// neither may its reason change.
    #[test]
    fn a_silent_source_stays_bad_for_the_same_reason_while_it_is_tried_again() {
        let silent = |state, unreached_address: Option<&str>| VideoSourceStatusEntry {
            streak: SilentStreak {
                attempts: 3,
                unreached_address: unreached_address.map(str::to_string),
            },
            ..source(state)
        };
        for (between, address, problem) in [
            (
                VideoSourceState::NotBroadcasting,
                None,
                "zdroj je v sieti, ale obraz z neho nejde",
            ),
            (
                VideoSourceState::Unreachable,
                Some("192.0.2.7:5961"),
                "zdroj je v sieti, ale na adrese 192.0.2.7:5961 neodpovedá",
            ),
        ] {
            for state in [between, VideoSourceState::Connecting] {
                assert_eq!(
                    said(silent(state, address), true),
                    ("on", "bad", problem.to_string()),
                    "{state:?}"
                );
                assert_eq!(
                    said(silent(state, address), false),
                    ("off", "ok", String::new()),
                    "{state:?}, nobody watches"
                );
            }
        }
    }

    #[test]
    fn only_the_source_that_is_on_is_a_link() {
        let mut other = source(VideoSourceState::Ready);
        other.camera.ndi_name = "RESOLUME-PP (SP-program)".to_string();
        other.camera.is_active = false;
        let links = ndi_links(&[other, source(VideoSourceState::Live)], true);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].detail, PROGRAM);
    }

    #[test]
    fn a_name_without_a_machine_is_its_own_stream() {
        assert_eq!(slug("SP-program"), "sp-program");
        assert_eq!(slug("Scéna (1) / b"), "scéna-1-b");
        let mut plain = source(VideoSourceState::Live);
        plain.camera.ndi_name = "camera".to_string();
        let link = &ndi_links(&[plain], true)[0];
        assert_eq!(
            (link.id.as_str(), link.to.as_str()),
            ("ndi-camera", "camera")
        );
    }

    /// Through the route: the row, the NDI network, the pipelines and the TV's
    /// page are really read.
    #[tokio::test]
    async fn the_status_names_the_source_live_parked_and_broken() {
        let mut state = AppState::in_memory().await.unwrap();
        let fake = FakeNdiControl::with_outcome(StartOutcome::Ok);
        state.set_ndi_handle(NdiManagerHandle::Fake(fake.clone()));
        let mut ids = Vec::new();
        for name in ["RESOLUME-PP (SP-program)", PROGRAM] {
            let created = state
                .create_video_source(
                    VideoSourceDraft::new(name),
                    SettingsAuditSource::HttpSetter,
                    "test",
                )
                .await
                .unwrap();
            ids.push(created.id);
        }
        let program = ids[1].to_string();
        fake.set_discovered(&[PROGRAM]);
        assert_eq!(links(&state).await, json!([]), "no source is switched on");
        state
            .activate_video_source(ids[1], SettingsAuditSource::HttpSetter, "test")
            .await
            .unwrap();

        fake.set_pipeline(&program, PipelineState::Streaming);
        let live = json!([{
            "id": "ndi-sp-program", "to": "SP-program", "kind": "ndi", "direction": "up",
            "state": "on", "health": "ok", "problems": [], "detail": PROGRAM
        }]);
        assert_eq!(links(&state).await, live);

        // The TVs are off after the event, then the sender too.
        fake.set_pipeline(&program, PipelineState::Stopped);
        fake.set_parked(&program);
        for discovered in [&[PROGRAM][..], &[]] {
            fake.set_discovered(discovered);
            let quiet = links(&state).await;
            assert_eq!(
                (&quiet[0]["state"], &quiet[0]["health"]),
                (&json!("off"), &json!("ok")),
                "{discovered:?}"
            );
        }

        // A TV's page opens the picture and it is not there.
        let connections = state.stage_connections_handle();
        let page = Uuid::new_v4();
        connections
            .register(page, "ndi-fullscreen", Utc::now())
            .await;
        connections
            .record_heartbeat_ack(page, None, Some("ndi-fullscreen"), Utc::now())
            .await;
        let broken = links(&state).await;
        assert_eq!(broken[0]["state"], "on");
        assert_eq!(broken[0]["health"], "bad");
        assert_eq!(broken[0]["problems"], json!(["zdroj nie je v sieti NDI"]));

        // A page with the lyrics does not want it.
        connections
            .record_heartbeat_ack(page, None, Some("worship-snv"), Utc::now())
            .await;
        assert_eq!(links(&state).await[0]["state"], "off");
    }

    /// What stops the picture inside presenter is not the sending machine's
    /// fault, and nobody is sent there. The reason stays while it is tried again.
    #[tokio::test]
    async fn a_source_presenter_cannot_start_says_why() {
        let mut state = AppState::in_memory().await.unwrap();
        let fake = FakeNdiControl::with_outcome(StartOutcome::HardError);
        state.set_ndi_handle(NdiManagerHandle::Fake(fake.clone()));
        let draft = VideoSourceDraft::new(PROGRAM);
        let created = state
            .create_video_source(draft, SettingsAuditSource::HttpSetter, "test")
            .await
            .unwrap();
        fake.set_discovered(&[PROGRAM]);
        let started = state
            .activate_video_source(created.id, SettingsAuditSource::HttpSetter, "test")
            .await;
        started.expect_err("the start fails");
        let connections = state.stage_connections_handle();
        let page = Uuid::new_v4();
        connections
            .register(page, "ndi-fullscreen", Utc::now())
            .await;
        connections
            .record_heartbeat_ack(page, None, Some("ndi-fullscreen"), Utc::now())
            .await;

        let why = json!(["presenter nevie obraz spustiť: simulated start failure"]);
        assert_eq!(links(&state).await[0]["problems"], why);
        fake.set_pipeline(&created.id.to_string(), PipelineState::Starting);
        assert_eq!(links(&state).await[0]["problems"], why, "tried again");
    }

    /// The NDI links alone: a new database has its stage TVs switched on, and
    /// each of them is a link too.
    async fn links(state: &AppState) -> Value {
        let status = super::super::tests::read_status(state).await;
        assert_eq!(
            status["health"], "ok",
            "a link is not presenter's own health"
        );
        let mut links = status["links"].as_array().unwrap().clone();
        links.retain(|link| link["kind"] == "ndi");
        Value::Array(links)
    }
}
