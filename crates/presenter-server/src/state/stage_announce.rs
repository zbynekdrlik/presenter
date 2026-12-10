//! A stage display announces itself (#1062): its Android row follows it.
//!
//! Every real stage page that connects DIRECTLY over the LAN (never a preview,
//! #460, never one through the tunnel: its address would be a client-supplied
//! header) announces its persistent `client_id` and real address on connect
//! (`live.rs` → [`StageConnections::announce`]). One task takes the
//! announcements one at a time, resolves every Android row's host, and applies
//! the pure rule [`presenter_core::decide_announce`]: a bound display that
//! connects from a new address moves its row (the launcher dials it on its next
//! cycle), a page that connects from an unbound row's host binds that row,
//! anything else changes nothing. Bind and Move are audited under
//! `display_announce`.
//!
//! An operator save is not queued: the write checks that the row still holds
//! what the decision was made on (`AndroidStageAnnounce::expected_*`), so an
//! operator's save in between wins. Every manual create / update then
//! re-announces the live connections through the queue, so the TV already
//! connected from a newly typed address binds at once.

use std::net::IpAddr;
use std::time::Duration;

use presenter_core::{decide_announce, AndroidStageDisplay, AnnounceAction, AnnounceRow};
use presenter_persistence::{AndroidStageAnnounce, RepositoryError, ANNOUNCE_STALE};
use tokio::sync::broadcast::error::RecvError;
use tracing::{debug, info, warn};

use super::AppState;
use crate::stage_connections::StageAnnouncement;

/// How long one host lookup may take (the #990 keep-alive's limit).
const HOST_LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

