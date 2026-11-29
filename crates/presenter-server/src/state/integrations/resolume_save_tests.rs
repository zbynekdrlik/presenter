//! #1009 second review: a save of the Resolume hosts is one ordered task.
//! The database write, the read of the list, the update and its delivery
//! run in order under the registry's `host_changes`, so a client that goes
//! away loses nothing and an older list is never applied last. Every
//! endpoint that saves hosts (create, update, delete) is checked.

use crate::state::AppState;
use presenter_core::{ResolumeHost, ResolumeHostDraft, ResolumeHostId};
use presenter_persistence::SettingsAuditSource;
use std::time::Duration;
use tokio::time::{sleep, timeout};

/// Long enough for a save to get to its database write and its wait.
const SETTLE: Duration = Duration::from_millis(200);
/// For anything that must happen, however loaded the machine is.
const WAIT_BOUND: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy)]
enum Save {
    Create,
    Update,
    Delete,
}

const SAVES: [Save; 3] = [Save::Create, Save::Update, Save::Delete];

/// Port 1: nobody answers, the worker only retries.
fn draft(port: u16) -> ResolumeHostDraft {
    // Labels are unique.
    ResolumeHostDraft::new(format!("Arena {port}"), "127.0.0.1", port)
}

/// A server with one host, known to the database and the registry.
async fn one_host() -> (AppState, ResolumeHostId) {
    let state = AppState::in_memory().await.expect("state");
    let source = SettingsAuditSource::HttpSetter;
    let host = state.create_resolume_host(draft(1), source, "test").await;
    (state, host.expect("create host").id)
}

async fn save(state: AppState, save: Save, id: ResolumeHostId) -> anyhow::Result<()> {
    let source = SettingsAuditSource::HttpSetter;
    match save {
        Save::Create => state
            .create_resolume_host(draft(2), source, "test")
            .await
            .map(drop),
        Save::Update => state
            .update_resolume_host(id, draft(2), source, "test")
            .await
            .map(drop),
        Save::Delete => state.delete_resolume_host(id, source, "test").await,
    }
}

fn sorted(mut hosts: Vec<ResolumeHost>) -> Vec<(ResolumeHostId, u16)> {
    hosts.sort_by_key(|host| host.id.to_string());
    hosts.into_iter().map(|host| (host.id, host.port)).collect()
}

async fn saved(state: &AppState) -> Vec<(ResolumeHostId, u16)> {
    sorted(state.list_resolume_hosts().await.expect("list hosts"))
}

async fn configured(state: &AppState) -> Vec<(ResolumeHostId, u16)> {
    sorted(state.resolume_registry.configured_hosts().await)
}

/// The database has changed from `before` and the registry has what the
/// database has, in time.
async fn wait_until_configured(state: &AppState, before: &[(ResolumeHostId, u16)], what: &str) {
    let deadline = tokio::time::Instant::now() + WAIT_BOUND;
    while saved(state).await == before || configured(state).await != saved(state).await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{what}: the save was lost"
        );
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_save_whose_client_went_away_is_still_applied() {
    for kind in SAVES {
        let (state, id) = one_host().await;
        // Another save is still being delivered.
        let busy = state.resolume_registry.hold_host_changes().await;
        let saving = tokio::spawn(save(state.clone(), kind, id));
        sleep(SETTLE).await;
        // The client disconnects: axum drops the handler's future.
        saving.abort();
        drop(busy);
        let before = vec![(id, 1)];
        wait_until_configured(&state, &before, &format!("{kind:?}")).await;
        assert_ne!(saved(&state).await, before, "{kind:?}: never written");
    }
}

#[tokio::test]
async fn a_save_writes_only_after_the_save_before_it() {
    for kind in SAVES {
        let (state, id) = one_host().await;
        let before = saved(&state).await;
        let busy = state.resolume_registry.hold_host_changes().await;
        let saving = tokio::spawn(save(state.clone(), kind, id));
        sleep(SETTLE).await;
        // Written now, its list could be applied before an older one.
        assert_eq!(saved(&state).await, before, "{kind:?}: written too early");
        drop(busy);
        let result = timeout(WAIT_BOUND, saving).await;
        assert!(matches!(result, Ok(Ok(Ok(())))), "{kind:?}: {result:?}");
        assert_ne!(saved(&state).await, before, "{kind:?}");
        assert_eq!(configured(&state).await, saved(&state).await, "{kind:?}");
    }
}

#[tokio::test]
async fn a_refused_save_changes_nothing_and_frees_the_next_one() {
    let (state, _) = one_host().await;
    let source = SettingsAuditSource::HttpSetter;
    let missing = ResolumeHostId::new();
    let refused = state.update_resolume_host(missing, draft(3), source, "test");
    assert!(refused.await.is_err());
    let deleted = state.delete_resolume_host(missing, source, "test").await;
    assert!(deleted.is_err());
    let created = timeout(WAIT_BOUND, save(state.clone(), Save::Create, missing)).await;
    assert!(matches!(created, Ok(Ok(()))), "{created:?}");
    assert_eq!(configured(&state).await, saved(&state).await);
}
