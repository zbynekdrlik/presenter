//! Thin entry point. All application modules live in `lib.rs` (#680 split —
//! see that file's doc comment for why). This file wires startup only.

use anyhow::Context;
use presenter_server::config::ServerConfig;
use presenter_server::https;
use presenter_server::router::{build_router, study_site};
use presenter_server::state::AppState;
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    setup_tracing();
    // #1011: every panic is an ERROR line; outside a contained task (the
    // supervised HTTPS tasks) it still ends the server, as `panic = "abort"` did.
    presenter_server::panic_policy::install();

    init_ndi();

    let config = ServerConfig::load()?;
    let startup_mode = config.startup_mode;
    let addr: SocketAddr = SocketAddr::from(([0, 0, 0, 0], config.http.port));
    // #1011: local HTTPS, off unless a name is set (always off in validate mode).
    let https = https::Https::from_env(startup_mode, &config.database.url);
    // #771: in validate (schema-probe) mode, `from_config` runs migrations +
    // opens the DB but starts no integrations. Any error here is therefore a
    // DB/migration failure — emit a STABLE, greppable marker so the deploy
    // "Validate database schema" step can distinguish a real broken migration
    // from a process that failed to start for another reason, instead of the
    // old blanket "migration is broken".
    let state = match AppState::from_config(config).await {
        Ok(state) => state,
        Err(err) => {
            if startup_mode.is_validate() {
                eprintln!("SCHEMA-VALIDATION-FAILED: {err:#}");
            }
            return Err(err);
        }
    };

    // #708: ensure the content-addressed stream-graphics asset directory exists
    // (next to presenter.db). Non-fatal: the upload handler also creates it on
    // demand, so a startup failure here (e.g. a transient permission issue)
    // must not stop the server from serving everything else.
    if let Err(err) = state.ensure_stream_assets_dir().await {
        tracing::warn!(?err, "failed to ensure stream-assets directory on startup");
    }

    // #778: ensure the uploaded-web-font directory (a `fonts/` subdir of the
    // asset dir) exists. Non-fatal for the same reason as the asset dir above —
    // the upload handler also creates it on demand.
    if let Err(err) = state.ensure_stream_fonts_dir().await {
        tracing::warn!(?err, "failed to ensure stream-fonts directory on startup");
    }

    // #830/#778: re-derive stored font weights, then warm verdicts (background).
    state.spawn_stream_font_startup();
    // #1080: a talk summary still `running` was cut off by this restart.
    state.close_cut_off_talk_summaries(startup_mode).await;
    // #1089: so is a place story still `running`.
    state.close_cut_off_place_stories(startup_mode).await;

    let app = build_router(state.clone());
    let app = study_site::with_study_site(app, study_site::host_from_env(), state.clone());
    let app = https::with_status(app, https.as_ref());

    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind to {addr}"))?;
    tracing::info!(%addr, "presenter server listening");

    // #423: launch the Android stage displays NOW that the listener is bound, so
    // the on-device `am start` lands on a serving server. Doing this during
    // `from_config` (before bind) raced the listener — the TV hit
    // connection-refused, showed the browser error page, and the #419
    // foreground-aware keep-alive then skipped the relaunch forever. Non-fatal:
    // a launch failure must never stop the server from serving.
    // #771: the Android stage launcher is an integration (ADB `am start` to the
    // TVs) — skip it in validate (schema-probe) mode. `from_config` already
    // skipped every other integration; this is the one that runs post-bind.
    if startup_mode.starts_integrations() {
        if let Err(err) = state.start_android_stage_displays().await {
            tracing::warn!(?err, "failed to launch android stage displays on startup");
        }
    }
    // Mock integrations (OSC/AbleSet/Resolume) bind FIXED localhost ports
    // (e.g. 127.0.0.1:8091). When a test server is spawned on a host that
    // already runs another mock-integrations build (e.g. the deployed
    // presenter-dev service on the self-hosted CI runner), those ports
    // collide and the second server fails to start. Tests that don't need the
    // mocks (the NDI WebRTC E2E lane) set PRESENTER_SKIP_MOCK_INTEGRATIONS=1
    // to skip them and avoid the conflict.
    // #771: mock integrations bind FIXED localhost ports — they are an
    // integration too, so keep them behind the SAME single startup-mode seam
    // (defence-in-depth: the release probe binary has no `mock-integrations`
    // feature, but a dev/E2E build run in validate mode must not bind them).
    #[cfg(feature = "mock-integrations")]
    if !startup_mode.starts_integrations() {
        tracing::info!("startup mode: validate — mock integrations skipped");
    } else if std::env::var_os("PRESENTER_SKIP_MOCK_INTEGRATIONS").is_none() {
        presenter_server::mock_integrations::start_all().await?;
    } else {
        tracing::info!("PRESENTER_SKIP_MOCK_INTEGRATIONS set — skipping mock integrations");
    }
    // #999: the guest-only listener — a second port with nothing but the
    // guest page (never in validate mode). Its failure never stops the app.
    if startup_mode.starts_integrations() {
        spawn_guest_listener(&state, addr).await;
        // #1011: the same MAIN router on 443, in its own tasks: nothing that
        // fails there stops or delays this port.
        https::spawn(https, addr.ip(), app.clone());
    }
    serve_with_peer_addr(listener, app).await
}

