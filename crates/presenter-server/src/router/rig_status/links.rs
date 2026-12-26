//! #1143: the `links` of `GET /api/status` (contract §1.6): the NDI source the
//! stage TVs play, one line on dcontroller's Map from its sender to presenter.
//!
//! What the source does is judged in one place (`state/video_source_status.rs`);
//! here it only gets the contract's words. A picture nobody wants is `off`,
//! never a fault: between events the sender is off and no TV is on.

use presenter_core::ndi_name_parts;
use serde::Serialize;

use crate::state::VideoSourceStatusEntry;

/// The contract's wire is snake_case, like the rest of `/api/status`.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) struct RigLink {
    id: String,
    /// The stream's name without its machine, as its sender names it.
    to: String,
    kind: &'static str,
    direction: &'static str,
    state: &'static str,
    health: &'static str,
    problems: Vec<String>,
    detail: String,
}

/// A link for the source that is switched on; the other mapped ones are only
/// choices in Settings. `watched`: a stage TV wants the picture now.
pub(super) fn ndi_links(sources: &[VideoSourceStatusEntry], watched: bool) -> Vec<RigLink> {
    sources
        .iter()
        .filter(|source| source.is_active)
        .map(|source| ndi_link(source, watched))
        .collect()
}

fn ndi_link(source: &VideoSourceStatusEntry, watched: bool) -> RigLink {
    let (_, stream) = ndi_name_parts(&source.ndi_name);
    let (state, health, problem) = match fault(source) {
        None if source.state == "parked" => ("off", "ok", None),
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
        detail: source.ndi_name.clone(),
    }
}

/// Why the picture would not come, and how bad that is; `None` = it comes, is
/// being connected for the first time, or is parked.
fn fault(source: &VideoSourceStatusEntry) -> Option<(&'static str, String)> {
    let problem = match source.state {
        "live" | "parked" => return None,
        // A silent source is tried again every 30 s, and each try reads as
        // connecting for some seconds: it is still the silent one.
        "connecting" if source.silent_attempts == 0 => return None,
        "not-found" => "zdroj nie je v sieti NDI".to_string(),
        "unreachable" => match &source.unreachable_address {
            Some(address) => format!("zdroj je v sieti, ale na adrese {address} neodpovedá"),
            None => "zdroj je v sieti, ale neodpovedá".to_string(),
        },
        "unknown" => return Some(("warn", "presenter nevidí sieť NDI".to_string())),
        _ => match &source.detail {
            Some(error) => format!("obraz nejde: {error}"),
            None => "zdroj je v sieti, ale neposiela obraz".to_string(),
        },
    };
    Some(("bad", problem))
}

/// "SP-program" → "sp-program".
fn slug(name: &str) -> String {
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
    use presenter_core::VideoSourceDraft;
    use presenter_ndi::pipeline::PipelineState;
    use presenter_persistence::SettingsAuditSource;
    use serde_json::{json, Value};
    use uuid::Uuid;

    const PROGRAM: &str = "RESOLUME-SNV (SP-program)";

    fn source(state: &'static str) -> VideoSourceStatusEntry {
        VideoSourceStatusEntry {
            id: "1".to_string(),
            ndi_name: PROGRAM.to_string(),
            is_active: true,
            state,
            detail: None,
            unreachable_address: None,
            silent_attempts: 0,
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
            for state in ["live", "connecting"] {
                assert_eq!(
                    said(source(state), watched),
                    ("on", "ok", String::new()),
                    "{state}, watched: {watched}"
                );
            }
        }
    }

    #[test]
    fn a_picture_nobody_wants_is_off_and_no_fault() {
        for state in [
            "parked",
            "not-found",
            "not-broadcasting",
            "unreachable",
            "unknown",
        ] {
            assert_eq!(
                said(source(state), false),
                ("off", "ok", String::new()),
                "{state}"
            );
        }
        // A TV has just been switched on: its first request wakes the source.
        assert_eq!(said(source("parked"), true), ("off", "ok", String::new()));
    }

    #[test]
    fn a_picture_a_tv_waits_for_says_why_it_does_not_come() {
        let bad = |source, problem: &str| {
            assert_eq!(said(source, true), ("on", "bad", problem.to_string()));
        };
        bad(source("not-found"), "zdroj nie je v sieti NDI");
        bad(
            source("not-broadcasting"),
            "zdroj je v sieti, ale neposiela obraz",
        );
        let failed = VideoSourceStatusEntry {
            detail: Some("no encoder".to_string()),
            ..source("not-broadcasting")
        };
        bad(failed, "obraz nejde: no encoder");
        let unreachable = VideoSourceStatusEntry {
            unreachable_address: Some("192.0.2.7:5961".to_string()),
            ..source("unreachable")
        };
        bad(
            unreachable,
            "zdroj je v sieti, ale na adrese 192.0.2.7:5961 neodpovedá",
        );
        assert_eq!(
            said(source("unknown"), true),
            ("on", "warn", "presenter nevidí sieť NDI".to_string()),
            "a blind server does not accuse the sender"
        );
    }

    /// Between two tries the row says `not-broadcasting`, during a try
    /// `connecting`: the line must not go bad, ok, bad every 30 s.
    #[test]
    fn a_silent_source_stays_bad_while_it_is_tried_again() {
        let again = VideoSourceStatusEntry {
            silent_attempts: 3,
            ..source("connecting")
        };
        assert_eq!(
            said(again.clone(), true),
            (
                "on",
                "bad",
                "zdroj je v sieti, ale neposiela obraz".to_string()
            )
        );
        assert_eq!(said(again, false), ("off", "ok", String::new()));
    }

    #[test]
    fn only_the_source_that_is_on_is_a_link() {
        let other = VideoSourceStatusEntry {
            ndi_name: "RESOLUME-PP (SP-program)".to_string(),
            is_active: false,
            ..source("ready")
        };
        let links = ndi_links(&[other, source("live")], true);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].detail, PROGRAM);
    }

    #[test]
    fn a_name_without_a_machine_is_its_own_stream() {
        assert_eq!(slug("SP-program"), "sp-program");
        assert_eq!(slug("Scéna (1) / b"), "scéna-1-b");
        let plain = VideoSourceStatusEntry {
            ndi_name: "camera".to_string(),
            ..source("live")
        };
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

        // The sender is switched off after the event and no TV is on.
        fake.set_pipeline(&program, PipelineState::Stopped);
        fake.set_parked(&program);
        fake.set_discovered(&[]);
        let quiet = links(&state).await;
        assert_eq!(
            (&quiet[0]["state"], &quiet[0]["health"]),
            (&json!("off"), &json!("ok"))
        );

        // A TV's page opens the picture and it is not there.
        let connections = state.stage_connections_handle();
        let page = Uuid::new_v4();
        connections
            .register(page, "ndi-fullscreen", Utc::now())
            .await;
        let broken = links(&state).await;
        assert_eq!(broken[0]["state"], "on");
        assert_eq!(broken[0]["health"], "bad");
        assert_eq!(broken[0]["problems"], json!(["zdroj nie je v sieti NDI"]));

        // A page with the lyrics does not want it.
        connections.register(page, "worship-snv", Utc::now()).await;
        assert_eq!(links(&state).await[0]["state"], "off");
    }

    async fn links(state: &AppState) -> Value {
        let status = super::super::tests::read_status(state).await;
        assert_eq!(
            status["health"], "ok",
            "a link is not presenter's own health"
        );
        status["links"].clone()
    }
}
