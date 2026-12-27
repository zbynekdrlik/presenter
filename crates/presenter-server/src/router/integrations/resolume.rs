//! The walls: Resolume Arena.

use std::collections::HashMap;

use axum::extract::State;
use axum::Router;
use chrono::{DateTime, Utc};
use presenter_api::devices::walls::{
    AddWall, DeleteWall, EditWall, ListWalls, MappingRefreshResult, ReadWalls, ReloadClips,
    ResolumeConnectionSnapshot, TestConnectionResult, TestWall, Wall, WallStatus,
};
use presenter_core::{ResolumeHost, ResolumeHostId, ResolumeHostValidationError};
use presenter_persistence::SettingsAuditSource;
use tracing::instrument;

use crate::router::client::ClientIp;
use crate::router::contract::{Call, Serve};
use crate::router::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListWalls, walls)
        .serve(AddWall, add_wall)
        .serve(EditWall, edit_wall)
        .serve(DeleteWall, delete_wall)
        .serve(TestWall, test_wall)
        .serve(ReloadClips, reload_clips)
        .serve(ReadWalls, wall_status)
}

fn wall(host: ResolumeHost, status: ResolumeConnectionSnapshot) -> Wall {
    Wall {
        id: host.id,
        label: host.label,
        host: host.host,
        port: host.port,
        is_enabled: host.is_enabled,
        created_at: host.created_at,
        updated_at: host.updated_at,
        status,
    }
}

fn status_of(
    host: ResolumeHost,
    status: ResolumeConnectionSnapshot,
    now: DateTime<Utc>,
) -> WallStatus {
    WallStatus {
        host_id: host.id,
        label: host.label,
        is_enabled: host.is_enabled,
        configured_port: host.port,
        active_port: status.active_port,
        port_drifted: status.active_port.is_some(),
        next_retry_in_secs: status.next_retry_in_secs(now),
        state: status.state,
        last_success: status.last_success,
        last_latency_ms: status.last_latency_ms,
        last_error: status.last_error,
        last_error_kind: status.last_error_kind,
        consecutive_failures: status.consecutive_failures,
        failing_for_secs: status
            .error_since
            .map(|since| (now - since).num_seconds().max(0)),
        missing_clips: status.missing_clips,
    }
}

/// Every wall with how it is connected; one that has no connection is off.
async fn with_status<T>(
    state: &AppState,
    said: impl Fn(ResolumeHost, ResolumeConnectionSnapshot) -> T,
) -> Result<Vec<T>, AppError> {
    let hosts = state.list_resolume_hosts().await?;
    let mut statuses: HashMap<ResolumeHostId, _> = state.resolume_status_snapshot().await;
    let said = |host: ResolumeHost| {
        let status = statuses.remove(&host.id);
        said(
            host,
            status.unwrap_or_else(ResolumeConnectionSnapshot::disabled),
        )
    };
    Ok(hosts.into_iter().map(said).collect())
}

#[instrument(skip_all)]
async fn walls(State(state): State<AppState>, _: Call<ListWalls>) -> Result<Vec<Wall>, AppError> {
    with_status(&state, wall).await
}

#[instrument(skip_all)]
async fn wall_status(
    State(state): State<AppState>,
    _: Call<ReadWalls>,
) -> Result<Vec<WallStatus>, AppError> {
    let now = Utc::now();
    with_status(&state, |host, status| status_of(host, status, now)).await
}

#[instrument(skip_all)]
async fn add_wall(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<AddWall>,
) -> Result<Wall, AppError> {
    let host = state
        .create_resolume_host(ask, SettingsAuditSource::HttpSetter, &actor)
        .await
        .map_err(AppError::by_rule::<ResolumeHostValidationError>)?;
    let status = state.resolume_status_for(host.id).await;
    Ok(wall(host, status))
}

#[instrument(skip_all)]
async fn edit_wall(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { at, ask }: Call<EditWall>,
) -> Result<Wall, AppError> {
    let host = state
        .update_resolume_host(at, ask, SettingsAuditSource::HttpSetter, &actor)
        .await
        .map_err(AppError::by_rule::<ResolumeHostValidationError>)?;
    let status = state.resolume_status_for(at).await;
    Ok(wall(host, status))
}

