//! #1009: a settings save must never hold up a push. Every show and Clear
//! takes the hosts lock while it holds the wall's order, so a `set_hosts`
//! that waited for one busy worker with that lock stopped every verse change.
//!
//! The host here is the worst case: its queue is full and nobody reads it
//! until the test does.

use super::driver::HostCommand;
use super::{BibleUpdate, HostEntry, ResolumeConnectionSnapshot, ResolumeRegistry};
use chrono::Utc;
use presenter_core::{ResolumeHost, ResolumeHostId};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, RwLock};
use tokio::time::timeout;

/// A push only copies a message into queues.
const PUSH_BOUND: Duration = Duration::from_secs(2);
/// For anything that must happen, however loaded the machine is.
const WAIT_BOUND: Duration = Duration::from_secs(10);

fn host_on(id: ResolumeHostId, port: u16) -> ResolumeHost {
    let now = Utc::now();
    let address = "127.0.0.1".to_string();
    ResolumeHost::new(id, "busy".to_string(), address, port, true, now, now)
}

/// A registry with one host on port 1 whose one-command queue is full.
async fn registry_with_a_busy_host() -> (
    ResolumeRegistry,
    ResolumeHostId,
    mpsc::Receiver<HostCommand>,
) {
    let registry = ResolumeRegistry::new().expect("registry");
    let id = ResolumeHostId::new();
    let (command_tx, command_rx) = mpsc::channel(1);
    command_tx
        .try_send(HostCommand::SiblingsChanged)
        .expect("fill the queue");
    let entry = HostEntry {
        config: host_on(id, 1),
        status: Arc::new(RwLock::new(ResolumeConnectionSnapshot::disabled())),
        command_tx,
        handle: tokio::spawn(std::future::pending()),
    };
    registry.hosts.write().await.insert(id, entry);
    (registry, id, command_rx)
}

async fn push(registry: &ResolumeRegistry) {
    let push = registry.bible_update(BibleUpdate::from_slide_output(None));
    timeout(PUSH_BOUND, push)
        .await
        .expect("a push waited for another host's full queue");
}

/// The ports of the new configurations, in the order the worker gets them.
async fn next_ports(commands: &mut mpsc::Receiver<HostCommand>, count: usize) -> Vec<u16> {
    let mut ports = Vec::new();
    while ports.len() < count {
        let next = timeout(WAIT_BOUND, commands.recv()).await;
        match next.expect("the worker never got its new configuration") {
            Some(HostCommand::RefreshConfig(host)) => ports.push(host.port),
            Some(_) => {}
            None => panic!("the queue was closed"),
        }
    }
    ports
}

#[tokio::test]
async fn a_changed_host_with_a_full_queue_never_holds_up_a_push() {
    let (registry, id, mut commands) = registry_with_a_busy_host().await;
    let saving = {
        let registry = registry.clone();
        tokio::spawn(async move { registry.set_hosts(vec![host_on(id, 2)]).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;

    push(&registry).await;

    assert_eq!(next_ports(&mut commands, 1).await, [2]);
    let saved = timeout(WAIT_BOUND, saving).await;
    assert!(matches!(saved, Ok(Ok(()))), "{saved:?}");
}

#[tokio::test]
async fn a_removed_host_with_a_full_queue_never_holds_up_a_push() {
    let (registry, id, commands) = registry_with_a_busy_host().await;
    let removing = {
        let registry = registry.clone();
        tokio::spawn(async move { registry.set_hosts(Vec::new()).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;

    push(&registry).await;

    let removed = timeout(WAIT_BOUND, removing).await;
    assert!(matches!(removed, Ok(Ok(()))), "{removed:?}");
    assert!(!registry.hosts.read().await.contains_key(&id));
    drop(commands);
}

#[tokio::test]
async fn two_saves_reach_a_busy_worker_in_order() {
    let (registry, id, mut commands) = registry_with_a_busy_host().await;
    let mut saves = Vec::new();
    for port in [2, 3] {
        let registry = registry.clone();
        let save = async move { registry.set_hosts(vec![host_on(id, port)]).await };
        saves.push(tokio::spawn(save));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    push(&registry).await;

    assert_eq!(next_ports(&mut commands, 2).await, [2, 3]);
    for save in saves {
        let saved = timeout(WAIT_BOUND, save).await;
        assert!(matches!(saved, Ok(Ok(()))), "{saved:?}");
    }
    let config = &registry.hosts.read().await[&id].config;
    assert_eq!(config.port, 3);
}

#[tokio::test]
async fn a_save_whose_client_went_away_still_reaches_the_worker() {
    let (registry, id, mut commands) = registry_with_a_busy_host().await;
    let save = registry.set_hosts(vec![host_on(id, 2)]);
    let aborted = timeout(Duration::from_millis(100), save).await;
    assert!(aborted.is_err(), "the save must be waiting for the queue");

    push(&registry).await;
    assert_eq!(next_ports(&mut commands, 1).await, [2]);
}
