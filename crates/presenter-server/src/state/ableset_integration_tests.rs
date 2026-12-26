//! #655 F10: `AppState`-level integration tests of the AbleSet mismatch
//! report. Same pattern as `sync_integration_tests.rs`: real `AppState`, real
//! (in-memory) DB, a real wiremock-backed AbleSet bridge.

use std::time::Duration;

use presenter_core::AbleSetSettingsDraft;
use presenter_persistence::SettingsAuditSource;

use super::AppState;

/// #601 end-to-end: a genuine title disagreement between the live setlist and
/// the library is in the status.
#[tokio::test]
async fn a_title_disagreement_is_in_the_status() {
    let state = AppState::in_memory().await.unwrap();
    let library = state.create_library("Hymnal").await.unwrap();
    let (_, _, presentation, _) = state
        .create_presentation(library.id, "017 Real Title", None)
        .await
        .unwrap();

    let mock_server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/api/setlist"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "activeSongId": null,
                "songs": [{ "id": "s1", "meta": { "name": "017 Different Title" } }]
            })),
        )
        .mount(&mock_server)
        .await;
    let addr = mock_server.address();

    let draft = AbleSetSettingsDraft {
        enabled: true,
        host: addr.ip().to_string(),
        osc_port: 39051,
        http_port: addr.port(),
        library_name: "Hymnal".to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(draft, SettingsAuditSource::HttpSetter, "test")
        .await
        .unwrap();

    // Wait for the live tracker to actually poll the mock AbleSet server.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if !state.ableset_bridge.setlist_song_titles().await.is_empty() {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "AbleSet setlist never populated from the mock server"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let resolved = state.resolve_ableset_presentation("017").await.unwrap();
    assert_eq!(resolved, Some(presentation.id));

    let status = state.ableset_status_snapshot().await;
    assert_eq!(status.mismatch_count, 1);
    assert_eq!(status.mismatches[0].number, "017");
    assert_eq!(status.mismatches[0].ableset_title, "017 Different Title");
    assert_eq!(status.mismatches[0].presenter_title, "017 Real Title");
}

/// #655 F16: a resolution attempt while AbleSet is disabled must still be
/// recorded in the ring buffer.
#[tokio::test]
async fn disabled_resolution_still_records_attempt_in_ring_buffer() {
    let state = AppState::in_memory().await.unwrap();
    // AbleSet is disabled by default on a fresh in-memory state
    // (`AbleSetSettingsDraft::default()`).
    let result = state.resolve_ableset_presentation("017").await.unwrap();
    assert_eq!(result, None);

    let snapshot = state.ableset_status_snapshot().await;
    assert_eq!(
        snapshot.recent_attempts.len(),
        1,
        "a disabled-path resolution attempt must still be recorded, not silently dropped"
    );
    assert!(!snapshot.recent_attempts[0].found);
}

/// #655 F7/F10: races many concurrent resolves (each capable of triggering
/// a rebuild) against concurrent explicit invalidations. Before F7, a
/// rebuild that lost the #639 CAS race simply dropped its result with no
/// retry; this proves the cache still converges to a correct, populated
/// state after the contention settles instead of getting stuck permanently
/// empty.
#[tokio::test]
async fn refresh_survives_concurrent_invalidate_races() {
    let state = AppState::in_memory().await.unwrap();
    let library = state.create_library("Hymnal").await.unwrap();
    let (_, _, presentation, _) = state
        .create_presentation(library.id, "001 Amazing Grace", None)
        .await
        .unwrap();

    let draft = AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: "Hymnal".to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(draft, SettingsAuditSource::HttpSetter, "test")
        .await
        .unwrap();

    let mut handles = Vec::new();
    for _ in 0..20 {
        let resolve_state = state.clone();
        handles.push(tokio::spawn(async move {
            let _ = resolve_state.resolve_ableset_presentation("001").await;
        }));
        let invalidate_state = state.clone();
        handles.push(tokio::spawn(async move {
            invalidate_state.invalidate_ableset_cache().await;
        }));
    }
    for handle in handles {
        handle.await.unwrap();
    }

    let resolved = state.resolve_ableset_presentation("001").await.unwrap();
    assert_eq!(
        resolved,
        Some(presentation.id),
        "cache must converge to a correct, populated state after concurrent invalidate races (#655 F7)"
    );
}
