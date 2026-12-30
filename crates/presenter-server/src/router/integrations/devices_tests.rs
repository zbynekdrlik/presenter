//! A wall and a television of the settings: added, changed, removed.

use std::net::{TcpListener, UdpSocket};

use axum::http::{Method, StatusCode};
use presenter_api::devices::ableton::{ReadAbleSet, ReadLastNote, SetAbleSet};
use presenter_api::devices::displays::{
    AddDisplay, DeleteDisplay, DisplayDraft, EditDisplay, ListDisplays,
};
use presenter_api::devices::walls::{AddWall, DeleteWall, EditWall, ListWalls};
use presenter_core::{ResolumeHostDraft, DEFAULT_LAUNCH_PACKAGE};
use serde_json::json;

use crate::ableset::fake::silent;
use crate::android_stage::AndroidStageConfig;
use crate::config::ServerConfig;
use crate::router::asked::{asked, raw};
use crate::state::AppState;
use presenter_kit::Env;

#[tokio::test]
async fn a_wall_is_added_changed_and_removed() {
    let state = AppState::in_memory().await.unwrap();
    assert_eq!(asked(&state, ListWalls, (), ()).await, Ok(vec![]));

    let mut draft = ResolumeHostDraft {
        label: "Arena".to_string(),
        host: "resolume.lan".to_string(),
        port: 8090,
        is_enabled: true,
    };
    let wall = asked(&state, AddWall, (), draft.clone()).await.unwrap();
    assert_eq!(wall.label, "Arena");
    assert_eq!(wall.host, "resolume.lan");
    assert_eq!(wall.port, 8090);
    assert!(wall.is_enabled);
    let walls = asked(&state, ListWalls, (), ()).await.unwrap();
    assert_eq!(walls.len(), 1);

    draft.label = "Arena North".to_string();
    draft.is_enabled = false;
    let changed = asked(&state, EditWall, wall.id, draft).await.unwrap();
    assert_eq!(changed.label, "Arena North");
    assert_eq!(changed.host, "resolume.lan");
    assert!(!changed.is_enabled);

    asked(&state, DeleteWall, wall.id, ()).await.unwrap();
    assert_eq!(asked(&state, ListWalls, (), ()).await, Ok(vec![]));
}

#[tokio::test]
async fn a_television_is_added_changed_and_removed() {
    let no_adb = Env::of(&[("PRESENTER_ANDROID_ADB_BIN", "true")]);
    let mut config = ServerConfig::for_tests("sqlite::memory:");
    config.android_stage = AndroidStageConfig::read(&no_adb);
    let state = AppState::in_memory_with(&config).await.unwrap();
    let before = asked(&state, ListDisplays, (), ()).await.unwrap();

    let kiosk = "com.fullykiosk.videokiosk/de.ozerov.fully.MainActivity";
    let draft = DisplayDraft {
        label: "Stage Left".to_string(),
        host: "test-stage.invalid".to_string(),
        port: 5555,
        launch_component: Some(kiosk.to_string()),
        is_enabled: true,
    };
    let added = asked(&state, AddDisplay, (), draft).await.unwrap();
    assert_eq!(added.label, "Stage Left");
    assert_eq!(added.host, "test-stage.invalid");
    assert_eq!(added.port, 5555);
    assert_eq!(added.launch_component, kiosk);
    let displays = asked(&state, ListDisplays, (), ()).await.unwrap();
    assert_eq!(displays.len(), before.len() + 1);
    assert!(displays.iter().any(|display| display.id == added.id));

    let draft = DisplayDraft {
        label: "Stage Right".to_string(),
        host: "other-stage.invalid".to_string(),
        port: 5566,
        launch_component: Some("com.example/.Main".to_string()),
        is_enabled: false,
    };
    let changed = asked(&state, EditDisplay, added.id, draft).await.unwrap();
    assert_eq!(changed.label, "Stage Right");
    assert_eq!(changed.host, "other-stage.invalid");
    assert_eq!(changed.port, 5566);
    assert_eq!(changed.launch_component, "com.example/.Main");
    assert!(!changed.is_enabled);

    asked(&state, DeleteDisplay, added.id, ()).await.unwrap();
    let displays = asked(&state, ListDisplays, (), ()).await.unwrap();
    assert_eq!(displays.len(), before.len());
    assert!(displays.iter().all(|display| display.id != added.id));
}

