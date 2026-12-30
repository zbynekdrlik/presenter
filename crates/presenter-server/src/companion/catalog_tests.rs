//! #814 Companion catalog: the layout + stream scene CHOICES the Bitfocus module
//! builds its dropdowns from — content, change-gated refresh, and the real
//! `/companion/ws` push (sent on connect, re-sent only when a stream config
//! change alters it).

use super::catalog::{
    catalog_layouts, initial_catalog, refresh_catalog, CatalogLayout, CatalogOutput, CatalogScene,
    CompanionCatalog,
};
use super::tests::{seed_scene, seed_stream};
use super::variables::CompanionVariableState;
use super::*;
use crate::config::ServerConfig;
use futures_util::{SinkExt, StreamExt};
use presenter_api::stream::presets::NewPreset;
use presenter_api::stream::scenes::SceneEdit;
use presenter_core::SceneKind;
use presenter_graphics::COMPANIONS_OUTPUT;
use presenter_persistence::Repository;
use serde_json::Value;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::tungstenite::Message as WsMessage;

pub(super) type ClientWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(super) async fn with_companion(enabled: bool) -> AppState {
    let repository = Repository::connect_in_memory().await.unwrap();
    let mut config = ServerConfig::for_tests("sqlite::memory:");
    config.companion.enabled_override = Some(enabled);
    AppState::new(repository, &config).unwrap()
}

