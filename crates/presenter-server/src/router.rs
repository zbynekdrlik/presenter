mod access_identity;
mod ai;
mod ai_spend;
mod ai_tips;
mod app_error;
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
use self::wasm_ui::Program;
use crate::live::{self, Page};
use crate::state::AppState;
use app_error::AppError;
use axum::{
    extract::{ws::WebSocketUpgrade, ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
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
        .route("/ui/operator", get(|| Program::Operator.page()))
        .route("/ui/operator/{*path}", get(|| Program::Operator.page()))
        .route("/ui/tablet", get(|| Program::Tablet.page()))
        .route("/ui/camera", get(|| Program::Display.page()))
        // #852: šepkár page + interpreter display (WASM pages).
        .route("/ui/sepkar", get(|| Program::Listen.page()))
        .route("/ui/interpreter", get(|| Program::Listen.page()))
        // Settings is now a WASM page (#347 — migrated from settings_script.js)
        .route("/ui/settings", get(|| Program::Settings.page()))
        // Stream-graphics operator editor (#713, epic #718) — WASM page.
        .route("/ui/stream", get(|| Program::Editor.page()))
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
        .route("/stage", get(|| Program::Display.page()))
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
        .route("/ai/check", post(ai::check))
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
    let health = state.cameras().health().await;
    let ndi_pipelines_busy = health.receivers.is_none();
    // #979: sources whose receiver is parked because no stage watches them.
    let ndi_parked: Vec<serde_json::Value> = health
        .parked
        .into_iter()
        .map(|(source_id, parked_for)| {
            serde_json::json!({ "sourceId": source_id, "parkedSecs": parked_for.as_secs() })
        })
        .collect();
    let ndi_pipelines: Vec<serde_json::Value> = health
        .receivers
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

#[cfg(test)]
mod ai_conversation_tests;
#[cfg(test)]
mod ai_status_tests;
#[cfg(test)]
mod ai_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_source_tests;
