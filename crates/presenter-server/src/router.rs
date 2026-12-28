mod access_identity;
mod ai;
mod ai_spend;
mod ai_tips;
#[cfg(test)]
pub(crate) mod asked;
mod bible;
mod client;
mod contract;
mod features;
mod integrations;
mod interpreter_tips;
mod library;
mod listen;
mod listen_guest;
mod listen_ws;
pub mod network_mode;
mod ranges;
mod request_log;
mod rig_status;
mod stage;
mod stage_shell;
mod stream;
mod study;
mod study_pwa;
pub mod study_site;
mod sync;
mod tablet_pwa;
mod timers;
mod transcripts;
mod ui_routes;
mod ui_usage;
mod wasm_ui;
use crate::live::{self, Page};
use crate::state::AppState;
use axum::{
    extract::{ws::WebSocketUpgrade, ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use contract::Serve;
use presenter_api::assistant::{
    ChangeAiSettings, ClearConversation, ReadAiSettings, ReadAiStatus, ReadConversation, ReadSpend,
    Say,
};
use presenter_api::devices::buttons::{ReadButtons, SetButtons};
use presenter_api::live::{HearEvents, Listener};
use presenter_api::pages::ReadNetwork;
use presenter_api::picture::{ReadClock, ReportConnection, ReportPicture};
use presenter_api::Endpoint;
use presenter_kit::{Refusal, Why};
use std::net::SocketAddr;
use tracing::instrument;

pub fn build_router(state: AppState) -> Router {
    let router = Router::new()
        .route("/", get(ui_routes::home))
        .merge(library::routes())
        .merge(bible::routes())
        .merge(stage::routes())
        .merge(timers::routes())
        .merge(ai_tips::routes())
        // WASM UI is the default operator interface
        .route("/ui/operator", get(wasm_ui::wasm_ui_shell))
        .route(
            "/ui/operator/{*path}",
            get(wasm_ui::wasm_ui_shell_with_path),
        )
        .route("/ui/tablet", get(wasm_ui::wasm_ui_shell))
        .route("/ui/camera", get(wasm_ui::wasm_ui_shell))
        // #852: šepkár page + interpreter display (WASM pages).
        .route("/ui/sepkar", get(wasm_ui::wasm_ui_shell))
        .route("/ui/interpreter", get(wasm_ui::wasm_ui_shell))
        // Settings is now a WASM page (#347 — migrated from settings_script.js)
        .route("/ui/settings", get(wasm_ui::wasm_ui_shell))
        // Stream-graphics operator editor (#713, epic #718) — WASM page.
        .route("/ui/stream", get(wasm_ui::wasm_ui_shell))
        .route("/ui/tablet/manifest.json", get(tablet_pwa::tablet_manifest))
        .route("/ui/tablet/icon-192.png", get(tablet_pwa::icon_192))
        .route("/ui/tablet/icon-512.png", get(tablet_pwa::icon_512))
        .route(
            "/ui/tablet/apple-touch-icon.png",
            get(tablet_pwa::apple_touch_icon),
        )
        .route("/ui/tablet/sw.js", get(tablet_pwa::service_worker))
        // App-wide favicon — browsers auto-request /favicon.ico on every route
        .route("/favicon.ico", get(tablet_pwa::favicon))
        .route(
            "/ui/bible",
            get(|| async { axum::response::Redirect::permanent("/ui/operator/bible") }),
        )
        .route("/overlays/timer", get(ui_routes::timer_overlay_redirect))
        .route("/stage", get(stage_shell::stage_shell))
        .route("/api/status", get(rig_status::rig_status))
        .merge(integrations::devices())
        .route(
            "/integrations/audit",
            get(integrations::audit::list_settings_audit),
        )
        .route(
            "/integrations/resolume-push-audit",
            get(integrations::resolume_push_audit::list_resolume_push_audit),
        )
        .route("/ndi/sources", get(integrations::ndi::discover_ndi_sources))
        .route("/ndi/status", get(integrations::ndi::ndi_status))
        .route("/ndi/ice-servers", get(integrations::ndi::ndi_ice_servers))
        .serve(ReadClock, integrations::ndi::ndi_time)
        .serve(ReportPicture, integrations::ndi::ndi_client_stats)
        .serve(
            ReportConnection,
            integrations::ndi::ndi_session_client_stats,
        )
        .route(
            "/ndi/snapshot/{source_id}",
            get(integrations::ndi::ndi_snapshot),
        )
        .route(
            "/ndi/whep/{source_id}",
            post(integrations::ndi_whep::post_whep_endpoint),
        )
        .route(
            "/ndi/whep/{source_id}/{session_id}",
            post(integrations::ndi_whep::post_whep_session)
                .patch(integrations::ndi_whep::patch_whep_session)
                .delete(integrations::ndi_whep::delete_whep_session),
        );
    #[cfg(feature = "test-helpers")]
    let router = router
        .route(
            "/test/ndi/kill-pipeline/{source_id}",
            post(integrations::ndi_whep::kill_pipeline_for_test),
        )
        .route(
            "/test/listen/{mic_id}",
            post(listen::play_for_test)
                .layer(axum::extract::DefaultBodyLimit::max(listen::PLAYED_BYTES)),
        );
    let router = router
        // #555 sync + trash. The STATIC /presentations/trash route MUST be
        // registered before the dynamic /presentations/{id} route so matchit
        // does not swallow it (same lesson as /integrations/video-sources/status).
        .route("/sync/manifest", get(sync::get_sync_manifest))
        // #578: library identities (rename + tombstone) — a separate manifest
        // (a library has no content to fetch). An OLD peer without this route
        // 404s; the pulling side degrades gracefully (skips library recon).
        .route(
            "/sync/libraries/manifest",
            get(sync::get_sync_library_manifest),
        )
        .route(
            "/sync/presentations/{sync_id}",
            get(sync::get_sync_presentation),
        )
        .route("/integrations/sync/status", get(sync::get_sync_status))
        .route(HearEvents::PATH, get(live_websocket))
        .serve(ReadButtons, features::buttons)
        .serve(SetButtons, features::set_buttons)
        .route(Say::PATH, post(ai::chat))
        .serve(ReadConversation, ai::get_conversation)
        .serve(ClearConversation, ai::clear_conversation)
        .serve(ReadAiSettings, ai::get_settings)
        .serve(ChangeAiSettings, ai::update_settings)
        .serve(ReadAiStatus, ai::check_status)
        .route(ReadSpend::PATH, get(ai_spend::read_spend))
        .serve(ReadNetwork, network_mode::network)
        // Everything the study page asks for (#1114: also served alone, at its own address).
        .merge(study_site::study_routes())
        .merge(listen_guest::routes())
        .merge(interpreter_tips::routes())
        .merge(listen::routes())
        .route(transcripts::PATH, get(transcripts::read_day))
        .merge(stream::routes());
    served(router, state)
}

/// What every address of the main app has around its routes.
fn served(router: Router<AppState>, state: AppState) -> Router {
    // #915: the reader of every request (Access token / remembered device),
    // inside the request log so its lines carry the request span.
    let router = access_identity::with_access_identity(router, &state);
    // #850 O1: one DEBUG request span + response line per request (polls quiet).
    request_log::with_request_log(router).with_state(state)
}

/// #999: the guest-only listener (`PRESENTER_GUEST_PORT`): the guest page and
/// its stream, nothing else — every other path is a 404. The public no-login
/// tunnel points at this port, so a missing setting means no listener (the
/// tunnel answers 502), never the operator app (arch review, fail closed).
pub fn build_guest_router(state: AppState) -> Router {
    request_log::with_request_log(listen_guest::guest_routes()).with_state(state)
}

/// Application version from Cargo.toml
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Build channel: "dev" (default) or "release" (set via PRESENTER_BUILD_CHANNEL env at compile time)
pub const BUILD_CHANNEL: &str = match option_env!("PRESENTER_BUILD_CHANNEL") {
    Some(ch) => ch,
    None => "dev",
};

async fn health(
    State(state): State<AppState>,
    https: Option<Extension<crate::https::HttpsStatus>>,
) -> impl IntoResponse {
    // #333 item 7: include NDI pipeline state per source so dashboards
    // detect activation failures within seconds (instead of inferring from
    // operator-reported 'red error' status). Field is always an array —
    // empty when no NDI manager is loaded, no sources are active, OR the
    // manager could not be read in time. That last case is flagged by
    // `ndi_pipelines_busy`, so a reader (the stage's last-resort reload
    // guard) never takes "could not look" for "no pipelines".
    let health = match state.ndi_manager() {
        Some(manager) => manager.pipeline_health_snapshots().await,
        None => Some(Vec::new()),
    };
    let ndi_pipelines_busy = health.is_none();
    // #979: sources whose receiver is parked because no stage watches them.
    let ndi_parked: Vec<serde_json::Value> = state
        .ndi_manager()
        .map(|manager| manager.parked_sources())
        .unwrap_or_default()
        .into_iter()
        .map(|(source_id, parked_for)| {
            serde_json::json!({ "sourceId": source_id, "parkedSecs": parked_for.as_secs() })
        })
        .collect();
    let ndi_pipelines: Vec<serde_json::Value> = health
        .unwrap_or_default()
        .iter()
        .map(integrations::ndi::render_ndi_health_entry)
        .collect();

    let ai = ai::health(&state).await;

    let mut body = serde_json::json!({
        "status": "ok",
        "version": VERSION,
        "channel": BUILD_CHANNEL,
        "ndi_pipelines": ndi_pipelines,
        "ndi_pipelines_busy": ndi_pipelines_busy,
        "ndi_parked": ndi_parked,
        "ai": ai,
    });
    // #1011: only where local HTTPS is set up. It never changes `status`: port
    // 80 works without it.
    if let Some(Extension(https)) = https {
        body["https"] = https.to_json(chrono::Utc::now().timestamp());
    }
    (StatusCode::OK, Json(body))
}

// request structs moved to feature modules

// Playlist handlers live in router/playlists.rs

// Presentation request types and handlers live in router/presentations.rs

// Bible UI handler is implemented in router/bible/ (split into per-concern
// submodules — #590)

// stage request/response moved to stage.rs

// feature settings moved to features.rs

// (implementations removed: moved to router/presentations.rs)

// osc settings moved to integrations/osc.rs

// stage state request moved to stage.rs

#[instrument(skip_all)]
async fn live_websocket(
    ws: WebSocketUpgrade,
    Query(listener): Query<Listener>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let hub = state.live_hub();
    let connections = state.stage_connections_handle();
    // #793: a non-loopback socket peer IS the client (its forwarding headers
    // are ignored); only from a loopback peer (cloudflared) or with no peer is
    // X-Forwarded-For → X-Real-IP used; else "anonymous". The peer comes from
    // `ConnectInfo` (main.rs serves with connect-info); it is optional so a
    // router served without it (tests) still upgrades.
    let peer = connect_info.map(|Extension(ConnectInfo(addr))| addr);
    let client_ip = integrations::extract_client_ip(&headers, peer);
    let named = listener.surface.filter(|surface| !surface.is_empty());
    let surface = named.unwrap_or_else(|| "unknown".to_string());
    let page = Page {
        client_ip,
        peer,
        surface,
        preview: listener.preview == Some(1),
    };
    ws.on_upgrade(move |socket| async move {
        let line = state.open_line().await;
        live::serve_websocket(line, hub, connections, socket, page).await;
    })
}

#[derive(Debug)]
struct AppError {
    status: StatusCode,
    error: anyhow::Error,
    /// When set, a `Retry-After: <N>` header is added to the response.
    /// Used for 503 consumer-cap rejections (Task 6 / #336).
    retry_after: Option<u64>,
}

impl AppError {
    fn new(status: StatusCode, error: anyhow::Error) -> Self {
        Self {
            status,
            error,
            retry_after: None,
        }
    }

    fn bad_request<E>(error: E) -> Self
    where
        E: Into<anyhow::Error>,
    {
        Self::new(StatusCode::BAD_REQUEST, error.into())
    }

    fn bad_request_message(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, anyhow::anyhow!(message.into()))
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, anyhow::anyhow!(message.into()))
    }

    fn unprocessable(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            anyhow::anyhow!(message.into()),
        )
    }

    /// A broken rule `R` of the core is said in its own words (422); anything
    /// else by the conversion below.
    fn by_rule<R>(err: anyhow::Error) -> Self
    where
        R: std::fmt::Display + std::fmt::Debug + Send + Sync + 'static,
    {
        match err.downcast_ref::<R>() {
            Some(rule) => Self::unprocessable(rule.to_string()),
            None => Self::from(err),
        }
    }

    /// 409: the request targeted state that changed underneath it (#558 V8 —
    /// a paste's `anchorSlideId` no longer exists because a concurrent
    /// structural edit removed it). The client should refresh and retry,
    /// never blindly resubmit the same stale anchor.
    fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, anyhow::anyhow!(message.into()))
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            anyhow::anyhow!(message.into()),
        )
    }

    fn service_unavailable(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            anyhow::anyhow!(message.into()),
        )
    }

    /// #826: a failed remote Bible fetch — 503 when the API could not be
    /// reached, 502 when it answered unusably. The message is the error's own
    /// text, never an outer `.context(...)` layer.
    fn remote_bible(err: &presenter_scripture::RemoteBibleError) -> Self {
        let status = if err.is_unreachable() {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::BAD_GATEWAY
        };
        Self::new(status, anyhow::anyhow!(err.to_string()))
    }

    /// What a part of the server does not do, in its own words (#1142).
    fn refused(refusal: &Refusal) -> Self {
        let status = match refusal.why {
            Why::NotThere => StatusCode::NOT_FOUND,
            Why::Unfit => StatusCode::UNPROCESSABLE_ENTITY,
            Why::Off | Why::Stale => StatusCode::CONFLICT,
            Why::Spent => StatusCode::TOO_MANY_REQUESTS,
            Why::Provider => StatusCode::BAD_GATEWAY,
            Why::Store => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, anyhow::anyhow!(refusal.words.clone()))
    }

    /// 429 with `Retry-After`: who asks so often waits.
    fn too_many_requests(message: impl Into<String>, retry_after_secs: u64) -> Self {
        Self {
            retry_after: Some(retry_after_secs),
            ..Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                anyhow::anyhow!(message.into()),
            )
        }
    }

    /// 503 with `Retry-After: <retry_after_secs>` header.
    ///
    /// Used by the WHEP shim when the per-source consumer cap is hit so
    /// browsers back off and retry instead of hammering the pipeline.
    fn service_unavailable_with_retry(message: impl Into<String>, retry_after_secs: u64) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: anyhow::anyhow!(message.into()),
            retry_after: Some(retry_after_secs),
        }
    }
}

