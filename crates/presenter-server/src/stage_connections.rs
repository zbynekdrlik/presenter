use chrono::{DateTime, Duration, Utc};
use presenter_core::{NdiVideoDiag, StageClientSnapshot, StageClientStatus};
use presenter_kit::Env;
use std::{collections::HashMap, net::IpAddr, sync::Arc};
use tokio::sync::{broadcast, RwLock};
use uuid::Uuid;

/// #732: how quietly to log an UNCHANGED diagnostics snapshot. A change of
/// any dimension in [`DiagLogKey`] always logs; otherwise at most one line
/// per this interval, per stage connection.
const DIAG_LOG_MIN_INTERVAL_S: i64 = 30;

/// #732: the dimensions whose change forces an immediate diagnostics log line
/// (`paused`, `error_code`, `cover_visible`, and `video_width==0 vs >0`), plus
/// (#797) the displayed non-empty `layout_code`, so a layout switch logs on the
/// first diag frame that reports it instead of waiting for the 30 s floor.
/// Everything else in the snapshot is stored/exposed but does not by itself
/// trigger a fresh log line — the 30 s floor covers steady-state drift.
type DiagLogKey = (
    Option<bool>,
    Option<u16>,
    Option<bool>,
    Option<bool>,
    Option<String>,
);

/// The [`DiagLogKey`] for a snapshot — `video_width` collapses to a
/// present/absent-frame boolean (0 vs >0), matching the ticket's log rule.
fn diag_log_key(diag: &NdiVideoDiag) -> DiagLogKey {
    (
        diag.paused,
        diag.error_code,
        diag.cover_visible,
        diag.video_width.map(|w| w > 0),
        diag.layout_code.clone().filter(|l| !l.is_empty()),
    )
}

/// #732 rate-limiter (pure — unit-tested): should this diagnostics snapshot be
/// logged now? Logs when it was never logged, when the key CHANGED, or when
/// `min_interval` has elapsed since the last log.
pub(crate) fn should_log_diag(
    prev_key: Option<&DiagLogKey>,
    prev_log_at: Option<DateTime<Utc>>,
    new_key: &DiagLogKey,
    now: DateTime<Utc>,
    min_interval: Duration,
) -> bool {
    match prev_key {
        None => true,
        Some(prev) if prev != new_key => true,
        _ => match prev_log_at {
            None => true,
            Some(at) => now.signed_duration_since(at) >= min_interval,
        },
    }
}

/// #797: adopt a client-reported DISPLAYED layout (diag frame or heartbeat
/// ACK). Only a non-empty value replaces the stored one: the register-time
/// value comes from the presence frame, sent before the client's layout
/// resync, so it is the `worship-snv` default until a report arrives.
/// Returns the PREVIOUS layout when the value actually changed.
fn adopt_layout(connection: &mut StageConnection, layout_code: Option<&str>) -> Option<String> {
    let layout = layout_code.filter(|l| !l.is_empty())?;
    if connection.layout_code == layout {
        return None;
    }
    Some(std::mem::replace(
        &mut connection.layout_code,
        layout.to_string(),
    ))
}

/// Result of recording a heartbeat ACK (#797): the ack snapshot (`None` for an
/// unknown connection) plus the previous layout when the ACK switched it.
#[derive(Debug)]
pub struct HeartbeatAckRecord {
    pub snapshot: Option<StageClientSnapshot>,
    pub layout_changed_from: Option<String>,
}

/// Result of recording a diagnostics snapshot: the updated per-connection
/// snapshot plus whether the rate-limiter says to emit a log line for it.
#[derive(Debug)]
pub struct DiagRecord {
    pub snapshot: StageClientSnapshot,
    pub should_log: bool,
}

#[derive(Debug)]
struct StageConnection {
    layout_code: String,
    last_heartbeat: DateTime<Utc>,
    pending_heartbeat: Option<(Uuid, DateTime<Utc>)>,
    last_round_trip: Option<Duration>,
    status: StageClientStatus,
    /// #732 diagnostics (see `StageClientSnapshot` / `NdiVideoDiag`).
    user_agent: Option<String>,
    /// #990: the client's real IP (canonical: `::ffff:a.b.c.d` → `a.b.c.d`),
    /// so the Android keep-alive can tell which display a page runs on.
    client_ip: Option<IpAddr>,
    /// #1062: the address this connection ANNOUNCED from — set only for a
    /// direct LAN peer (`client_ip` of a tunnel page is a client-supplied
    /// header and must never move an Android row).
    announce_ip: Option<IpAddr>,
    /// The socket the page spoke on last. An older one can still be open when a
    /// page connects again, and its end says nothing of the display.
    socket: Option<Uuid>,
    ndi_video: Option<NdiVideoDiag>,
    last_diag_at: Option<DateTime<Utc>>,
    last_logged_key: Option<DiagLogKey>,
    last_log_at: Option<DateTime<Utc>>,
}

