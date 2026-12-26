//! The Bible study at an address of its own (#1114, `bibliapp` / `bibliasnv`):
//! whoever may log in there gets the study and nothing else of presenter.
//!
//! - [`study_routes`] is the ONE list of what the study page asks for. The
//!   main app merges it, the study's address serves it alone, so a new study
//!   route belongs there and is at both at once.
//! - `PRESENTER_STUDY_HOST` names the address; a request for that host never
//!   reaches the main router, every path the study does not have is a 404.
//! - The page stands at `/` there: the shell carries `data-app="study"` (the
//!   guests' page has `/` too), with a manifest and a service worker of that
//!   scope. `/ui/study` answers as well and never redirects: the name's own
//!   DNS side may lead `/` there.
//! - `/live/ws` is a socket of the study's own events (`live.rs`).
//!
//! This only narrows what a login of the study reaches. It protects nothing by
//! itself: at the main address everything answers, as before.

use axum::extract::{Request, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use std::net::SocketAddr;
use tower::ServiceExt;

use super::{bible, integrations, study_pwa, tablet_pwa, talk_summary, ui_usage, wasm_ui};
use crate::listen::translate::config::bare_host;
use crate::state::AppState;

pub const STUDY_HOST_VAR: &str = "PRESENTER_STUDY_HOST";

/// Everything the study page asks for, but the live socket.
pub(super) fn study_routes() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(super::health))
        .route("/ui-pkg/{*path}", get(wasm_ui::wasm_ui_asset))
        .route(
            "/bible/translations",
            get(bible::translations::list_bible_translations),
        )
        .route("/bible/books", get(bible::browse::list_bible_books))
        .route("/bible/search", get(bible::browse::search_bible_passages))
        .route("/bible/resolve", post(bible::resolve::resolve_bible_slides))
        // #851: the page, its manifest and service worker.
        .merge(study_pwa::routes())
        // #1080: the talk summaries.
        .merge(talk_summary::routes())
        .merge(ui_usage::router())
        // #851: sermons + the Access identity (`/bible/sermons*`,
        // `/bible/study/identity`); static `/today` wins over `/{id}`; #915 bookmarks.
        .merge(bible::sermons::routes())
        .merge(bible::study::routes())
        // #1051: the Bible read aloud (`/bible/study/audio*`).
        .merge(bible::study_audio::routes())
        // #1067: the reading plans.
        .merge(bible::study_plan::routes())
        .merge(bible::places::routes())
        // #1102: the people named in the text, their family trees.
        .merge(bible::people::routes())
        .merge(bible::things::routes())
        .merge(bible::bookmarks::routes())
}

/// The whole of the study's own address.
fn study_site(state: AppState) -> Router {
    let router = Router::new()
        .route("/", get(wasm_ui::study_shell))
        .route("/manifest.json", get(study_pwa::site_manifest))
        .route("/sw.js", get(study_pwa::service_worker))
        .route("/favicon.ico", get(tablet_pwa::favicon))
        .route("/live/ws", get(study_websocket))
        .merge(study_routes());
    super::served(router, state)
}

async fn study_websocket(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<SocketAddr>>>,
    State(state): State<AppState>,
) -> Response {
    let hub = state.live_hub();
    let peer = peer.map(|axum::Extension(axum::extract::ConnectInfo(addr))| addr);
    let client_ip = integrations::extract_client_ip(&headers, peer);
    ws.on_upgrade(move |socket| crate::live::serve_study_websocket(hub, socket, client_ip))
}

/// The study's host name from the environment; `None` = the site has none.
#[must_use]
pub fn host_from_env() -> Option<String> {
    let host = bare_host(&std::env::var(STUDY_HOST_VAR).ok()?);
    (!host.is_empty()).then(|| {
        tracing::info!(host, "the study is served alone at its own address");
        host
    })
}

/// `app` with the study alone on `host`. The host decides BEFORE any route is
/// matched: a router inside another's route would see both paths' parameters.
pub fn with_study_site(app: Router, host: Option<String>, state: AppState) -> Router {
    let Some(host) = host else {
        return app;
    };
    let study = study_site(state);
    Router::new().fallback(move |request: Request| {
        let site = if is_for(&request, &host) {
            &study
        } else {
            &app
        };
        site.clone().oneshot(request)
    })
}

fn is_for(request: &Request, host: &str) -> bool {
    request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|asked| bare_host(asked) == host)
}

#[cfg(test)]
mod tests;