/// #633: a repository/state refusal carries a TYPED `RepositoryError`
/// variant (`crates/presenter-persistence/src/repository/util.rs`), so this
/// blanket conversion — the one every bare `?` in a handler already routes
/// through — downcasts it itself instead of leaving that to a per-file
/// helper a new call site can forget to wire. `NotFound` -> 404,
/// `TargetNotFound` -> 422 (the URL resource is fine; a resource named in
/// the request BODY is missing), `Conflict` -> 409 (resource exists, current
/// state forbids the operation). Every other case — including OTHER
/// `RepositoryError` variants, which are genuine internal/data-integrity
/// faults, not refusals — falls through to the existing 500 mapping, same
/// as before.
///
/// `downcast_ref` walks the WHOLE `.context(...)` chain (not just the
/// outermost layer), so this stays correct no matter how much context gets
/// added between the repository and the router — see
/// `.claude/rules/repository-error-pattern.md` for the anyhow-internals
/// citation.
///
/// #826: a remote Bible translation (the NLT API) that cannot serve a passage
/// carries a typed `presenter_scripture::RemoteBibleError`. It can surface from any
/// handler that reads verses (resolve, passage lookup, trigger), so it is
/// mapped HERE too: 503 when the API is unreachable, 502 when it answered
/// unusably — with the error's own Slovak message for the operator's toast.
impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        if let Some(remote) = err.downcast_ref::<presenter_scripture::RemoteBibleError>() {
            return Self::remote_bible(remote);
        }
        if let Some(refusal) = err.downcast_ref::<Refusal>() {
            return Self::refused(refusal);
        }
        if let Some(refusal) = err.downcast_ref::<presenter_core::StageLayoutRefusal>() {
            return Self::bad_request_message(refusal.to_string());
        }
        match err.downcast_ref::<presenter_persistence::RepositoryError>() {
            Some(presenter_persistence::RepositoryError::NotFound(msg)) => Self::not_found(*msg),
            Some(presenter_persistence::RepositoryError::TargetNotFound(msg)) => {
                Self::unprocessable(*msg)
            }
            Some(presenter_persistence::RepositoryError::Conflict(msg)) => Self::conflict(*msg),
            // #705: owned-message variants — same status as their static-str
            // siblings, mapped here so a new stream repository refusal gets the
            // right status by construction (never a silent 500 in the router PR).
            Some(presenter_persistence::RepositoryError::ConflictDetail(msg)) => {
                Self::conflict(msg.clone())
            }
            Some(presenter_persistence::RepositoryError::Invalid(msg)) => {
                Self::unprocessable(msg.clone())
            }
            _ => Self::new(StatusCode::INTERNAL_SERVER_ERROR, err),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = Json(presenter_api::Refusal {
            message: self.error.to_string(),
        });
        let mut resp = (self.status, body).into_response();
        if let Some(secs) = self.retry_after {
            let value = axum::http::HeaderValue::from(secs);
            resp.headers_mut()
                .insert(axum::http::header::RETRY_AFTER, value);
        }
        resp
    }
}

#[cfg(test)]
mod ai_conversation_tests;
#[cfg(test)]
mod ai_status_tests;
#[cfg(test)]
mod ai_tests;
#[cfg(test)]
mod app_error_from_anyhow_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_source_tests;