impl StageConnection {
    fn new(layout_code: &str, now: DateTime<Utc>) -> Self {
        Self {
            layout_code: layout_code.to_string(),
            last_heartbeat: now,
            pending_heartbeat: None,
            last_round_trip: None,
            status: StageClientStatus::Connecting,
            user_agent: None,
            client_ip: None,
            announce_ip: None,
            socket: None,
            ndi_video: None,
            last_diag_at: None,
            last_logged_key: None,
            last_log_at: None,
        }
    }

    fn snapshot(&self, id: Uuid) -> StageClientSnapshot {
        StageClientSnapshot {
            id,
            layout_code: self.layout_code.clone(),
            last_heartbeat: self.last_heartbeat,
            latency_ms: self
                .last_round_trip
                .and_then(|duration| duration.to_std().ok())
                .map(|std| std.as_millis().min(u32::MAX as u128) as u32),
            status: self.status,
            user_agent: self.user_agent.clone(),
            ndi_video: self.ndi_video.clone(),
            last_diag_at: self.last_diag_at,
        }
    }
}

#[derive(Debug, Default)]
pub struct StageConnectionTracker {
    connections: HashMap<Uuid, StageConnection>,
}

impl StageConnectionTracker {
    pub fn new() -> Self {
        Self {
            connections: HashMap::new(),
        }
    }

    pub fn register(
        &mut self,
        id: Uuid,
        layout_code: &str,
        now: DateTime<Utc>,
    ) -> StageClientSnapshot {
        let connection = StageConnection::new(layout_code, now);
        let snapshot = connection.snapshot(id);
        self.connections.insert(id, connection);
        snapshot
    }

    pub fn note_heartbeat_sent(&mut self, heartbeat_id: Uuid, now: DateTime<Utc>) {
        for connection in self.connections.values_mut() {
            connection.pending_heartbeat = Some((heartbeat_id, now));
        }
    }

