#[cfg(test)]
mod backoff_tests;
mod batch;
mod bible_clear;
mod bible_clear_cover;
mod bible_clear_cover_memory;
#[cfg(test)]
mod bible_clear_cover_memory_tests;
#[cfg(test)]
mod bible_clear_cover_refetch_tests;
#[cfg(test)]
mod bible_clear_cover_step_tests;
#[cfg(test)]
mod bible_clear_cover_tests;
#[cfg(test)]
mod bible_clear_cover_worker_tests;
#[cfg(test)]
mod bible_clear_deck_tests;
#[cfg(test)]
mod bible_clear_tests;
mod clip_map;
mod driver;
mod error_kind;
mod handlers;
#[cfg(test)]
mod keepalive_tests;
mod lane_seed;
#[cfg(test)]
mod latency_tests;
mod mapping_refresh;
#[cfg(test)]
mod mapping_refresh_tests;
mod port_claims;
mod port_drift;
#[cfg(test)]
mod port_drift_claim_tests;
#[cfg(test)]
mod port_drift_integration_tests;
#[cfg(test)]
mod port_drift_sibling_tests;
mod provisional_mapping;
#[cfg(test)]
mod provisional_mapping_tests;
#[cfg(test)]
mod provisional_schedule_tests;
#[cfg(test)]
mod set_hosts_queue_tests;
mod types;
#[cfg(test)]
mod untagged_clip_tests;
mod untagged_clips;

use anyhow::anyhow;
use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use presenter_core::{BibleSlideOutput, ResolumeHost, ResolumeHostId};
use presenter_persistence::{Repository, ResolumePushAuditEntry};
use reqwest::Client;
use serde::Serialize;
use std::future::Future;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio::task::JoinHandle;
use tracing::{error, warn};
use uuid::Uuid;

pub(crate) use error_kind::ResolumeErrorKind;
pub(crate) use mapping_refresh::MappingRefreshResult;