#[instrument(skip_all)]
async fn delete_wall(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { at, .. }: Call<DeleteWall>,
) -> Result<(), AppError> {
    Ok(state
        .delete_resolume_host(at, SettingsAuditSource::HttpSetter, &actor)
        .await?)
}

/// A wall that does not answer is a result, not a refusal.
#[instrument(skip_all)]
async fn test_wall(
    State(state): State<AppState>,
    Call { at, .. }: Call<TestWall>,
) -> Result<TestConnectionResult, AppError> {
    Ok(state.test_resolume_host_connection(at).await?)
}

/// The same.
#[instrument(skip_all)]
async fn reload_clips(
    State(state): State<AppState>,
    Call { at, .. }: Call<ReloadClips>,
) -> Result<MappingRefreshResult, AppError> {
    Ok(state.refresh_resolume_mapping(at).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_api::devices::walls::ResolumeConnectionState;
    use presenter_core::ResolumeHostId;

    fn sample_host(port: u16, active_port: Option<u16>) -> ResolumeHost {
        let now = Utc::now();
        ResolumeHost::new(
            ResolumeHostId::new(),
            "resolume-pp".to_string(),
            "10.77.8.201".to_string(),
            port,
            true,
            now,
            now,
        )
        .with_active_port(active_port)
    }

    /// #564: no drift discovered → `portDrifted` is false and `activePort` is
    /// `null`, so the operator chip renders the plain "connected" state with
    /// no drift note.
    #[test]
    fn dto_reports_no_drift_when_active_port_is_unset() {
        let host = sample_host(8090, None);
        let status = ResolumeConnectionSnapshot::disabled();
        let dto = status_of(host, status, Utc::now());
        assert_eq!(dto.configured_port, 8090);
        assert_eq!(dto.active_port, None);
        assert!(!dto.port_drifted);
    }

    /// #564: a discovered drift is a DIFFERENT port from the configured one —
    /// `portDrifted` must be true and both ports present, so the tooltip can
    /// render "drifted 8090→8091".
    #[test]
    fn dto_reports_a_drift_when_active_port_differs_from_configured() {
        let host = sample_host(8090, Some(8091));
        let mut status = ResolumeConnectionSnapshot::disabled();
        status.state = ResolumeConnectionState::Connected;
        status.active_port = Some(8091);
        let dto = status_of(host, status, Utc::now());
        assert_eq!(dto.configured_port, 8090);
        assert_eq!(dto.active_port, Some(8091));
        assert!(dto.port_drifted);
    }

    /// #563d: `nextRetryInSecs` is derived FRESH at read time from the
    /// snapshot's absolute `next_retry_at`, so it reflects however long has
    /// actually elapsed since the error was recorded — not a stale value
    /// baked in at write time.
    #[test]
    fn dto_derives_next_retry_in_secs_from_the_snapshot_at_read_time() {
        let host = sample_host(8090, None);
        let mut status = ResolumeConnectionSnapshot::disabled();
        let now = Utc::now();
        status.next_retry_at = Some(now + chrono::Duration::seconds(30));
        let dto = status_of(host, status, now + chrono::Duration::seconds(10));
        assert_eq!(dto.next_retry_in_secs, Some(20));
    }

    /// #564: `failingForSecs` is likewise computed server-side, from
    /// `error_since`, so the chip's red-threshold check never needs the WASM
    /// client to parse or diff a timestamp itself.
    #[test]
    fn dto_derives_failing_for_secs_from_error_since_at_read_time() {
        let host = sample_host(8090, None);
        let mut status = ResolumeConnectionSnapshot::disabled();
        status.state = ResolumeConnectionState::Error;
        let now = Utc::now();
        status.error_since = Some(now - chrono::Duration::seconds(150));
        let dto = status_of(host, status, now);
        assert_eq!(dto.failing_for_secs, Some(150));
    }

    #[test]
    fn dto_reports_no_failing_duration_when_healthy() {
        let host = sample_host(8090, None);
        let status = ResolumeConnectionSnapshot::disabled();
        let dto = status_of(host, status, Utc::now());
        assert_eq!(dto.failing_for_secs, None);
    }
}