    pub fn record_heartbeat_ack(
        &mut self,
        id: Uuid,
        heartbeat_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Option<StageClientSnapshot> {
        let connection = self.connections.get_mut(&id)?;
        connection.last_heartbeat = now;
        connection.status = StageClientStatus::Connected;
        if let (Some(expected_id), Some((pending_id, sent_at))) =
            (heartbeat_id, connection.pending_heartbeat)
        {
            if expected_id == pending_id {
                let round_trip = now.signed_duration_since(sent_at);
                let non_negative = if round_trip < Duration::zero() {
                    Duration::zero()
                } else {
                    round_trip
                };
                connection.last_round_trip = Some(non_negative);
                connection.pending_heartbeat = None;
            }
        }
        Some(connection.snapshot(id))
    }

    pub fn mark_disconnected(&mut self, id: Uuid) -> Option<StageClientSnapshot> {
        let connection = self.connections.get_mut(&id)?;
        connection.status = StageClientStatus::Disconnected;
        Some(connection.snapshot(id))
    }

    /// The page of `id` speaks on `socket` from now on.
    pub fn set_socket(&mut self, id: Uuid, socket: Uuid) {
        if let Some(connection) = self.connections.get_mut(&id) {
            connection.socket = Some(socket);
        }
    }

    /// `socket` ended. The display is gone with it, unless its page speaks on
    /// another one by now.
    pub fn socket_ended(&mut self, id: Uuid, socket: Uuid) -> Option<StageClientSnapshot> {
        let connection = self.connections.get(&id)?;
        if connection.socket != Some(socket) {
            return None;
        }
        self.mark_disconnected(id)
    }

    /// #990: store the connecting client's real IP (the #793
    /// `extract_client_ip` value, parsed; `anonymous` → `None`).
    /// A `None` never overwrites a previously-recorded IP.
    pub fn set_client_ip(&mut self, id: Uuid, ip: Option<IpAddr>) {
        if let (Some(connection), Some(ip)) = (self.connections.get_mut(&id), ip) {
            connection.client_ip = Some(ip.to_canonical());
        }
    }

    /// #990: whether any stage connection from one of `addrs` is still live
    /// (not `Disconnected`) — the Android keep-alive's proof that a display's
    /// page actually runs.
    pub fn has_live_connection_from(&self, addrs: &[IpAddr]) -> bool {
        self.connections.values().any(|connection| {
            connection.status != StageClientStatus::Disconnected
                && connection
                    .client_ip
                    .is_some_and(|ip| addrs.iter().any(|addr| addr.to_canonical() == ip))
        })
    }

    /// #1062: remember the address a DIRECT peer announced from.
    pub fn set_announce_ip(&mut self, id: Uuid, ip: IpAddr) {
        if let Some(connection) = self.connections.get_mut(&id) {
            connection.announce_ip = Some(ip.to_canonical());
        }
    }

    /// #1062: every live (not `Disconnected`) connection that announced
    /// itself as a direct LAN peer — what an operator save re-announces.
    pub fn announced_live_clients(&self) -> Vec<(Uuid, IpAddr)> {
        self.connections
            .iter()
            .filter(|(_, c)| c.status != StageClientStatus::Disconnected)
            .filter_map(|(id, c)| c.announce_ip.map(|ip| (*id, ip)))
            .collect()
    }

    /// #732: store the connecting client's userAgent (set once on presence).
    /// A `None` never overwrites a previously-recorded UA.
    pub fn set_user_agent(&mut self, id: Uuid, user_agent: Option<String>) {
        if let (Some(connection), Some(ua)) = (self.connections.get_mut(&id), user_agent) {
            connection.user_agent = Some(ua);
        }
    }

    /// #797: adopt the layout the client reports it DISPLAYS (heartbeat ACK,
    /// sent for every layout). `None`/empty and unknown ids are no-ops.
    /// Returns the previous layout when the value changed.
    pub fn set_displayed_layout(&mut self, id: Uuid, layout_code: Option<&str>) -> Option<String> {
        let connection = self.connections.get_mut(&id)?;
        adopt_layout(connection, layout_code)
    }

    /// #732: store the latest NDI `<video>` diagnostics snapshot and decide,
    /// via the rate-limiter, whether to emit a log line. Returns `None` when
    /// the connection is unknown (e.g. a preview client that never registered).
    ///
    /// #797: a non-empty `diag.layout_code` is the layout the page actually
    /// DISPLAYS (`body[data-layout-code]`) and replaces the register-time
    /// value, which the presence frame captures before the client's layout
    /// resync (the `worship-snv` default). `None`/empty keeps the old value.
    pub fn record_diag(
        &mut self,
        id: Uuid,
        diag: NdiVideoDiag,
        now: DateTime<Utc>,
    ) -> Option<DiagRecord> {
        let connection = self.connections.get_mut(&id)?;
        let key = diag_log_key(&diag);
        let should_log = should_log_diag(
            connection.last_logged_key.as_ref(),
            connection.last_log_at,
            &key,
            now,
            Duration::seconds(DIAG_LOG_MIN_INTERVAL_S),
        );
        adopt_layout(connection, diag.layout_code.as_deref());
        connection.ndi_video = Some(diag);
        connection.last_diag_at = Some(now);
        if should_log {
            connection.last_logged_key = Some(key);
            connection.last_log_at = Some(now);
        }
        Some(DiagRecord {
            snapshot: connection.snapshot(id),
            should_log,
        })
    }

    pub fn poll_timeouts(
        &mut self,
        now: DateTime<Utc>,
        grace_interval: Duration,
        disconnect_after: Duration,
    ) -> Vec<(Uuid, StageClientStatus)> {
        let mut changed = Vec::new();
        for (id, connection) in &mut self.connections {
            if connection.status == StageClientStatus::Disconnected {
                continue;
            }
            let since = now.signed_duration_since(connection.last_heartbeat);
            let since = if since < Duration::zero() {
                Duration::zero()
            } else {
                since
            };

            if since >= disconnect_after {
                if connection.status != StageClientStatus::Disconnected {
                    connection.status = StageClientStatus::Disconnected;
                    changed.push((*id, StageClientStatus::Disconnected));
                }
            } else if since >= grace_interval {
                if connection.status != StageClientStatus::Reconnecting {
                    connection.status = StageClientStatus::Reconnecting;
                    changed.push((*id, StageClientStatus::Reconnecting));
                }
            } else if connection.status != StageClientStatus::Connected {
                connection.status = StageClientStatus::Connected;
                changed.push((*id, StageClientStatus::Connected));
            }
        }
        changed
    }

    pub fn snapshot(&self) -> Vec<StageClientSnapshot> {
        let mut snapshots: Vec<_> = self
            .connections
            .iter()
            .map(|(id, connection)| connection.snapshot(*id))
            .collect();
        snapshots.sort_by(|a, b| {
            a.layout_code
                .cmp(&b.layout_code)
                .then_with(|| a.id.cmp(&b.id))
        });
        snapshots
    }

    pub fn snapshot_for(&self, id: Uuid) -> Option<StageClientSnapshot> {
        self.connections
            .get(&id)
            .map(|connection| connection.snapshot(id))
    }
}

/// #1062: a real stage page (never a preview) announced itself: its
/// persistent `client_id` connected from `ip`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageAnnouncement {
    pub client_id: Uuid,
    pub ip: IpAddr,
}