/// GStreamer and the hardware encoder. Nothing here stops the server.
fn init_ndi() {
    // Initialize GStreamer + register Rust plugins (webrtcsink, webrtchttp, ndisrc).
    // Startup logs loudly on missing pieces but does NOT crash the server —
    // the hard fail-loudly gate lives at pipeline-build time
    // (presenter_ndi::pipeline::NdiPipeline::build returns Err when no HW
    // H264 encoder is registered). That way the server still serves non-NDI
    // features even if encoder drivers are broken on the host.
    if let Err(e) = presenter_ndi::init() {
        tracing::error!("GStreamer init failed: {e:#}. NDI WebRTC disabled.");
    } else {
        match presenter_ndi::hw_h264_encoder() {
            Some(name) => {
                tracing::info!("NDI WebRTC encoder: {name}");
            }
            None => {
                // #540: say WHY there is no encoder. The old message only ever
                // advised installing driver packages — on PP every package was
                // installed and the real cause was that the service could not open
                // /dev/dri/renderD128 (no render-group grant), so the `va` plugin
                // registered nothing. Report the host's actual render-node state.
                let access = presenter_ndi::gpu::render_node_access();
                tracing::warn!(
                    render_node = presenter_ndi::gpu::RENDER_NODE,
                    ?access,
                    "no hardware H264 encoder (vah264enc / nvh264enc) registered — \
                     NDI WebRTC pipeline build will fail at activation. {}",
                    presenter_ndi::gpu::missing_encoder_hint(access)
                );
            }
        }
    }
}

/// Binds `PRESENTER_GUEST_PORT` (same interface as the main port) and serves
/// only the guest routes there; unset = no listener (INFO), a bind or serve
/// failure = ERROR and no listener — the public tunnel then answers 502, it
/// never reaches the app.
async fn spawn_guest_listener(state: &AppState, main: SocketAddr) {
    const TARGET: &str = "presenter::listen::guest";
    let Some(port) = state.guest_port() else {
        tracing::info!(target: TARGET, "no guest listener (PRESENTER_GUEST_PORT unset): the guest page is not served");
        return;
    };
    let addr = SocketAddr::new(main.ip(), port);
    match TcpListener::bind(addr).await {
        Ok(listener) => {
            tracing::info!(target: TARGET, %addr, "guest listener: only the guest page is served here");
            let app = presenter_server::router::build_guest_router(state.clone());
            tokio::spawn(async move {
                if let Err(err) = serve_with_peer_addr(listener, app).await {
                    tracing::error!(target: TARGET, %addr, ?err, "guest listener stopped");
                }
            });
        }
        Err(err) => {
            tracing::error!(target: TARGET, %addr, %err, "guest listener could not bind: no guest page");
        }
    }
}

/// Serve with connect-info so the live WS logs carry the real peer IP of each
/// stage TV (#793 — they were all `client_ip=anonymous`).
async fn serve_with_peer_addr(listener: TcpListener, app: axum::Router) -> anyhow::Result<()> {
    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service)
        .await
        .context("server failure")
}

fn setup_tracing() {
    if std::env::var_os("RUST_LOG").is_none() {
        std::env::set_var("RUST_LOG", "info,tower_http=debug,sqlx=warn");
    }

    // #852 C3-5: tungstenite TRACE-logs the raw upgrade request, the Soniox
    // `Authorization: Bearer` key included — capped at info whatever RUST_LOG says.
    let mut filter = tracing_subscriber::EnvFilter::from_default_env();
    if let Ok(cap) = "tungstenite::handshake=info".parse() {
        filter = filter.add_directive(cap);
    }
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .init();
}