use driver::{run_host_worker, HostCommand};
use port_claims::{DroppedSeed, PortClaims};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const HOST_COMMAND_CAPACITY: usize = 16;
/// Bounded buffer for per-push audit rows (#483). `try_send` drops rows when
/// full so the push path never blocks on the DB writer.
const AUDIT_CHANNEL_CAPACITY: usize = 512;
/// #564: bounded buffer for port-drift discovery/heal-back events — tiny and
/// infrequent (at most one per host per backoff attempt while a drift
/// persists), so a small capacity is ample.
const PORT_DRIFT_CHANNEL_CAPACITY: usize = 32;
/// How long to collect per-host completions for one slide before emitting the
/// cross-host perceived-latency line. Slides during singing are >1 s apart, so
/// a 2 s window captures all hosts (incl. a slow ~655 ms one) without colliding
/// with the next slide's correlation id.
const PERCEIVED_FLUSH_AFTER: Duration = Duration::from_secs(2);
const PERCEIVED_SWEEP_INTERVAL: Duration = Duration::from_millis(500);
/// #489: retention for the append-only `resolume_push_audit` table. The writer
/// task prunes on this cadence (and once at startup): rows older than
/// `AUDIT_RETENTION_DAYS` go, and if still over `AUDIT_RETENTION_MAX_ROWS` the
/// oldest beyond the cap are dropped. Both bounds keep the table from growing
/// unbounded over months of services without losing recent diagnostics.
const AUDIT_PRUNE_INTERVAL: Duration = Duration::from_secs(3600);
const AUDIT_RETENTION_DAYS: i64 = 30;
const AUDIT_RETENTION_MAX_ROWS: u64 = 10_000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResolumeConnectionState {
    Disabled,
    Connecting,
    Connected,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolumeConnectionSnapshot {
    pub state: ResolumeConnectionState,
    pub last_success: Option<DateTime<Utc>>,
    pub last_latency_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// #563c: timeout / connect-refused / connect-other / reset / other —
    /// distinguishes the FAILURE CLASS, not just its text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_kind: Option<ResolumeErrorKind>,
    pub consecutive_failures: u32,
    pub last_attempt: Option<DateTime<Utc>>,
    pub error_since: Option<DateTime<Utc>>,
    /// #563d: absolute time the next retry is allowed, while in a post-error
    /// backoff window. Stored as an absolute instant (not a pre-computed
    /// "seconds remaining") so [`Self::next_retry_in_secs`] is always fresh
    /// at read time instead of going stale between the write and the poll.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_retry_at: Option<DateTime<Utc>>,
    /// #564: the runtime-discovered port, when a port-drift probe found
    /// Resolume actually listening somewhere other than the host's
    /// configured `port`. `None` means "dialing the configured port".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_port: Option<u16>,
    /// #563g/h: expected clip names missing from the last-fetched
    /// composition (e.g. `"#timer"`, `"#song-name"`) — empty when nothing is
    /// missing, or nothing has been fetched yet.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub missing_clips: Vec<String>,
}

impl ResolumeConnectionSnapshot {
    pub fn disabled() -> Self {
        Self {
            state: ResolumeConnectionState::Disabled,
            last_success: None,
            last_latency_ms: None,
            last_error: None,
            last_error_kind: None,
            consecutive_failures: 0,
            last_attempt: None,
            error_since: None,
            next_retry_at: None,
            active_port: None,
            missing_clips: Vec::new(),
        }
    }

    /// #563d: seconds until the next retry is allowed, or `None` when not in
    /// a backoff window. Clamped at 0 rather than going negative when read
    /// slightly after the retry became due.
    pub fn next_retry_in_secs(&self, now: DateTime<Utc>) -> Option<i64> {
        self.next_retry_at.map(|at| (at - now).num_seconds().max(0))
    }
}

#[derive(Debug, Clone)]
pub struct StageUpdate {
    pub current_main: Option<String>,
    pub current_translation: Option<String>,
    pub song_name: Option<String>,
    pub band_name: Option<String>,
    /// When the StageUpdate was enqueued for delivery to host workers.
    /// Used to measure queue-wait latency in the worker. Populated by
    /// `ResolumeRegistry::stage_update` if not set by the producer.
    pub enqueued_at: Option<Instant>,
    /// Correlation ID joining the server-side "stage click timing" log line
    /// with the per-host "resolume stage timing" log line.
    /// Populated by Task 3 click-path instrumentation; read by Task 4 worker.
    pub correlation_id: Option<Uuid>,
}

/// One Bible push to the Resolume hosts: the verse every path shows
/// (`/bible/trigger-slide`, a prepared slide, the legacy `/bible/trigger`
/// of Companion and the AI, #850 A2b), or `None` for a clear.
#[derive(Debug, Clone)]
pub struct BibleUpdate {
    pub slide_output: Option<BibleSlideOutput>,
}

impl BibleUpdate {
    /// The one way to build a Bible push: a shown verse or a clear.
    pub fn from_slide_output(output: Option<BibleSlideOutput>) -> Self {
        Self {
            slide_output: output,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TimerFrame {
    pub formatted: String,
}

impl TimerFrame {
    pub fn new(formatted: String) -> Self {
        Self { formatted }
    }
}

/// #564: one discovered port-drift (or heal-back, when `new_port` is `None`)
/// event, sent from a host worker to the DB-backed writer task so
/// persistence never blocks the hot path.
#[derive(Debug, Clone)]
pub(crate) struct PortDriftEvent {
    pub(crate) host_id: ResolumeHostId,
    #[allow(dead_code)] // carried for future audit/log enrichment
    pub(crate) old_port: Option<u16>,
    pub(crate) new_port: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct ResolumeRegistry {
    client: Client,
    hosts: Arc<RwLock<HashMap<ResolumeHostId, HostEntry>>>,
    /// #1009: one `set_hosts` at a time, until its workers have their new
    /// configurations, so two saves reach a worker in order. No push
    /// ever takes it, unlike `hosts`.
    host_changes: Arc<Mutex<()>>,
    /// Non-blocking sink for per-push audit rows (#483). Set once via
    /// [`ResolumeRegistry::attach_audit_writer`] (the registry is constructed
    /// before the DB-backed writer is available, then the writer is attached
    /// before the first host is spawned). Empty in unit tests built via `new()`.
    /// `Arc<OnceLock>` so all clones of the registry share the same sink.
    audit_tx: Arc<OnceLock<mpsc::Sender<ResolumePushAuditEntry>>>,
    /// #564: non-blocking sink for port-drift persistence, wired alongside
    /// `audit_tx` by the same [`ResolumeRegistry::attach_audit_writer`] call
    /// (same Repository, same call site).
    port_drift_tx: Arc<OnceLock<mpsc::Sender<PortDriftEvent>>>,
    /// #813: which ports each host owns, rebuilt by `set_hosts` and shared
    /// with every host worker, so a port-drift probe never adopts another
    /// host's Arena on the same machine (`port_claims.rs`).
    port_claims: PortClaims,
}

#[derive(Debug)]
struct HostEntry {
    config: ResolumeHost,
    status: Arc<RwLock<ResolumeConnectionSnapshot>>,
    command_tx: mpsc::Sender<HostCommand>,
    handle: JoinHandle<()>,
}

/// A host edit the worker must apply with `HostCommand::RefreshConfig`
/// (a new dial target, or enabling/disabling). A label edit is not one.
fn dial_target_changed(current: &ResolumeHost, next: &ResolumeHost) -> bool {
    current.host != next.host || current.port != next.port || current.is_enabled != next.is_enabled
}

/// #813: tell a running worker that its siblings changed. `set_hosts` holds
/// the hosts lock that every stage/Bible/timer push needs, so it never waits
/// on a busy worker's full queue for this: the command then goes out from a
/// task. A late delivery is still right, the check reads the current table.
fn notify_siblings_changed(command_tx: &mpsc::Sender<HostCommand>) {
    if let Err(mpsc::error::TrySendError::Full(command)) =
        command_tx.try_send(HostCommand::SiblingsChanged)
    {
        let command_tx = command_tx.clone();
        tokio::spawn(async move {
            let _ = command_tx.send(command).await;
        });
    }
}

/// The HTTP client for every Resolume request: the host workers (probe,
/// composition, text PUTs, clip connects) and the settings "Test" button.
///
/// #808: it never reuses a connection (`pool_max_idle_per_host(0)`). Arena
/// closes idle keep-alive connections at irregular times (on SNV after 2 min,
/// then after 30 s). A pooled client then writes the next request onto a socket
/// Arena is closing and gets `connection closed before message completed`.
/// SNV logged 2671 of these in 2 days. Each one is an ERROR line, a status flip
/// and a #484 backoff window that skips pushes, so a lyric line can be lost.
/// A fresh LAN TCP connect costs well under a millisecond, which is negligible
/// next to the #483 latency budget. Retrying on that error is not an option: a
/// clip `connect` POST is not idempotent and would re-trigger the clip. An idle
/// timeout cannot be tuned either, because Arena's close timing is irregular.
fn resolume_http_client() -> anyhow::Result<Client> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|e| anyhow!("failed to build the Resolume HTTP client: {e}"))
}

impl ResolumeRegistry {
    pub fn new() -> anyhow::Result<Self> {
        let client = resolume_http_client()?;
        Ok(Self {
            client,
            hosts: Arc::new(RwLock::new(HashMap::new())),
            host_changes: Arc::new(Mutex::new(())),
            audit_tx: Arc::new(OnceLock::new()),
            port_drift_tx: Arc::new(OnceLock::new()),
            port_claims: PortClaims::default(),
        })
    }

    /// #483/#564: wire the DB-backed per-push audit writer AND the port-drift
    /// persistence writer (idempotent, both share this one Repository). Spawns
    /// background tasks that persist each push-audit row / port-drift event
    /// without ever blocking the hot path (`try_send`). MUST be called before
    /// hosts are spawned (i.e. before `set_hosts`) so workers pick up both
    /// sinks. Repeated calls are no-ops.
    pub fn attach_audit_writer(&self, repo: Repository) {
        if self.audit_tx.get().is_none() {
            let (tx, rx) = mpsc::channel(AUDIT_CHANNEL_CAPACITY);
            // If a concurrent caller won the race, drop our channel (its
            // writer task exits when the sender drops) and keep the installed
            // one.
            if self.audit_tx.set(tx).is_ok() {
                spawn_audit_writer(repo.clone(), rx);
            }
        }
        if self.port_drift_tx.get().is_none() {
            let (tx, rx) = mpsc::channel(PORT_DRIFT_CHANNEL_CAPACITY);
            if self.port_drift_tx.set(tx).is_ok() {
                spawn_port_drift_writer(repo, rx);
            }
        }
    }

    /// Start, reconfigure and stop the host workers. Returns once every
    /// worker has its new configuration in its queue.
    pub async fn set_hosts(&self, hosts: Vec<ResolumeHost>) {
        let set = self.change_hosts(|| async move { Ok(((), hosts)) }).await;
        if let Err(err) = set {
            error!(?err, "resolume host configurations were not delivered");
        }
    }

    /// #1009: one save of the host list as ONE task, in order under
    /// `host_changes`: `save` (the database write and the read of the list
    /// after it), the update, and the delivery to the workers. It is
    /// spawned, so a caller that goes away (a client that disconnects)
    /// stops none of it, and a list is never applied after a newer one. A
    /// refused save (`Err`) changes nothing.
    ///
    /// The hosts lock, which every push needs, is never held while this
    /// waits for a worker's full queue: a show or Clear waits for that lock
    /// while it holds the wall's order. No push takes `host_changes`.
    pub async fn change_hosts<T, F, Fut>(&self, save: F) -> anyhow::Result<T>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<(T, Vec<ResolumeHost>)>> + Send + 'static,
        T: Send + 'static,
    {
        let registry = self.clone();
        let task = tokio::spawn(async move {
            let changes = registry.host_changes.clone().lock_owned().await;
            let (saved, hosts) = save().await?;
            let refreshes = registry.apply_hosts(hosts).await;
            let sends = refreshes.into_iter().map(|(command_tx, host)| async move {
                // Closed: the worker has ended, nobody needs it.
                let _ = command_tx.send(HostCommand::RefreshConfig(host)).await;
            });
            join_all(sends).await;
            drop(changes);
            Ok(saved)
        });
        task.await
            .map_err(|err| anyhow::anyhow!("the resolume host save ended early: {err}"))?
    }

    /// What another save holds while its configurations are delivered.
    #[cfg(test)]
    pub(crate) async fn hold_host_changes(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.host_changes.clone().lock_owned().await
    }

    /// The hosts the workers are configured with.
    #[cfg(test)]
    pub(crate) async fn configured_hosts(&self) -> Vec<ResolumeHost> {
        let hosts = self.hosts.read().await;
        hosts.values().map(|entry| entry.config.clone()).collect()
    }

    /// Everything that needs the hosts lock and never waits for a worker;
    /// returns the configurations that still have to be sent.
    async fn apply_hosts(
        &self,
        hosts: Vec<ResolumeHost>,
    ) -> Vec<(mpsc::Sender<HostCommand>, ResolumeHost)> {
        let mut refreshes = Vec::new();
        let mut guard = self.hosts.write().await;
        let mut desired: HashMap<ResolumeHostId, ResolumeHost> =
            hosts.into_iter().map(|host| (host.id, host)).collect();

        // #813: before any worker starts or is reconfigured, so each one's
        // port check sees every sibling. A host whose worker keeps running
        // unchanged keeps the port it adopted at runtime. A persisted active
        // port another host owns is dropped before its worker is seeded.
        let dropped = self.port_claims.rebuild(desired.values(), |host| {
            guard
                .get(&host.id)
                .is_some_and(|entry| !dial_target_changed(&entry.config, host))
        });
        self.start_dropped_seeds_on_configured_port(&mut desired, &dropped);

        // Stop hosts that no longer exist
        let existing_ids: Vec<_> = guard.keys().copied().collect();
        for id in existing_ids {
            if !desired.contains_key(&id) {
                if let Some(entry) = guard.remove(&id) {
                    // Never waits: the abort ends it, whatever is in its queue.
                    let _ = entry.command_tx.try_send(HostCommand::Shutdown);
                    entry.handle.abort();
                }
            }
        }

        // Add or update entries
        for (id, host) in desired.drain() {
            match guard.get_mut(&id) {
                Some(entry) => {
                    if dial_target_changed(&entry.config, &host) {
                        debug_assert!(
                            self.port_claims.contains(id),
                            "#813: the port claims are rebuilt before RefreshConfig"
                        );
                        refreshes.push((entry.command_tx.clone(), host.clone()));
                        entry.config = host;
                        continue;
                    }
                    // #813: a sibling may have been added, re-pointed or
                    // removed; the worker drops a port that is now a
                    // sibling's.
                    notify_siblings_changed(&entry.command_tx);
                    if entry.config.label != host.label {
                        entry.config = host;
                    }
                }
                None => {
                    let entry = self.spawn_host(host);
                    guard.insert(id, entry);
                }
            }
        }
        refreshes
    }

    /// #813: `PortClaims::rebuild` did not keep these persisted active ports:
    /// another host on the same machine owns each one. The host's worker is
    /// seeded from `desired`, so it starts on its configured port, and the
    /// clear is persisted like a heal-back (best-effort, `try_send`).
    fn start_dropped_seeds_on_configured_port(
        &self,
        desired: &mut HashMap<ResolumeHostId, ResolumeHost>,
        dropped: &[DroppedSeed],
    ) {
        for seed in dropped {
            let Some(host) = desired.get_mut(&seed.id) else {
                continue;
            };
            warn!(
                host = %host.host,
                configured_port = host.port,
                active_port = seed.port,
                sibling = %seed.owner,
                "resolume persisted active port belongs to another host on the same machine; dialing the configured port"
            );
            host.active_port = None;
            if let Some(tx) = self.port_drift_tx.get() {
                let _ = tx.try_send(PortDriftEvent {
                    host_id: seed.id,
                    old_port: Some(seed.port),
                    new_port: None,
                });
            }
        }
    }

    fn spawn_host(&self, host: ResolumeHost) -> HostEntry {
        debug_assert!(
            self.port_claims.contains(host.id),
            "#813: the port claims are rebuilt before a worker spawns"
        );
        let (command_tx, command_rx) = mpsc::channel(HOST_COMMAND_CAPACITY);
        let status = Arc::new(RwLock::new(if host.is_enabled {
            ResolumeConnectionSnapshot {
                state: ResolumeConnectionState::Connecting,
                last_success: None,
                last_latency_ms: None,
                last_error: None,
                last_error_kind: None,
                consecutive_failures: 0,
                last_attempt: None,
                error_since: None,
                next_retry_at: None,
                active_port: host.active_port,
                missing_clips: Vec::new(),
            }
        } else {
            ResolumeConnectionSnapshot::disabled()
        }));
        let client = self.client.clone();
        let status_clone = Arc::clone(&status);
        let config_clone = host.clone();
        let audit_tx = self.audit_tx.get().cloned();
        let port_drift_tx = self.port_drift_tx.get().cloned();
        let port_claims = self.port_claims.clone();
        let handle = tokio::spawn(async move {
            if let Err(err) = run_host_worker(
                client,
                config_clone,
                status_clone,
                command_rx,
                audit_tx,
                port_drift_tx,
                port_claims,
            )
            .await
            {
                error!(host_id = %host.id, ?err, "resolume worker terminated with error");
            }
        });
        HostEntry {
            config: host,
            status,
            command_tx,
            handle,
        }
    }

    pub async fn stage_update(&self, mut update: StageUpdate) {
        if update.enqueued_at.is_none() {
            update.enqueued_at = Some(Instant::now());
        }
        for (id, entry) in self.hosts.read().await.iter() {
            if entry
                .command_tx
                .try_send(HostCommand::Stage(update.clone()))
                .is_err()
            {
                tracing::warn!(host_id = %id, "resolume command channel full, dropping stage update");
            }
        }
    }

    pub async fn bible_update(&self, update: BibleUpdate) {
        for (id, entry) in self.hosts.read().await.iter() {
            if entry
                .command_tx
                .try_send(HostCommand::Bible(update.clone()))
                .is_err()
            {
                tracing::warn!(host_id = %id, "resolume command channel full, dropping bible update");
            }
        }
    }

    pub async fn timer_update(&self, frame: TimerFrame) {
        for (id, entry) in self.hosts.read().await.iter() {
            if entry
                .command_tx
                .try_send(HostCommand::Timer(frame.clone()))
                .is_err()
            {
                tracing::warn!(host_id = %id, "resolume command channel full, dropping timer update");
            }
        }
    }

    pub async fn snapshot(&self) -> HashMap<ResolumeHostId, ResolumeConnectionSnapshot> {
        let mut snapshots = HashMap::new();
        for (id, entry) in self.hosts.read().await.iter() {
            snapshots.insert(*id, entry.status.read().await.clone());
        }
        snapshots
    }

    pub async fn snapshot_for(&self, id: ResolumeHostId) -> ResolumeConnectionSnapshot {
        if let Some(entry) = self.hosts.read().await.get(&id) {
            entry.status.read().await.clone()
        } else {
            ResolumeConnectionSnapshot::disabled()
        }
    }
}

/// In-flight cross-host perceived-latency accumulator for one slide trigger
/// (keyed by correlation_id) — #483 logging requirement point 3.
struct PerceivedAgg {
    first_seen: Instant,
    /// max over hosts of (queue_wait + t_total) — the latency the user feels.
    max_perceived_ms: f64,
    hosts: usize,
    slowest_host: String,
}

/// Background task (one per `with_audit` registry) that owns the repository and:
/// 1. persists each per-push audit row (`resolume_push_audit`), and
/// 2. aggregates per-correlation_id perceived latency across all hosts and emits
///    ONE `presenter::resolume::timing` line per slide (the number felt on the
///    LED wall), so you don't mentally join the per-host lines (#483).
fn spawn_audit_writer(repo: Repository, mut rx: mpsc::Receiver<ResolumePushAuditEntry>) {
    tokio::spawn(async move {
        let mut pending: HashMap<String, PerceivedAgg> = HashMap::new();
        let mut sweep = tokio::time::interval(PERCEIVED_SWEEP_INTERVAL);
        // #489: prune the audit table on a slow cadence (first tick fires
        // immediately → a startup prune), keeping it bounded by age + row count.
        let mut prune = tokio::time::interval(AUDIT_PRUNE_INTERVAL);
        loop {
            tokio::select! {
                maybe = rx.recv() => {
                    match maybe {
                        Some(entry) => {
                            if let Err(err) = repo.record_resolume_push_audit(&entry).await {
                                tracing::warn!(
                                    ?err,
                                    host = %entry.host,
                                    "failed to persist resolume push audit row"
                                );
                            }
                            if let Some(cid) = entry.correlation_id.clone() {
                                let perceived = entry.t_queue_wait_ms + entry.t_total_ms;
                                let agg = pending.entry(cid).or_insert_with(|| PerceivedAgg {
                                    first_seen: Instant::now(),
                                    max_perceived_ms: 0.0,
                                    hosts: 0,
                                    slowest_host: String::new(),
                                });
                                if perceived >= agg.max_perceived_ms {
                                    agg.max_perceived_ms = perceived;
                                    agg.slowest_host = entry.host.clone();
                                }
                                agg.hosts += 1;
                            }
                        }
                        None => break, // all senders dropped → registry gone
                    }
                }
                _ = sweep.tick() => flush_perceived(&mut pending, false),
                _ = prune.tick() => {
                    if let Err(err) = repo
                        .prune_resolume_push_audit(
                            chrono::Duration::days(AUDIT_RETENTION_DAYS),
                            AUDIT_RETENTION_MAX_ROWS,
                        )
                        .await
                    {
                        tracing::warn!(?err, "failed to prune resolume push audit table");
                    }
                }
            }
        }
        flush_perceived(&mut pending, true);
    });
}

/// #564: background task that owns the repository and persists each
/// port-drift discovery/heal-back event. A failed persist is logged and
/// dropped — the in-memory dial already switched (that's what matters for
/// the live connection); losing a persist only means a restart re-learns the
/// active port on the next refusal instead of resuming it immediately.
fn spawn_port_drift_writer(repo: Repository, mut rx: mpsc::Receiver<PortDriftEvent>) {
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if let Err(err) = repo
                .update_resolume_host_active_port(event.host_id, event.new_port)
                .await
            {
                tracing::warn!(
                    ?err,
                    host_id = %event.host_id,
                    "failed to persist resolume port-drift discovery"
                );
            }
        }
    });
}