/// Announcements queued for the Android rebind task; a lagging task only
/// loses announcements that a later reconnect repeats.
const ANNOUNCE_CHANNEL_CAPACITY: usize = 64;

#[derive(Clone)]
pub struct StageConnections {
    inner: Arc<RwLock<StageConnectionTracker>>,
    announcements: broadcast::Sender<StageAnnouncement>,
}

impl Default for StageConnections {
    fn default() -> Self {
        Self::new()
    }
}

impl StageConnections {
    pub fn new() -> Self {
        let (announcements, _) = broadcast::channel(ANNOUNCE_CHANNEL_CAPACITY);
        Self {
            inner: Arc::new(RwLock::new(StageConnectionTracker::new())),
            announcements,
        }
    }

    /// #1062: a DIRECT LAN peer's stage page `client_id` connected from
    /// `ip` (called once per such presence, never for a tunnel page):
    /// remember it on the connection and tell the Android rebind task.
    pub async fn announce(&self, client_id: Uuid, ip: IpAddr) {
        self.inner.write().await.set_announce_ip(client_id, ip);
        self.queue_announcement(client_id, ip);
    }

    /// #1062: queue every live, directly announced connection again (after
    /// an operator changed the rows, or a row moved and freed an address).
    pub async fn reannounce_live(&self) {
        let clients = self.inner.read().await.announced_live_clients();
        for (client_id, ip) in clients {
            self.queue_announcement(client_id, ip);
        }
    }

    fn queue_announcement(&self, client_id: Uuid, ip: IpAddr) {
        let _ = self.announcements.send(StageAnnouncement {
            client_id,
            ip: ip.to_canonical(),
        });
    }

    /// #1062: the announcement feed (see [`Self::announce`]).
    pub fn announcements(&self) -> broadcast::Receiver<StageAnnouncement> {
        self.announcements.subscribe()
    }

    pub async fn register(
        &self,
        id: Uuid,
        layout_code: &str,
        now: DateTime<Utc>,
    ) -> StageClientSnapshot {
        let mut guard = self.inner.write().await;
        guard.register(id, layout_code, now)
    }

    pub async fn note_heartbeat_sent(&self, heartbeat_id: Uuid, now: DateTime<Utc>) {
        let mut guard = self.inner.write().await;
        guard.note_heartbeat_sent(heartbeat_id, now);
    }

    /// Record a heartbeat ACK; #797: first adopt the ACK's displayed layout
    /// (under the same lock) so the returned snapshot already carries it.
    pub async fn record_heartbeat_ack(
        &self,
        id: Uuid,
        heartbeat_id: Option<Uuid>,
        layout_code: Option<&str>,
        now: DateTime<Utc>,
    ) -> HeartbeatAckRecord {
        let mut guard = self.inner.write().await;
        let layout_changed_from = guard.set_displayed_layout(id, layout_code);
        HeartbeatAckRecord {
            snapshot: guard.record_heartbeat_ack(id, heartbeat_id, now),
            layout_changed_from,
        }
    }

    /// The display of a test is gone.
    #[cfg(test)]
    pub async fn mark_disconnected(&self, id: Uuid) -> Option<StageClientSnapshot> {
        let mut guard = self.inner.write().await;
        guard.mark_disconnected(id)
    }

    /// See [`StageConnectionTracker::set_socket`].
    pub async fn set_socket(&self, id: Uuid, socket: Uuid) {
        self.inner.write().await.set_socket(id, socket);
    }

    /// See [`StageConnectionTracker::socket_ended`].
    pub async fn socket_ended(&self, id: Uuid, socket: Uuid) -> Option<StageClientSnapshot> {
        self.inner.write().await.socket_ended(id, socket)
    }