/// The settings name no app to open (#879).
#[tokio::test]
async fn a_television_opens_our_app_until_another_one_is_named_and_then_keeps_it() {
    let state = AppState::in_memory().await.unwrap();
    let base = "/integrations/android-stage/displays";
    let new = json!({ "label": "Stage New", "host": "new-stage.invalid" });
    let (status, new) = raw(&state, Method::POST, base, Some(new)).await;
    assert_eq!(status, StatusCode::OK, "{new}");
    assert_eq!(new["launchComponent"], DEFAULT_LAUNCH_PACKAGE);

    let custom = json!({
        "label": "Stage Custom",
        "host": "custom-stage.invalid",
        "launchComponent": "com.example/.Main",
    });
    let (status, custom) = raw(&state, Method::POST, base, Some(custom)).await;
    assert_eq!(status, StatusCode::OK, "{custom}");
    let address = format!("{base}/{}", custom["id"].as_str().unwrap());
    let renamed = json!({ "label": "Stage Renamed", "host": "custom-stage.invalid" });
    let (status, renamed) = raw(&state, Method::PUT, &address, Some(renamed)).await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["label"], "Stage Renamed");
    assert_eq!(renamed["launchComponent"], "com.example/.Main");
}

/// #1142: the setting was stored first and the port taken after it. A port that
/// another program has then stayed in the settings, with nobody listening.
#[tokio::test]
async fn a_port_that_another_program_has_is_refused_and_nothing_changes() {
    let state = AppState::in_memory().await.unwrap();
    let mut ableton = silent("Hymns");
    let before = asked(&state, SetAbleSet, (), ableton.clone())
        .await
        .unwrap();
    let theirs = UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = theirs.local_addr().unwrap().port();
    let refusal = |port: u16| {
        let words = format!("Port {port} sa nedá použiť, zadaj iný");
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "message": words }),
        )
    };

    ableton.osc_port = port;
    let ask = serde_json::to_value(&ableton).unwrap();
    let address = "/integrations/ableset/settings";
    let answer = raw(&state, Method::PUT, address, Some(ask)).await;
    assert_eq!(answer, refusal(port));
    let stored = asked(&state, ReadAbleSet, (), ()).await.unwrap();
    assert_eq!(stored, before);
    let notes = asked(&state, ReadLastNote, (), ()).await.unwrap();
    assert_eq!(
        (notes.listening, notes.listen_port),
        (true, before.osc_port)
    );

    let theirs = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = theirs.local_addr().unwrap().port();
    let ask = json!({ "companionEnabled": true, "companionPort": port });
    let answer = raw(&state, Method::POST, "/settings/features", Some(ask)).await;
    assert_eq!(answer, refusal(port));
}

/// The same port again leaves the listener alone: a song that is just starting
/// would lose its first note.
#[tokio::test]
async fn a_setting_beside_the_port_does_not_stop_the_notes() {
    let state = AppState::in_memory().await.unwrap();
    let mut ableton = silent("Hymns");
    asked(&state, SetAbleSet, (), ableton.clone())
        .await
        .unwrap();
    ableton.library_name = "Psalms".to_string();
    asked(&state, SetAbleSet, (), ableton.clone())
        .await
        .unwrap();
    let notes = asked(&state, ReadLastNote, (), ()).await.unwrap();
    assert!(notes.listening && notes.last_error.is_none());

    ableton.enabled = false;
    asked(&state, SetAbleSet, (), ableton.clone())
        .await
        .unwrap();
    let free_again = UdpSocket::bind(("0.0.0.0", ableton.osc_port));
    assert!(free_again.is_ok(), "nobody listens any more");
}
