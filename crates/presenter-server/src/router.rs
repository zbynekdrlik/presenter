mod access_identity;
mod ai;
mod ai_env;
mod ai_health;
mod ai_tips;
mod api_stage;
mod bible;
mod features;
mod integrations;
mod interpreter_tips;
mod libraries;
mod listen;
mod listen_guest;
mod listen_ws;
pub mod network_mode;
mod playlists;
mod presentations;
mod request_log;
mod rig_status;
mod search;
mod slide_stage_layout;
pub(crate) mod stage;
mod stage_shell;
mod stream;
mod stream_assets;
mod stream_fonts;
mod stream_nameplates;
mod stream_page;
mod stream_playback;
mod stream_presets;
mod study_pwa;
mod sync;
mod tablet_pwa;
mod talk_summary;
mod timers;
mod ui_routes;
mod ui_usage;
mod wasm_ui;
use crate::state::AppState;
use axum::{
    extract::{ws::WebSocketUpgrade, ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
    Extension, Json, Router,
};
use serde::Serialize;
use std::net::SocketAddr;
use tracing::instrument;
use uuid::Uuid;
// Feature modules host their own request/DTO types

pub fn build_router(state: AppState) -> Router {
    let router = Router::new()
        .route("/healthz", get(health))
        .route("/", get(ui_routes::home))
        .route("/search", get(search::search_presenter_endpoint))
        .route("/libraries/summary", get(libraries::list_library_summaries))
        .route(
            "/libraries",
            get(libraries::list_libraries).post(libraries::create_library),
        )
        // #644: the STATIC /libraries/trash route MUST be registered before
        // the dynamic /libraries/{id} route so it is never swallowed by the
        // {id} param (same lesson as /presentations/trash — router.rs's
        // sync-route block below, and #555's own doc comment there).
        .route("/libraries/trash", get(libraries::list_trashed_libraries))
        .route(
            "/libraries/{id}",
            patch(libraries::rename_library).delete(libraries::delete_library),
        )
        .route(
            "/libraries/favorites",
            get(libraries::list_library_favorites),
        )
        .route(
            "/libraries/{id}/favorite",
            post(libraries::set_library_favorite),
        )
        .route("/libraries/{id}/restore", post(libraries::restore_library))
        .route(
            "/libraries/{id}/presentations",
            post(libraries::create_library_presentation),
        )
        .route(
            "/libraries/{id}/presentations/import",
            post(libraries::import_presentation),
        )
        .route(
            "/bible/translations",
            get(bible::translations::list_bible_translations),
        )
        .route(
            "/bible/translations/{code}",
            patch(bible::translations::update_bible_translation),
        )
        .route("/bible/books", get(bible::browse::list_bible_books))
        .route(
            "/bible/console-start",
            get(bible::browse::bible_console_start),
        )
        .route("/bible/search", get(bible::browse::search_bible_passages))
        .route("/bible/passage", get(bible::browse::get_bible_passage))
        .route("/bible/lookup", get(bible::lookup::bible_lookup))
        .route("/bible/resolve", post(bible::resolve::resolve_bible_slides))
        .route(
            "/bible/translations/refresh",
            post(bible::translations::refresh_bible_translations),
        )
        .route(
            "/bible/presentations",
            get(bible::presentations::list_bible_presentations)
                .post(bible::presentations::create_bible_presentation_handler),
        )
        .route(
            "/bible/presentations/{id}",
            get(bible::presentations::get_bible_presentation)
                .patch(bible::presentations::rename_bible_presentation_handler)
                .delete(bible::presentations::delete_bible_presentation_handler),
        )
        .route(
            "/bible/presentations/repack",
            post(bible::presentations::repack_bible_presentations_handler),
        )
        .route(
            "/bible/presentations/order",
            put(bible::presentations::reorder_bible_presentations_handler),
        )
        .route(
            "/bible/presentations/{id}/archive",
            post(bible::presentations::archive_bible_presentation_handler),
        )
        .route(
            "/bible/presentations/{id}/restore",
            post(bible::presentations::restore_bible_presentation_handler),
        )
        .route(
            "/bible/presentations/{id}/append",
            post(bible::presentations::append_bible_presentation_handler),
        )
        .route(
            "/bible/presentations/{id}/slides/reorder",
            post(bible::presentations::reorder_bible_presentation_slides),
        )
        .route(
            "/bible/presentations/{id}/slides/{slide_id}",
            patch(bible::presentations::update_bible_slide)
                .delete(bible::presentations::delete_bible_presentation_slide),
        )
        .route(
            "/bible/presentations/{id}/slides/{slide_id}/trigger",
            post(bible::broadcast::trigger_presentation_slide),
        )
        .route(
            "/bible/active",
            get(bible::broadcast::get_active_bible_broadcast),
        )
        .route(
            "/bible/active-slide",
            get(bible::broadcast::get_active_bible_slide_output),
        )
        .route("/bible/shown-today", get(bible::broadcast::get_shown_today))
        .route("/bible/suggestions", get(bible::broadcast::get_suggestions))
        .route(
            "/bible/suggestions/tips",
            get(ai_tips::get_tips).put(ai_tips::put_tips),
        )
        .route(
            "/bible/trigger",
            post(bible::broadcast::trigger_bible_broadcast),
        )
        .route(
            "/bible/trigger-slide",
            post(bible::broadcast::trigger_bible_slide),
        )
        .route("/bible/wall", get(bible::broadcast::get_bible_wall))
        .route(
            "/bible/clear",
            post(bible::broadcast::clear_bible_broadcast),
        )
        .route(
            "/bible/preferences",
            get(bible::broadcast::get_bible_preferences)
                .put(bible::broadcast::update_bible_preferences),
        )
        .route(
            "/playlists",
            get(playlists::list_playlists).post(playlists::create_playlist),
        )
        .route(
            "/playlists/{id}",
            get(playlists::get_playlist)
                .patch(playlists::update_playlist)
                .delete(playlists::delete_playlist),
        )
        .route(
            "/playlists/{id}/entries",
            put(playlists::replace_playlist_entries),
        )
        // WASM UI is the default operator interface
        .route("/ui/operator", get(wasm_ui::wasm_ui_shell))
        .route(
            "/ui/operator/{*path}",
            get(wasm_ui::wasm_ui_shell_with_path),
        )
        .route("/ui-pkg/{*path}", get(wasm_ui::wasm_ui_asset))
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
        .route("/stage-displays", get(stage::list_stage_displays))
        .route(
            "/stage/layout",
            get(stage::get_stage_layout).post(stage::set_stage_layout),
        )
        .route("/stage/connections", get(stage::list_stage_connections))
        .route("/stage", get(stage_shell::stage_shell))
        // Stream-graphics OBS output page (#709). `/stream/api/*` (#707) and
        // `/stream/assets/*` (#708) are deeper static prefixes and take
        // precedence over this `{slug}` param; `api`/`assets` are reserved slugs.
        .route("/stream/{slug}", get(stream_page::stream_page))
        .route(
            "/stage/snapshot",
            get(stage::stage_display_selected_snapshot_json),
        )
        .route("/stage/state", post(stage::update_stage_state))
        .route("/stage/clear", post(stage::clear_stage_state))
        .route(
            "/stage/broadcast-live",
            get(stage::get_broadcast_live).patch(stage::set_broadcast_live),
        )
        .route("/api/stage", put(api_stage::update_api_stage))
        .route("/api/status", get(rig_status::rig_status))
        // #799: which lyric text(s) the API layouts show (original/translation/both).
        .route(
            "/stage/text-mode",
            get(api_stage::get_stage_text_mode).put(api_stage::set_stage_text_mode),
        )
        .route(
            "/integrations/resolume/hosts",
            get(integrations::resolume::list_resolume_hosts)
                .post(integrations::resolume::create_resolume_host),
        )
        .route(
            "/integrations/resolume/hosts/{id}",
            put(integrations::resolume::update_resolume_host)
                .delete(integrations::resolume::delete_resolume_host),
        )
        .route(
            "/integrations/resolume/hosts/{id}/test",
            post(integrations::resolume::test_resolume_host),
        )
        .route(
            "/integrations/resolume/hosts/{id}/refresh-mapping",
            post(integrations::resolume::refresh_resolume_mapping),
        )
        .route(
            "/integrations/resolume/status",
            get(integrations::resolume::resolume_connection_status),
        )
        .route(
            "/integrations/android-stage/displays",
            get(integrations::android_stage::list_android_stage_displays)
                .post(integrations::android_stage::create_android_stage_display),
        )
        .route(
            "/integrations/android-stage/displays/{id}",
            put(integrations::android_stage::update_android_stage_display)
                .delete(integrations::android_stage::delete_android_stage_display),
        )
        .route(
            "/integrations/android-stage/displays/{id}/launch-now",
            post(integrations::android_stage::launch_now_android_stage_display),
        )
        .route(
            "/integrations/osc/settings",
            get(integrations::osc::get_osc_settings).put(integrations::osc::update_osc_settings),
        )
        .route(
            "/integrations/osc/status",
            get(integrations::osc::get_osc_status),
        )
        .route(
            "/integrations/ableset/settings",
            get(integrations::ableset::get_ableset_settings)
                .put(integrations::ableset::update_ableset_settings),
        )
        .route(
            "/integrations/ableset/status",
            get(integrations::ableset::get_ableset_status),
        )
        .route(
            "/integrations/ableset/follow",
            post(integrations::ableset::set_ableset_follow),
        )
        .route(
            "/integrations/ableset/mismatches/acknowledge",
            post(integrations::ableset::acknowledge_ableset_mismatch),
        )
        .route(
            "/integrations/ableset/mismatches/unacknowledge",
            post(integrations::ableset::unacknowledge_ableset_mismatch),
        )
        .route(
            "/integrations/video-sources",
            get(integrations::video_source::list_video_sources)
                .post(integrations::video_source::create_video_source),
        )
        .route(
            "/integrations/video-sources/deactivate",
            post(integrations::video_source::deactivate_video_sources),
        )
        // #546: static segment, so it must not be swallowed by `/{id}` below — axum's
        // matchit gives static segments priority, and
        // `video_source_status_route_is_not_shadowed_by_the_id_route` in state/tests.rs
        // pins that by driving the real router.
        .route(
            "/integrations/video-sources/status",
            get(integrations::video_source::video_source_status),
        )
        .route(
            "/integrations/video-sources/{id}",
            put(integrations::video_source::update_video_source)
                .delete(integrations::video_source::delete_video_source),
        )
        .route(
            "/integrations/video-sources/{id}/activate",
            post(integrations::video_source::activate_video_source),
        )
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
        .route("/ndi/time", get(integrations::ndi::ndi_time))
        .route(
            "/ndi/client-stats",
            post(integrations::ndi::ndi_client_stats),
        )
        .route(
            "/ndi/sessions/{session_id}/client-stats",
            post(integrations::ndi::ndi_session_client_stats),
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
    let router = router.route(
        "/test/ndi/kill-pipeline/{source_id}",
        post(integrations::ndi_whep::kill_pipeline_for_test),
    );
    let router = router
        .route("/group-colors", get(presentations::get_group_colors))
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
        .route("/presentations/trash", get(sync::list_trash))
        .route(
            "/presentations/{id}/restore",
            post(sync::restore_presentation),
        )
        .route(
            "/presentations/{id}/copy",
            post(presentations::copy_presentation),
        )
        .route(
            "/presentations/{id}",
            get(presentations::get_presentation_detail)
                .patch(presentations::update_presentation)
                .delete(presentations::delete_presentation),
        )
        .route(
            "/presentations/{presentation_id}/slides",
            post(presentations::insert_slide),
        )
        .route(
            "/presentations/{presentation_id}/slides/{slide_id}/stage-layout",
            put(slide_stage_layout::set_slide_stage_layout),
        )
        .route(
            "/presentations/{presentation_id}/slide-stage-layouts",
            get(slide_stage_layout::list_slide_stage_layouts),
        )
        .route(
            "/presentations/{presentation_id}/slides/{slide_id}/duplicate",
            post(presentations::duplicate_slide),
        )
        .route(
            "/presentations/{presentation_id}/slides/{slide_id}",
            patch(presentations::update_slide_content).delete(presentations::delete_slide),
        )
        .route(
            "/presentations/{presentation_id}/slides/reorder",
            post(presentations::reorder_slides),
        )
        .route(
            "/presentations/{presentation_id}/slides/paste",
            post(presentations::paste_slides),
        )
        .route("/timers/overview", get(timers::get_timers_overview))
        .route("/timers/command", post(timers::execute_timer_command))
        .route("/live/ws", get(live_websocket))
        .route(
            "/settings/features",
            get(features::get_feature_settings).post(features::update_feature_settings),
        )
        .route("/ai/chat", post(ai::chat))
        .route(
            "/ai/settings",
            get(ai::get_settings).put(ai::update_settings),
        )
        .route("/ai/conversation", get(ai::get_conversation))
        .route("/ai/clear", post(ai::clear_conversation))
        .route("/ai/status", get(ai::check_status))
        .route("/api/network-mode", get(network_mode::get_network_mode))
        // #851: the Bible study page, its manifest and service worker.
        .merge(study_pwa::routes())
        // #1080: the talk summaries of the Study page.
        .merge(talk_summary::routes())
        // #999: the guest endpoints `/listen/guest/*` + the operator's QR page.
        .merge(listen_guest::routes())
        // #852: šepkár tips for the interpreter (/interpreter/tips*).
        .merge(interpreter_tips::router())
        .merge(ui_usage::router())
        // #852 C1a: listening microphones + the VBAN receiver status.
        .merge(listen::router())
        // Stream-graphics REST API (/stream/api/*) — epic #718 PR-3 (#707).
        .merge(stream::router())
        // #1022: composition presets (/stream/api/presets*).
        .merge(stream_presets::router())
        // #779: lower-third nameplate list + show-state (/stream/api/*). Static
        // prefixes, collision-free with `/stream/{slug}` (reserved `api` slug).
        .merge(stream_nameplates::router())
        // #708: stream-graphics asset upload/serve/delete/list. Static
        // `/stream/assets` + `/stream/api/assets` prefixes; matchit gives them
        // priority over #706+'s `/stream/{slug}` catch, and both are reserved
        // slugs — collision-free regardless of merge order.
        .merge(stream_assets::routes())
        // #778: stream-graphics web-font upload/serve/delete/list + generated
        // /stream/fonts.css. Static `/stream/fonts*` prefixes; matchit gives
        // them priority over `/stream/{slug}`, and "fonts" is a reserved slug —
        // collision-free regardless of merge order.
        .merge(stream_fonts::routes())
        // #843: playback element — Drive mirror playlist / refresh / cached
        // files. Static `/stream/api/playback*` + `/stream/playback/*`
        // prefixes; "playback" is a reserved slug, so `/stream/{slug}` never
        // collides.
        .merge(stream_playback::routes())
        // #851: sermons + the Access identity (`/bible/sermons*`,
        // `/bible/study/identity`); static `/today` wins over `/{id}`; #915 bookmarks.
        .merge(bible::sermons::routes())
        .merge(bible::study::routes())
        // #1051: the Bible read aloud (`/bible/study/audio*`).
        .merge(bible::study_audio::routes())
        // #1067: the reading plans of the study page.
        .merge(bible::study_plan::routes())
        .merge(bible::places::routes())
        // #1102: the people named in the text, their family trees.
        .merge(bible::people::routes())
        .merge(bible::bookmarks::routes());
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

    // #760: a backend-agnostic AI-health summary so an EXTERNAL watchdog can
    // detect a dead AI backend within minutes (the SNV outage sat unnoticed
    // for 14 days). Served through a per-AppState SWR cache so tab fan-out on
    // this readiness probe never becomes a live `/models` request storm — it
    // never blocks or hangs the readiness probe.
    //
    // #771: in validate (schema-probe) startup mode, return the SWR cache's
    // cold placeholder WITHOUT invoking the producer — a schema-validation
    // probe boot must make no outbound AI request (a cold hit would probe the
    // AI backend inline). The `ai` schema is identical to a genuine cold hit.
    let ai = if state.startup_mode().is_validate() {
        crate::ai::health_cache::cold_placeholder()
    } else {
        ai_health::render_ai_health(&state, state.ai_health_cache()).await
    };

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

/// Query string of the `/live/ws` upgrade. The connecting UI tags itself with
/// `?surface=operator|tablet|stage` so the connect/disconnect log records which
/// surface opened the socket (see #471). `/live/ws` is shared by every UI and
/// the handshake carries no other surface signal, so it travels as a query param.
#[derive(serde::Deserialize, Default)]
struct LiveWsQuery {
    #[serde(default)]
    surface: Option<String>,
    /// `?preview=1` marks a PREVIEW stage client — the small live mirror the
    /// operator header embeds (`/stage?preview=1`, see stage_preview.rs / #460).
    /// A preview client receives every live event (so it renders live) but MUST
    /// NOT register in the stage-connection tracker: it is not a real stage TV
    /// and would otherwise inflate the operator's "N stage displays connected"
    /// monitor count. The exclusion is enforced server-side in serve_websocket.
    #[serde(default)]
    preview: Option<String>,
}

/// Normalise the `?surface=` query param to a non-empty label for logging.
/// A missing or empty value becomes `"unknown"`.
fn normalize_ws_surface(surface: Option<String>) -> String {
    match surface {
        Some(s) if !s.is_empty() => s,
        _ => "unknown".to_string(),
    }
}

/// True when the `?preview=` query param marks a preview stage client (`1` or
/// `true`). Preview clients are excluded from the stage-monitor count (#460).
fn ws_is_preview(preview: Option<String>) -> bool {
    matches!(preview.as_deref(), Some("1") | Some("true"))
}

#[instrument(skip_all)]
async fn live_websocket(
    ws: WebSocketUpgrade,
    Query(query): Query<LiveWsQuery>,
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
    let surface = normalize_ws_surface(query.surface);
    let preview = ws_is_preview(query.preview);
    ws.on_upgrade(move |socket| async move {
        crate::live::serve_websocket(hub, connections, socket, client_ip, peer, surface, preview)
            .await;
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
    fn remote_bible(err: &crate::bible_remote::RemoteBibleError) -> Self {
        let status = if err.is_unreachable() {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::BAD_GATEWAY
        };
        Self::new(status, anyhow::anyhow!(err.to_string()))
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
/// carries a typed `bible_remote::RemoteBibleError`. It can surface from any
/// handler that reads verses (resolve, passage lookup, trigger), so it is
/// mapped HERE too: 503 when the API is unreachable, 502 when it answered
/// unusably — with the error's own Slovak message for the operator's toast.
impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        if let Some(remote) = err.downcast_ref::<crate::bible_remote::RemoteBibleError>() {
            return Self::remote_bible(remote);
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

#[derive(Serialize)]
struct ErrorBody {
    message: String,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = Json(ErrorBody {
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

fn parse_uuid(field: &str, value: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(value)
        .map_err(|_| AppError::bad_request_message(format!("{field} must be a valid UUID")))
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
mod libraries_trash_tests;
#[cfg(test)]
mod presentations_copy_tests;
#[cfg(test)]
mod presentations_paste_tests;
#[cfg(test)]
mod presentations_slide_edit_tests;
#[cfg(test)]
mod stream_presets_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_source_tests;