    /// #990: store the connecting client's real IP (once, on presence).
    pub async fn set_client_ip(&self, id: Uuid, ip: Option<IpAddr>) {
        let mut guard = self.inner.write().await;
        guard.set_client_ip(id, ip);
    }

    /// #990: whether a live stage connection from one of `addrs` exists.
    pub async fn has_live_connection_from(&self, addrs: &[IpAddr]) -> bool {
        self.inner.read().await.has_live_connection_from(addrs)
    }

    /// #732: store the connecting client's userAgent (once, on presence).
    pub async fn set_user_agent(&self, id: Uuid, user_agent: Option<String>) {
        let mut guard = self.inner.write().await;
        guard.set_user_agent(id, user_agent);
    }

    /// #732: store the latest NDI `<video>` diagnostics snapshot and return
    /// the rate-limiter's log decision.
    pub async fn record_diag(
        &self,
        id: Uuid,
        diag: NdiVideoDiag,
        now: DateTime<Utc>,
    ) -> Option<DiagRecord> {
        let mut guard = self.inner.write().await;
        guard.record_diag(id, diag, now)
    }

    pub async fn apply_timeouts(
        &self,
        now: DateTime<Utc>,
        grace_interval: Duration,
        disconnect_after: Duration,
    ) -> Vec<StageClientSnapshot> {
        let mut guard = self.inner.write().await;
        let changed = guard.poll_timeouts(now, grace_interval, disconnect_after);
        if changed.is_empty() {
            Vec::new()
        } else {
            changed
                .into_iter()
                .filter_map(|(id, _)| guard.snapshot_for(id))
                .collect()
        }
    }