/// `(name, kind)` of every scene of `slug` in a serialised catalog message.
fn scenes_of(catalog: &Value, slug: &str) -> Vec<(String, String)> {
    let output = catalog["stream"]
        .as_array()
        .expect("catalog.stream must be an array")
        .iter()
        .find(|output| output["slug"] == slug)
        .unwrap_or_else(|| panic!("catalog has no output {slug:?}: {catalog}"));
    assert_eq!(output["name"], "Test");
    output["scenes"]
        .as_array()
        .expect("scenes must be an array")
        .iter()
        .map(|scene| {
            (
                scene["name"].as_str().unwrap().to_string(),
                scene["kind"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(name, kind)| (name.to_string(), kind.to_string()))
        .collect()
}

#[test]
fn catalog_layouts_are_the_operator_selectable_set_incl_api_layouts() {
    let layouts = catalog_layouts();
    let codes: Vec<&str> = layouts.iter().map(|l| l.code.as_str()).collect();
    let expected: Vec<String> = presenter_core::StageDisplayLayout::operator_selectable()
        .into_iter()
        .map(|l| l.code)
        .collect();
    assert_eq!(
        codes, expected,
        "catalog layouts = what stage.layout accepts"
    );
    // The #799 API layouts the old hardcoded module list never had.
    assert!(layouts.contains(&CatalogLayout {
        code: "api".into(),
        name: "API".into(),
    }));
    assert!(layouts.contains(&CatalogLayout {
        code: "api-ambient".into(),
        name: "API + CG VIDEO".into(),
    }));
    // camera-crew is refused by `StageDisplayLayout::chosen`, so a dropdown
    // entry for it would be a button that always errors.
    assert!(!codes.contains(&"camera-crew"));
}

#[tokio::test]
async fn catalog_message_carries_layouts_and_stream_scenes() {
    let state = with_companion(false).await;
    seed_stream(&state, "t814-msg").await;

    let catalog = initial_catalog(&state).await;
    let message = serde_json::to_value(OutgoingMessage::Catalog {
        layouts: catalog.layouts,
        stream: catalog.stream,
        presets: catalog.presets,
    })
    .unwrap();

    assert_eq!(message["type"], "catalog");
    let layouts = message["layouts"].as_array().expect("layouts array");
    assert!(
        layouts.contains(&serde_json::json!({ "code": "api-ambient", "name": "API + CG VIDEO" })),
        "{message}"
    );
    assert!(
        layouts.contains(&serde_json::json!({ "code": "worship-snv", "name": "WORSHIP SNV" })),
        "{message}"
    );
    assert_eq!(
        scenes_of(&message, "t814-msg"),
        pairs(&[("Chvaly", "base"), ("Verse", "overlay")]),
    );
}

#[test]
fn apply_catalog_reports_only_content_changes() {
    let catalog = |overlay: &str| CompanionCatalog {
        layouts: catalog_layouts(),
        stream: vec![CatalogOutput {
            slug: "stream".into(),
            name: "Stream".into(),
            scenes: vec![
                CatalogScene {
                    name: "Chvaly".into(),
                    kind: SceneKind::Base,
                },
                CatalogScene {
                    name: overlay.into(),
                    kind: SceneKind::Overlay,
                },
            ],
        }],
        presets: Vec::new(),
    };
    let mut variables = CompanionVariableState::default();
    assert!(variables.apply_catalog(catalog("Verse")), "first catalog");
    assert!(
        !variables.apply_catalog(catalog("Verse")),
        "identical → no send"
    );
    assert!(
        variables.apply_catalog(catalog("Verš")),
        "renamed overlay → send"
    );
    assert_eq!(variables.catalog(), &catalog("Verš"));
}

#[tokio::test]
async fn refresh_catalog_resends_only_when_outputs_or_scenes_change() {
    let state = with_companion(false).await;
    let (base, _overlay) = seed_stream(&state, "t814-refresh").await;
    let mut variables = CompanionVariableState::default();
    variables.apply_catalog(initial_catalog(&state).await);

    // Nothing changed since the snapshot → no re-send.
    assert!(!refresh_catalog(&state, &mut variables).await);

    // A config write that does not touch names/kinds (a scene transition — like
    // an element edit) bumps config_revision but leaves the catalog identical.
    let longer = SceneEdit {
        transition_ms: Some(Some(250)),
        ..SceneEdit::default()
    };
    state.graphics().scenes.edit(base, longer).await.unwrap();
    assert!(!refresh_catalog(&state, &mut variables).await);

    // A new overlay scene → re-send, and the stored catalog carries it.
    seed_scene(&state, "t814-refresh", "Logo", SceneKind::Overlay).await;
    assert!(refresh_catalog(&state, &mut variables).await);
    let stored = serde_json::to_value(variables.catalog()).unwrap();
    assert_eq!(
        scenes_of(&stored, "t814-refresh"),
        pairs(&[
            ("Chvaly", "base"),
            ("Verse", "overlay"),
            ("Logo", "overlay")
        ]),
    );

    // A renamed base scene → re-send.
    let renamed = SceneEdit {
        name: Some("Chvály".to_string()),
        ..SceneEdit::default()
    };
    state.graphics().scenes.edit(base, renamed).await.unwrap();
    assert!(refresh_catalog(&state, &mut variables).await);
    let stored = serde_json::to_value(variables.catalog()).unwrap();
    assert_eq!(scenes_of(&stored, "t814-refresh")[0].0, "Chvály");
}

/// #1022: the catalog lists the presets (name + active), a new preset re-sends
/// it, and `stream_preset_switch` switches every output by preset NAME.
#[tokio::test]
async fn presets_are_in_the_catalog_and_switch_by_name() {
    let state = with_companion(false).await;
    let (base, _overlay) = seed_stream(&state, "t1022-cat").await;
    let mut variables = CompanionVariableState::default();
    variables.apply_catalog(initial_catalog(&state).await);
    let stored = serde_json::to_value(variables.catalog()).unwrap();
    assert_eq!(stored["presets"][0]["name"], "Predvolený");
    assert_eq!(stored["presets"][0]["active"], true);

    let presets = &state.graphics().presets;
    let first = presets.list().await.unwrap()[0].id;
    let concert = NewPreset {
        name: "Vianočný koncert".to_string(),
        from_preset_id: Some(first),
    };
    presets.add(concert).await.unwrap();
    assert!(refresh_catalog(&state, &mut variables).await);
    let stored = serde_json::to_value(variables.catalog()).unwrap();
    assert_eq!(stored["presets"][1]["name"], "Vianočný koncert");

    let command = match super::protocol::parse_command(
        "stream_preset_switch",
        serde_json::json!({ "preset": " vianočný KONCERT " }),
    ) {
        Ok(CompanionCommand::Stream(command)) => command,
        _ => panic!("expected a stream command"),
    };
    super::stream::execute_stream_command(&state, command)
        .await
        .unwrap();
    let presets = presets.list().await.unwrap();
    let active = presets.iter().find(|preset| preset.is_active).unwrap();
    assert_eq!(active.name, "Vianočný koncert");
    // The linked base scene is the same scene (nothing remembered → cleared).
    let outputs = &state.graphics().outputs;
    let def = outputs.read("t1022-cat", None).await.unwrap();
    assert!(def.scenes.iter().any(|s| s.id == base));
    assert!(super::protocol::parse_command(
        "stream_preset_switch",
        serde_json::json!({ "preset": "  " })
    )
    .is_err());
    let unknown = match super::protocol::parse_command(
        "stream_preset_switch",
        serde_json::json!({ "preset": "Neexistuje" }),
    ) {
        Ok(CompanionCommand::Stream(command)) => command,
        _ => panic!("expected a stream command"),
    };
    assert!(super::stream::execute_stream_command(&state, unknown)
        .await
        .is_err());
}

/// The next JSON text frame from the companion socket (non-text frames skipped).
pub(super) async fn next_frame(ws: &mut ClientWs) -> Value {
    loop {
        let frame = timeout(Duration::from_secs(10), ws.next())
            .await
            .expect("timed out waiting for a companion frame")
            .expect("companion socket closed")
            .expect("companion socket error");
        if let WsMessage::Text(text) = frame {
            return serde_json::from_str(text.as_str()).expect("JSON frame");
        }
    }
}

/// Read frames until the next `catalog` message (other message types — welcome,
/// variables, nameplates — are skipped).
async fn next_catalog(ws: &mut ClientWs) -> Value {
    loop {
        let frame = next_frame(ws).await;
        if frame["type"] == "catalog" {
            return frame;
        }
    }
}

// The real `/companion/ws` session: the catalog arrives on connect, a
// catalog-neutral config write sends NOTHING (proved with an ordering barrier),
// and a scene add re-sends it.
// Multi-thread runtime: a real axum server + a real WS client run concurrently
// (same reason as `router/tests.rs::live_ws_connection_registers_stage_presence`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn companion_socket_sends_catalog_on_connect_and_resends_on_config_change() {
    let state = with_companion(true).await;
    let (base, _overlay) = seed_stream(&state, "t814-ws").await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = build_router(state.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let (mut ws, _resp) = tokio_tungstenite::connect_async(format!("ws://{addr}/companion/ws"))
        .await
        .unwrap();
    let hello = serde_json::json!({ "type": "hello", "client": "catalog-test" });
    ws.send(WsMessage::Text(hello.to_string().into()))
        .await
        .unwrap();

    let first = next_catalog(&mut ws).await;
    assert!(
        first["layouts"]
            .as_array()
            .expect("layouts array")
            .iter()
            .any(|layout| layout["code"] == "api"),
        "{first}"
    );
    assert_eq!(
        scenes_of(&first, "t814-ws"),
        pairs(&[("Chvaly", "base"), ("Verse", "overlay")]),
    );

    // A catalog-neutral config write (a scene transition — like an element
    // edit): the pages are told of it, but the
    // re-resolved catalog is identical, so the session must send NO catalog.
    let longer = SceneEdit {
        transition_ms: Some(Some(250)),
        ..SceneEdit::default()
    };
    state.graphics().scenes.edit(base, longer).await.unwrap();
    // Ordering barrier: the session handles the live events one at a time in
    // their order, so the list of the nameplates arrives only AFTER the notify
    // above was fully handled. Any `catalog` frame before it means the neutral
    // write re-sent — the change gate in `handle_live_event` is broken.
    let output = COMPANIONS_OUTPUT.to_string();
    let changed = crate::live::LiveEvent::StreamNameplatesChanged { output };
    state.live_hub().publish(changed);
    loop {
        let frame = next_frame(&mut ws).await;
        assert_ne!(
            frame["type"], "catalog",
            "a catalog-neutral config write must send no catalog: {frame}"
        );
        if frame["type"] == "nameplates" {
            break;
        }
    }

    // A new overlay scene → the catalog is re-sent, carrying it.
    seed_scene(&state, "t814-ws", "Logo", SceneKind::Overlay).await;
    let second = next_catalog(&mut ws).await;
    assert_eq!(
        scenes_of(&second, "t814-ws"),
        pairs(&[
            ("Chvaly", "base"),
            ("Verse", "overlay"),
            ("Logo", "overlay")
        ]),
    );

    ws.close(None).await.unwrap();
    server.abort();
}