/// Emit + remove perceived-latency aggregates. When `force` is false, only
/// entries older than `PERCEIVED_FLUSH_AFTER` are flushed (all hosts have had
/// time to report); when true, everything is drained (writer shutting down).
fn flush_perceived(pending: &mut HashMap<String, PerceivedAgg>, force: bool) {
    let now = Instant::now();
    pending.retain(|cid, agg| {
        if force || now.duration_since(agg.first_seen) >= PERCEIVED_FLUSH_AFTER {
            tracing::info!(
                target: "presenter::resolume::timing",
                correlation_id = cid.as_str(),
                hosts = agg.hosts,
                perceived_latency_ms = agg.max_perceived_ms,
                slowest_host = %agg.slowest_host,
                "resolume perceived latency (max across hosts)"
            );
            false
        } else {
            true
        }
    });
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionResult {
    pub success: bool,
    pub latency_ms: Option<f64>,
    pub error: Option<String>,
}

/// The settings "Test" button. #808: asks for the ~64 B `/product` info, never
/// the whole composition (16 MB on SNV), on the port the driver dials (#564).
pub async fn test_connection(host: &ResolumeHost) -> anyhow::Result<TestConnectionResult> {
    use std::time::Instant;

    let client = resolume_http_client()?;

    let base_url = format!("http://{}:{}/api/v1", host.host, host.dial_port());
    let start = Instant::now();
    let response = match client
        .get(format!("{base_url}/product"))
        .timeout(TEST_CONNECTION_TIMEOUT)
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => {
            return Ok(TestConnectionResult {
                success: false,
                latency_ms: None,
                error: Some(err.to_string()),
            })
        }
    };
    let latency_ms = Some(start.elapsed().as_secs_f64() * 1000.0);
    let status = response.status();
    let verdict = if status == reqwest::StatusCode::NOT_FOUND {
        // An Arena older than /product: the composition request this test
        // always made before #808.
        legacy_composition_check(&client, &base_url).await
    } else if !status.is_success() {
        Err(format!("HTTP {status}"))
    } else {
        match response.json::<serde_json::Value>().await {
            Ok(body) if port_drift::is_resolume_product_body(&body) => Ok(()),
            _ => Err("the server answered but is not Resolume Arena/Avenue".to_string()),
        }
    };
    Ok(TestConnectionResult {
        success: verdict.is_ok(),
        latency_ms,
        error: verdict.err(),
    })
}

const TEST_CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);

async fn legacy_composition_check(client: &Client, base_url: &str) -> Result<(), String> {
    match client
        .get(format!("{base_url}/composition"))
        .timeout(TEST_CONNECTION_TIMEOUT)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => Ok(()),
        Ok(response) => Err(format!("HTTP {}", response.status())),
        Err(err) => Err(err.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests;