    pub async fn snapshot(&self) -> Vec<StageClientSnapshot> {
        self.inner.read().await.snapshot()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct StageHeartbeatConfig {
    pub interval: std::time::Duration,
    pub grace: std::time::Duration,
    pub disconnect_after: std::time::Duration,
}

impl StageHeartbeatConfig {
    pub fn new(
        interval: std::time::Duration,
        grace: std::time::Duration,
        disconnect_after: std::time::Duration,
    ) -> Self {
        Self {
            interval,
            grace,
            disconnect_after,
        }
    }

    pub fn default_values() -> Self {
        Self::new(
            std::time::Duration::from_millis(1_500),
            std::time::Duration::from_millis(4_500),
            std::time::Duration::from_millis(12_000),
        )
    }

    pub(crate) fn read(env: &Env) -> Self {
        let defaults = Self::default_values();
        let millis = |name, default| env.millis(name).unwrap_or(default);
        Self {
            interval: millis("PRESENTER_HEARTBEAT_INTERVAL_MS", defaults.interval),
            grace: millis("PRESENTER_HEARTBEAT_GRACE_MS", defaults.grace),
            disconnect_after: millis(
                "PRESENTER_HEARTBEAT_DISCONNECT_MS",
                defaults.disconnect_after,
            ),
        }
    }

    pub fn grace_duration(&self) -> Duration {
        Duration::from_std(self.grace).unwrap_or_else(|_| {
            let millis = self.grace.as_millis().min(i64::MAX as u128) as i64;
            Duration::milliseconds(millis)
        })
    }

    pub fn disconnect_duration(&self) -> Duration {
        Duration::from_std(self.disconnect_after).unwrap_or_else(|_| {
            let millis = self.disconnect_after.as_millis().min(i64::MAX as u128) as i64;
            Duration::milliseconds(millis)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::DEFAULT_STAGE_LAYOUT_CODE;

    #[test]
    fn registers_connection_and_reports_connected_after_heartbeat() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, DEFAULT_STAGE_LAYOUT_CODE, now);

        let initial = tracker.snapshot();
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].status, StageClientStatus::Connecting);
        assert_eq!(initial[0].layout_code, DEFAULT_STAGE_LAYOUT_CODE);
        assert_eq!(initial[0].latency_ms, None);

        let later = now + Duration::milliseconds(120);
        tracker.note_heartbeat_sent(Uuid::new_v4(), now);
        tracker.record_heartbeat_ack(id, None, later);

        let updated = tracker.snapshot();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].status, StageClientStatus::Connected);
        assert_eq!(updated[0].last_heartbeat, later);
    }

    #[test]
    fn latency_is_recorded_from_ack_round_trip() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        let heartbeat_id = Uuid::new_v4();
        tracker.register(id, "timer", now);
        tracker.note_heartbeat_sent(heartbeat_id, now);

        let ack_time = now + Duration::milliseconds(42);
        tracker.record_heartbeat_ack(id, Some(heartbeat_id), ack_time);

        let snapshot = tracker.snapshot_for(id).expect("snapshot");
        assert_eq!(snapshot.status, StageClientStatus::Connected);
        assert_eq!(snapshot.latency_ms, Some(42));
    }

    #[test]
    fn timeouts_escalate_status_from_reconnecting_to_disconnected() {
        let mut tracker = StageConnectionTracker::new();
        let start = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, "timer", start);
        tracker.note_heartbeat_sent(Uuid::new_v4(), start);
        tracker.record_heartbeat_ack(id, None, start + Duration::milliseconds(80));

        tracker.poll_timeouts(
            start + Duration::milliseconds(600),
            Duration::milliseconds(300),
            Duration::milliseconds(900),
        );

        let reconnecting = tracker
            .snapshot()
            .into_iter()
            .find(|snapshot| snapshot.id == id)
            .expect("connection snapshot");
        assert_eq!(reconnecting.status, StageClientStatus::Reconnecting);

        tracker.poll_timeouts(
            start + Duration::milliseconds(1200),
            Duration::milliseconds(300),
            Duration::milliseconds(900),
        );

        let disconnected = tracker
            .snapshot()
            .into_iter()
            .find(|snapshot| snapshot.id == id)
            .expect("connection snapshot");
        assert_eq!(disconnected.status, StageClientStatus::Disconnected);
    }

    // ── #732 diagnostics rate-limiter + storage ─────────────────────

    fn diag(paused: bool, error_code: Option<u16>, cover: bool, width: u32) -> NdiVideoDiag {
        NdiVideoDiag {
            paused: Some(paused),
            error_code,
            cover_visible: Some(cover),
            video_width: Some(width),
            ..Default::default()
        }
    }

    #[test]
    fn should_log_diag_logs_first_snapshot_then_throttles_unchanged() {
        let now = Utc::now();
        let key = diag_log_key(&diag(false, None, false, 1280));
        // Never logged → log.
        assert!(should_log_diag(
            None,
            None,
            &key,
            now,
            Duration::seconds(30)
        ));
        // Same key, only 5 s later → throttled.
        assert!(!should_log_diag(
            Some(&key),
            Some(now),
            &key,
            now + Duration::seconds(5),
            Duration::seconds(30),
        ));
        // Same key, 30 s later → log (interval elapsed).
        assert!(should_log_diag(
            Some(&key),
            Some(now),
            &key,
            now + Duration::seconds(30),
            Duration::seconds(30),
        ));
    }

    #[test]
    fn should_log_diag_always_logs_on_key_change() {
        let now = Utc::now();
        let playing = diag_log_key(&diag(false, None, false, 1280));
        // paused flip → log immediately, even 1 ms later.
        let paused = diag_log_key(&diag(true, None, false, 1280));
        assert!(should_log_diag(
            Some(&playing),
            Some(now),
            &paused,
            now + Duration::milliseconds(1),
            Duration::seconds(30),
        ));
        // error_code appears → log.
        let errored = diag_log_key(&diag(false, Some(3), false, 1280));
        assert!(should_log_diag(
            Some(&playing),
            Some(now),
            &errored,
            now + Duration::milliseconds(1),
            Duration::seconds(30),
        ));
        // cover appears → log.
        let covered = diag_log_key(&diag(false, None, true, 1280));
        assert!(should_log_diag(
            Some(&playing),
            Some(now),
            &covered,
            now + Duration::milliseconds(1),
            Duration::seconds(30),
        ));
        // width 1280→0 (frame lost) → log.
        let noframe = diag_log_key(&diag(false, None, false, 0));
        assert!(should_log_diag(
            Some(&playing),
            Some(now),
            &noframe,
            now + Duration::milliseconds(1),
            Duration::seconds(30),
        ));
    }

    #[test]
    fn diag_log_key_collapses_width_to_present_absent() {
        // Any positive width shares the same key dimension; only 0-vs->0 flips.
        assert_eq!(
            diag_log_key(&diag(false, None, false, 1280)),
            diag_log_key(&diag(false, None, false, 640)),
        );
        assert_ne!(
            diag_log_key(&diag(false, None, false, 1280)),
            diag_log_key(&diag(false, None, false, 0)),
        );
    }

    #[test]
    fn record_diag_stores_snapshot_and_first_record_logs() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, "ndi-fullscreen", now);

        let record = tracker
            .record_diag(id, diag(false, None, false, 1280), now)
            .expect("record");
        assert!(record.should_log, "first diagnostics snapshot must log");
        let stored = record.snapshot.ndi_video.expect("ndi_video stored");
        assert_eq!(stored.video_width, Some(1280));
        assert!(record.snapshot.last_diag_at.is_some());

        // An unchanged second snapshot 1 s later is throttled.
        let record2 = tracker
            .record_diag(
                id,
                diag(false, None, false, 1280),
                now + Duration::seconds(1),
            )
            .expect("record");
        assert!(
            !record2.should_log,
            "unchanged snapshot within 30 s throttles"
        );
    }

    #[test]
    fn record_diag_for_unknown_connection_is_none() {
        let mut tracker = StageConnectionTracker::new();
        let record = tracker.record_diag(Uuid::new_v4(), diag(false, None, false, 0), Utc::now());
        assert!(record.is_none());
    }

    #[test]
    fn set_user_agent_stores_and_none_never_overwrites() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, "ndi-fullscreen", now);

        tracker.set_user_agent(id, Some("Chrome/90 (Vestel)".to_string()));
        assert_eq!(
            tracker.snapshot_for(id).unwrap().user_agent.as_deref(),
            Some("Chrome/90 (Vestel)"),
        );
        // A later None presence must not wipe the recorded UA.
        tracker.set_user_agent(id, None);
        assert_eq!(
            tracker.snapshot_for(id).unwrap().user_agent.as_deref(),
            Some("Chrome/90 (Vestel)"),
        );
    }

    // ── #797 diag frames carry the DISPLAYED layout ─────────────────

    fn diag_with_layout(layout: Option<&str>) -> NdiVideoDiag {
        NdiVideoDiag {
            layout_code: layout.map(str::to_string),
            ..diag(false, None, false, 1280)
        }
    }

    #[test]
    fn record_diag_adopts_displayed_layout_code() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        // Presence frame is sent before the client's layout resync → default.
        tracker.register(id, "worship-snv", now);

        let record = tracker
            .record_diag(id, diag_with_layout(Some("ndi-fullscreen")), now)
            .expect("record");
        assert_eq!(record.snapshot.layout_code, "ndi-fullscreen");
        assert_eq!(
            tracker.snapshot_for(id).unwrap().layout_code,
            "ndi-fullscreen",
            "/stage/connections must report the displayed layout"
        );
    }

    #[test]
    fn record_diag_without_layout_keeps_previous_layout_code() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, "worship-snv", now);

        tracker
            .record_diag(id, diag_with_layout(Some("ndi-fullscreen")), now)
            .expect("record");
        // An older client (no layout_code) or an empty value must not wipe it.
        let record = tracker
            .record_diag(id, diag_with_layout(None), now + Duration::seconds(1))
            .expect("record");
        assert_eq!(record.snapshot.layout_code, "ndi-fullscreen");
        let record = tracker
            .record_diag(id, diag_with_layout(Some("")), now + Duration::seconds(2))
            .expect("record");
        assert_eq!(record.snapshot.layout_code, "ndi-fullscreen");
    }

    #[test]
    fn record_diag_logs_immediately_on_layout_switch() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, "worship-snv", now);

        let first = tracker
            .record_diag(id, diag_with_layout(Some("worship-snv")), now)
            .expect("record");
        assert!(first.should_log);
        // Same video state, only the layout changed, 1 s later → log now.
        let switched = tracker
            .record_diag(
                id,
                diag_with_layout(Some("ndi-fullscreen")),
                now + Duration::seconds(1),
            )
            .expect("record");
        assert!(
            switched.should_log,
            "a layout switch must log promptly, not wait for the 30 s floor"
        );
        assert_eq!(switched.snapshot.layout_code, "ndi-fullscreen");
    }

    #[test]
    fn heartbeat_layout_is_adopted_on_non_ndi_layouts() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        tracker.register(id, "worship-snv", now);
        tracker
            .record_diag(id, diag_with_layout(Some("ndi-fullscreen")), now)
            .expect("record");

        // Switch to a non-NDI layout: no diag frames any more, only the
        // heartbeat ACK reports the displayed layout.
        tracker.set_displayed_layout(id, Some("worship-snv"));
        assert_eq!(tracker.snapshot_for(id).unwrap().layout_code, "worship-snv");

        // None / empty never overwrite.
        tracker.set_displayed_layout(id, None);
        tracker.set_displayed_layout(id, Some(""));
        assert_eq!(tracker.snapshot_for(id).unwrap().layout_code, "worship-snv");

        // A change reports the previous layout (for the switch log line); a
        // repeat of the same layout is not a change.
        assert_eq!(
            tracker.set_displayed_layout(id, Some("preach")).as_deref(),
            Some("worship-snv")
        );
        assert_eq!(tracker.set_displayed_layout(id, Some("preach")), None);

        // Unknown connection is a no-op (no panic, nothing registered).
        tracker.set_displayed_layout(Uuid::new_v4(), Some("timer"));
        assert_eq!(tracker.snapshot().len(), 1);
    }

    /// #797: the async wrapper the WS handler calls adopts the ACK's layout
    /// under the same lock, so the snapshot it returns (and broadcasts)
    /// already carries it, and it reports the switch for the log line.
    #[tokio::test]
    async fn heartbeat_ack_wrapper_adopts_layout_before_snapshot() {
        let connections = StageConnections::new();
        let now = Utc::now();
        let id = Uuid::new_v4();
        connections.register(id, "worship-snv", now).await;

        let ack = connections
            .record_heartbeat_ack(id, None, Some("preach"), now)
            .await;
        assert_eq!(ack.snapshot.expect("snapshot").layout_code, "preach");
        assert_eq!(ack.layout_changed_from.as_deref(), Some("worship-snv"));

        // Same layout again (or no layout) → no change reported, value kept.
        let again = connections
            .record_heartbeat_ack(id, None, Some("preach"), now)
            .await;
        assert_eq!(again.layout_changed_from, None);
        let none = connections.record_heartbeat_ack(id, None, None, now).await;
        assert_eq!(none.snapshot.expect("snapshot").layout_code, "preach");
        assert_eq!(none.layout_changed_from, None);
    }

    /// #990: a live stage connection is matched by the display's address —
    /// connecting, connected and reconnecting all count; a disconnected one,
    /// another address, or a connection with no known IP never does.
    #[test]
    fn live_connection_is_matched_by_client_ip() {
        let mut tracker = StageConnectionTracker::new();
        let now = Utc::now();
        let sd2: IpAddr = "10.77.9.32".parse().expect("ip");
        let sd4: IpAddr = "10.77.9.34".parse().expect("ip");
        assert!(!tracker.has_live_connection_from(&[sd2]), "empty registry");

        let id = Uuid::new_v4();
        tracker.register(id, "worship-snv", now);
        assert!(
            !tracker.has_live_connection_from(&[sd2]),
            "a connection with no recorded IP proves nothing for a display"
        );
        tracker.set_client_ip(id, Some(sd2));
        assert!(
            tracker.has_live_connection_from(&[sd2]),
            "connecting counts"
        );
        assert!(tracker.has_live_connection_from(&[sd4, sd2]), "any address");
        assert!(!tracker.has_live_connection_from(&[sd4]), "another display");
        assert!(!tracker.has_live_connection_from(&[]), "no addresses");

        tracker.record_heartbeat_ack(id, None, now);
        assert!(tracker.has_live_connection_from(&[sd2]), "connected counts");

        tracker.mark_disconnected(id);
        assert!(
            !tracker.has_live_connection_from(&[sd2]),
            "a disconnected page is not alive"
        );
    }

    /// #990: the WS peer of an IPv4 client can arrive IPv4-mapped
    /// (`::ffff:a.b.c.d`) on a dual-stack listener; the display's resolved
    /// address is plain IPv4.
    #[test]
    fn live_connection_matches_an_ipv4_mapped_peer() {
        let mut tracker = StageConnectionTracker::new();
        let id = Uuid::new_v4();
        let display: IpAddr = "10.77.9.32".parse().expect("ip");
        tracker.register(id, "worship-snv", Utc::now());
        tracker.set_client_ip(id, Some("::ffff:10.77.9.32".parse().expect("ip")));
        assert!(tracker.has_live_connection_from(&[display]));
        tracker.set_client_ip(id, None);
        assert!(
            tracker.has_live_connection_from(&[display]),
            "a later None never erases a recorded IP"
        );
    }

    /// #990: the async wrappers the WS handler and the keep-alive use.
    #[tokio::test]
    async fn async_wrappers_record_and_query_the_client_ip() {
        let connections = StageConnections::new();
        let id = Uuid::new_v4();
        let ip: IpAddr = "192.0.2.7".parse().expect("ip");
        connections.register(id, "worship-snv", Utc::now()).await;
        connections.set_client_ip(id, Some(ip)).await;
        assert!(connections.has_live_connection_from(&[ip]).await);
        connections.mark_disconnected(id).await;
        assert!(!connections.has_live_connection_from(&[ip]).await);
    }
}