impl AppState {
    /// Start the announcement task (normal startup mode only).
    pub(super) fn spawn_stage_announce_task(&self) {
        let state = self.clone();
        let mut announcements = self.stage_connections.announcements();
        tokio::spawn(async move {
            loop {
                match announcements.recv().await {
                    Ok(announcement) => state.apply_stage_announcement(announcement).await,
                    Err(RecvError::Lagged(missed)) => {
                        warn!(
                            missed,
                            "stage announce task lagged; the next reconnect repeats them"
                        );
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    /// Re-announce every live stage connection (after an operator changed the
    /// rows), through the announcement queue.
    pub(super) async fn reannounce_live_stage_clients(&self) {
        self.stage_connections.reannounce_live().await;
    }

    /// Apply one announcement; a failure is logged and changes nothing.
    pub(crate) async fn apply_stage_announcement(&self, announcement: StageAnnouncement) {
        match self.try_apply_stage_announcement(announcement).await {
            Ok(()) => {}
            Err(err)
                if matches!(
                    err.downcast_ref::<RepositoryError>(),
                    Some(RepositoryError::Conflict(ANNOUNCE_STALE))
                ) =>
            {
                // An operator saved the row meanwhile; the save re-announces.
                debug!(client_id = %announcement.client_id, ip = %announcement.ip,
                    "stage display announcement decided on an older row, dropped (#1062)");
            }
            Err(err) => warn!(
                client_id = %announcement.client_id,
                ip = %announcement.ip,
                ?err,
                "stage display announcement could not be applied (#1062)"
            ),
        }
    }

    async fn try_apply_stage_announcement(
        &self,
        announcement: StageAnnouncement,
    ) -> anyhow::Result<()> {
        let displays = self.repository.list_android_stage_displays().await?;
        if displays.is_empty() {
            return Ok(());
        }
        // Every row at once: a few unresolvable names cost one lookup limit.
        let addrs = futures_util::future::join_all(
            displays
                .iter()
                .map(|display| resolve_host(&display.host, display.port)),
        )
        .await;
        let rows: Vec<AnnounceRow<'_>> = displays
            .iter()
            .zip(&addrs)
            .map(|(display, addrs)| AnnounceRow {
                id: display.id,
                host: &display.host,
                device_id: display.device_id.as_deref(),
                host_addrs: addrs.as_deref(),
            })
            .collect();
        let client_id = announcement.client_id.to_string();
        let action = decide_announce(&rows, &client_id, announcement.ip);
        self.record_stage_announce(&displays, &client_id, announcement.ip, action)
            .await
    }

    async fn record_stage_announce(
        &self,
        displays: &[AndroidStageDisplay],
        client_id: &str,
        ip: IpAddr,
        action: AnnounceAction,
    ) -> anyhow::Result<()> {
        let (display, bind, new_host) = match &action {
            AnnounceAction::Ignore(reason) => {
                debug!(%client_id, %ip, reason, "stage display announcement changes no Android row (#1062)");
                return Ok(());
            }
            AnnounceAction::Seen { display } | AnnounceAction::Blocked { display, .. } => {
                (*display, None, None)
            }
            AnnounceAction::Bind { display } => (*display, Some(client_id.to_string()), None),
            AnnounceAction::Move { display, to, .. } => (*display, None, Some(to.clone())),
        };
        let Some(row) = displays.iter().find(|d| d.id == display) else {
            return Ok(());
        };
        let update = AndroidStageAnnounce {
            expected_host: row.host.clone(),
            expected_device_id: row.device_id.clone(),
            bind,
            new_host,
            announced_host: ip.to_string(),
            announced_at: chrono::Utc::now(),
        };
        let actor = format!("display:{client_id}");
        let saved = self
            .repository
            .record_android_stage_announce(display, &update, &actor)
            .await?;
        log_and_refresh(self, &row.label, client_id, ip, action, saved).await;
        Ok(())
    }
}

/// The one log line of an applied announcement; a Move also hands the worker
/// its new address.
async fn log_and_refresh(
    state: &AppState,
    label: &str,
    client_id: &str,
    ip: IpAddr,
    action: AnnounceAction,
    saved: AndroidStageDisplay,
) {
    match action {
        AnnounceAction::Move { from, to, .. } => {
            info!(
                target: "presenter::android_stage",
                display = %label,
                %client_id,
                from = %from,
                to = %to,
                "stage display announced a new address — the launcher dials it from now on (#1062)"
            );
            state.android_stage_registry.refresh_display(saved).await;
            // The old address is free now: a display Blocked on it (two TVs
            // swapped leases) gets its turn. Terminates: a Move needs a new
            // address, and a display that is where its row says is only Seen.
            state.reannounce_live_stage_clients().await;
        }
        AnnounceAction::Bind { .. } => info!(
            target: "presenter::android_stage",
            display = %label,
            %client_id,
            %ip,
            "stage display bound to its Android row (#1062)"
        ),
        // Once per reconnect of that display, so it cannot flood.
        AnnounceAction::Blocked { to, reason, .. } => warn!(
            target: "presenter::android_stage",
            display = %label,
            %client_id,
            host = %saved.host,
            to = %to,
            reason,
            "stage display announced a new address its row cannot follow — edit the host by hand (#1062)"
        ),
        AnnounceAction::Seen { .. } | AnnounceAction::Ignore(_) => {}
    }
}

/// The addresses `host` resolves to (a literal IP needs no lookup); `None`
/// when it does not resolve in time.
async fn resolve_host(host: &str, port: u16) -> Option<Vec<IpAddr>> {
    if let Ok(ip) = host.trim().parse::<IpAddr>() {
        return Some(vec![ip]);
    }
    match tokio::time::timeout(HOST_LOOKUP_TIMEOUT, tokio::net::lookup_host((host, port))).await {
        Ok(Ok(found)) => {
            let ips: Vec<IpAddr> = found.map(|addr| addr.ip()).collect();
            (!ips.is_empty()).then_some(ips)
        }
        Ok(Err(err)) => {
            debug!(
                host,
                ?err,
                "stage announce: display host does not resolve (#1062)"
            );
            None
        }
        Err(_) => {
            debug!(
                host,
                "stage announce: display host lookup timed out (#1062)"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{AndroidStageDisplayDraft, AndroidStageDisplayId};
    use presenter_persistence::SettingsAuditSource;
    use uuid::Uuid;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    async fn state_with_row(host: &str) -> (AppState, AndroidStageDisplay) {
        let state = AppState::in_memory().await.unwrap();
        let display = state
            .repository()
            .create_android_stage_display(
                &AndroidStageDisplayDraft::new("SDPP", host),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        (state, display)
    }

    /// A real page connected (as `live.rs` registers it) and announced.
    async fn connect(state: &AppState, id: Uuid, from: &str) {
        let conns = &state.stage_connections;
        conns.register(id, "worship-snv", chrono::Utc::now()).await;
        conns.set_client_ip(id, Some(ip(from))).await;
        conns.announce(id, ip(from)).await;
        state
            .apply_stage_announcement(StageAnnouncement {
                client_id: id,
                ip: ip(from),
            })
            .await;
    }

    async fn row(state: &AppState, id: AndroidStageDisplayId) -> AndroidStageDisplay {
        state
            .repository()
            .list_android_stage_displays()
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.id == id)
            .unwrap()
    }

    async fn announce_audits(state: &AppState, id: AndroidStageDisplayId) -> usize {
        state
            .repository()
            .list_settings_audit(
                Some("android_stage_display"),
                Some(&id.to_string()),
                None,
                50,
            )
            .await
            .unwrap()
            .iter()
            .filter(|e| e.source == SettingsAuditSource::DisplayAnnounce)
            .count()
    }

    #[tokio::test]
    async fn a_bound_display_that_comes_back_from_a_new_address_moves_its_row() {
        let (state, display) = state_with_row("10.1.2.3").await;
        let tv = Uuid::new_v4();

        connect(&state, tv, "10.1.2.3").await;
        let bound = row(&state, display.id).await;
        assert_eq!(bound.device_id.as_deref(), Some(tv.to_string().as_str()));
        assert_eq!(bound.host, "10.1.2.3");
        assert_eq!(bound.announced_host.as_deref(), Some("10.1.2.3"));
        assert_eq!(announce_audits(&state, display.id).await, 1);

        // DHCP gave the TV a new address: its row follows, audited.
        state.stage_connections.mark_disconnected(tv).await;
        connect(&state, tv, "10.1.2.9").await;
        let moved = row(&state, display.id).await;
        assert_eq!(moved.host, "10.1.2.9");
        assert_eq!(moved.announced_host.as_deref(), Some("10.1.2.9"));
        assert_eq!(announce_audits(&state, display.id).await, 2);

        // Seen again from the same address: no setting change, no audit line.
        connect(&state, tv, "10.1.2.9").await;
        assert_eq!(announce_audits(&state, display.id).await, 2);
        assert_eq!(row(&state, display.id).await.host, "10.1.2.9");
    }

    #[tokio::test]
    async fn a_foreign_page_never_moves_or_steals_a_bound_row() {
        let (state, display) = state_with_row("10.1.2.3").await;
        let tv = Uuid::new_v4();
        connect(&state, tv, "10.1.2.3").await;

        // Another stage page somewhere else, and one from the TV's own address.
        connect(&state, Uuid::new_v4(), "10.1.2.50").await;
        connect(&state, Uuid::new_v4(), "10.1.2.3").await;

        let after = row(&state, display.id).await;
        assert_eq!(after.host, "10.1.2.3");
        assert_eq!(after.device_id.as_deref(), Some(tv.to_string().as_str()));
        assert_eq!(announce_audits(&state, display.id).await, 1);
    }

    #[tokio::test]
    async fn an_unbound_page_from_an_unknown_address_changes_nothing() {
        let (state, display) = state_with_row("10.1.2.3").await;
        connect(&state, Uuid::new_v4(), "10.1.2.77").await;
        let after = row(&state, display.id).await;
        assert_eq!(after.host, "10.1.2.3");
        assert_eq!(after.device_id, None);
        assert_eq!(after.announced_host, None);
        assert_eq!(announce_audits(&state, display.id).await, 0);
    }

    #[tokio::test]
    async fn a_manual_host_change_re_pairs_the_row() {
        let (state, display) = state_with_row("10.1.2.3").await;
        connect(&state, Uuid::new_v4(), "10.1.2.3").await;
        assert!(row(&state, display.id).await.device_id.is_some());

        let updated = state
            .repository()
            .update_android_stage_display(
                display.id,
                &AndroidStageDisplayDraft::new("SDPP", "10.1.2.4"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        assert_eq!(
            updated.device_id, None,
            "a new address unbinds the old display"
        );

        // Saving the same address keeps the binding.
        let tv = Uuid::new_v4();
        connect(&state, tv, "10.1.2.4").await;
        let kept = state
            .repository()
            .update_android_stage_display(
                display.id,
                &AndroidStageDisplayDraft::new("SDPP renamed", "10.1.2.4"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        assert_eq!(kept.device_id.as_deref(), Some(tv.to_string().as_str()));
    }

    #[tokio::test]
    async fn an_operator_save_binds_the_page_already_connected_from_the_new_address() {
        let (state, display) = state_with_row("10.1.2.3").await;
        let tv = Uuid::new_v4();
        let conns = &state.stage_connections;
        conns.register(tv, "worship-snv", chrono::Utc::now()).await;
        conns.set_client_ip(tv, Some(ip("10.1.2.8"))).await;
        conns.announce(tv, ip("10.1.2.8")).await;
        let mut feed = state.stage_connections.announcements();

        state
            .update_android_stage_display(
                display.id,
                AndroidStageDisplayDraft::new("SDPP", "10.1.2.8"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        // The save re-announced the live page through the queue.
        let queued = feed.recv().await.unwrap();
        assert_eq!(queued.client_id, tv);
        state.apply_stage_announcement(queued).await;
        assert_eq!(
            row(&state, display.id).await.device_id.as_deref(),
            Some(tv.to_string().as_str())
        );
    }

    #[tokio::test]
    async fn the_feed_carries_the_canonical_address() {
        let state = AppState::in_memory().await.unwrap();
        let mut feed = state.stage_connections.announcements();
        let tv = Uuid::new_v4();
        state
            .stage_connections
            .announce(tv, ip("::ffff:10.1.2.3"))
            .await;
        let got = feed.recv().await.unwrap();
        assert_eq!(got.client_id, tv);
        assert_eq!(got.ip, ip("10.1.2.3"));
    }

    #[tokio::test]
    async fn a_move_onto_another_rows_address_keeps_the_host_and_shows_the_announcement() {
        let (state, display) = state_with_row("10.1.2.3").await;
        let other = state
            .repository()
            .create_android_stage_display(
                &AndroidStageDisplayDraft::new("Other", "10.1.2.9"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        let tv = Uuid::new_v4();
        connect(&state, tv, "10.1.2.3").await;
        state.stage_connections.mark_disconnected(tv).await;

        connect(&state, tv, "10.1.2.9").await;
        let after = row(&state, display.id).await;
        assert_eq!(after.host, "10.1.2.3", "two rows never dial one TV");
        assert_eq!(after.announced_host.as_deref(), Some("10.1.2.9"));
        assert_eq!(row(&state, other.id).await.host, "10.1.2.9");
        assert_eq!(
            announce_audits(&state, display.id).await,
            1,
            "only the binding"
        );
    }

    #[tokio::test]
    async fn a_tunnel_or_loopback_address_never_binds_or_moves() {
        let (state, display) = state_with_row("10.1.2.3").await;
        let tv = Uuid::new_v4();
        connect(&state, tv, "10.1.2.3").await;
        state.stage_connections.mark_disconnected(tv).await;
        connect(&state, tv, "127.0.0.1").await;
        let after = row(&state, display.id).await;
        assert_eq!(after.host, "10.1.2.3");
        assert_eq!(after.announced_host.as_deref(), Some("10.1.2.3"));
    }

    #[tokio::test]
    async fn a_tunnel_page_is_never_re_announced_by_an_operator_save() {
        let (state, display) = state_with_row("10.1.2.3").await;
        let tv = Uuid::new_v4();
        let conns = &state.stage_connections;
        // A tunnel page: its address (a forwarded header) is recorded for
        // #990, but it never announced.
        conns.register(tv, "worship-snv", chrono::Utc::now()).await;
        conns.set_client_ip(tv, Some(ip("10.1.2.8"))).await;
        let mut feed = state.stage_connections.announcements();

        state
            .update_android_stage_display(
                display.id,
                AndroidStageDisplayDraft::new("SDPP", "10.1.2.8"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        assert!(matches!(
            feed.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ));
        assert_eq!(row(&state, display.id).await.device_id, None);
    }

    #[tokio::test]
    async fn a_move_frees_its_old_address_for_a_display_blocked_on_it() {
        let (state, a) = state_with_row("10.1.2.3").await;
        let b = state
            .repository()
            .create_android_stage_display(
                &AndroidStageDisplayDraft::new("B", "10.1.2.9"),
                SettingsAuditSource::HttpSetter,
                "test",
            )
            .await
            .unwrap();
        let (tv_a, tv_b) = (Uuid::new_v4(), Uuid::new_v4());
        connect(&state, tv_a, "10.1.2.3").await;
        connect(&state, tv_b, "10.1.2.9").await;
        // TV B got A's old lease while row A still points there: Blocked.
        connect(&state, tv_b, "10.1.2.3").await;
        assert_eq!(row(&state, b.id).await.host, "10.1.2.9");

        // TV A moves away; the Move re-announces, and B follows.
        let mut feed = state.stage_connections.announcements();
        connect(&state, tv_a, "10.1.2.7").await;
        assert_eq!(row(&state, a.id).await.host, "10.1.2.7");
        let mut queued = Vec::new();
        while let Ok(next) = feed.try_recv() {
            queued.push(next);
        }
        let again = queued
            .into_iter()
            .find(|q| q.client_id == tv_b)
            .expect("B re-announced");
        assert_eq!(again.ip, ip("10.1.2.3"));
        state.apply_stage_announcement(again).await;
        assert_eq!(row(&state, b.id).await.host, "10.1.2.3");
    }
}
