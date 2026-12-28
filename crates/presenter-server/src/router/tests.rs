//! What `router.rs` itself serves: the addresses of the pages, `/healthz` and
//! the live socket.

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::{header, Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use presenter_api::pages::ReadHealth;
use presenter_core::{LiveEvent, StageClientStatus};
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

use super::asked::{asked, bytes_of, raw, request, respond};
use super::{build_router, BUILD_CHANNEL, VERSION};
use crate::stage_connections::StageConnections;
use crate::state::AppState;

/// The answer has more in it than a page reads (`presenter_api::pages::Health`).
#[tokio::test]
async fn a_page_reads_the_version_and_the_cameras_of_the_health() {
    let state = AppState::in_memory().await.unwrap();
    let health = asked(&state, ReadHealth, (), ()).await.unwrap();
    assert_eq!(
        (&*health.version, &*health.channel),
        (VERSION, BUILD_CHANNEL)
    );
    assert!(health.ndi_pipelines.is_empty() && !health.ndi_pipelines_busy);
}

/// Those who watch the service from outside see a dead camera (#333) and a dead
/// AI (#760) only here, so the fields are always there, whatever they say.
#[tokio::test]
async fn the_health_always_tells_of_the_cameras_and_the_ai() {
    let state = AppState::in_memory().await.unwrap();
    let (status, health) = raw(&state, Method::GET, "/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(health["ndi_pipelines"].is_array(), "{health}");
    let ai = &health["ai"];
    assert!(ai["connected"].is_boolean(), "{ai}");
    assert!(ai["model"].is_string(), "{ai}");
    let error = ai.get("error").expect("the key is there without an error");
    assert!(error.is_null() || error.is_string(), "{ai}");
}

/// The interface is not built for the tests: then the address answers 503.
#[tokio::test]
async fn the_pages_of_the_interface_are_served_and_not_redirected() {
    let state = AppState::in_memory().await.unwrap();
    for page in ["/ui/operator", "/ui/tablet", "/stage"] {
        let response = respond(&state, request(Method::GET, page, None)).await;
        let status = response.status();
        let served = [StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE];
        assert!(served.contains(&status), "{page}: {status}");
        let moved = response.headers().get(header::LOCATION);
        assert!(moved.is_none(), "{page}: {moved:?}");
    }
}

/// The settings were a page of the server's own before (#347).
#[tokio::test]
async fn the_settings_are_a_page_of_the_interface() {
    let state = AppState::in_memory().await.unwrap();
    let response = respond(&state, request(Method::GET, "/ui/settings", None)).await;
    let status = response.status();
    assert!(
        matches!(status.as_u16(), 200..=399) || status == StatusCode::SERVICE_UNAVAILABLE,
        "{status}"
    );
    let page = String::from_utf8(bytes_of(response).await).unwrap();
    assert!(!page.contains("/ui/stage-design"), "no such route");
}

#[tokio::test]
async fn the_old_address_of_the_bible_leads_to_the_operator() {
    let state = AppState::in_memory().await.unwrap();
    let response = respond(&state, request(Method::GET, "/ui/bible", None)).await;
    assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(response.headers()[header::LOCATION], "/ui/operator/bible");
}

/// #361: a browser asks for it on every page, and a 404 is an error in the
/// console that hides the real ones.
#[tokio::test]
async fn a_browser_gets_the_icon_it_asks_for_on_every_page() {
    let state = AppState::in_memory().await.unwrap();
    let response = respond(&state, request(Method::GET, "/favicon.ico", None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let kind = response.headers()[header::CONTENT_TYPE].to_str().unwrap();
    assert!(kind.starts_with("image/"), "{kind}");
    assert!(!bytes_of(response).await.is_empty());
}

/// The router on a port, because [`respond`] cannot open a socket.
async fn on_a_port(state: AppState) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let serving = async move { axum::serve(listener, build_router(state)).await.unwrap() };
    (address, tokio::spawn(serving))
}

/// A stage page with its socket open, which has said that it is `id`.
async fn stage_page(
    server: SocketAddr,
    query: &str,
    id: Uuid,
) -> WebSocketStream<MaybeTlsStream<TcpStream>> {
    let address = format!("ws://{server}/live/ws?{query}");
    let (mut socket, _) = tokio_tungstenite::connect_async(&address).await.unwrap();
    let presence = json!({
        "type": "stage_presence",
        "client_id": id,
        "layout_code": "worship-snv",
    });
    let presence = Message::Text(presence.to_string().into());
    socket.send(presence).await.unwrap();
    socket
}

/// The ids of the counted displays, as soon as `id` is among them. It waits for
/// up to 6 s: beside the other tests the first message may take over 1 s.
async fn counted_with(connections: &StageConnections, id: Uuid) -> Vec<Uuid> {
    for _ in 0..300 {
        let counted = connections.snapshot().await;
        let ids: Vec<Uuid> = counted.iter().map(|one| one.id).collect();
        if ids.contains(&id) {
            return ids;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the display {id} was not counted");
}

// Two threads, so that the server and the page run beside each other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_ws_connection_registers_stage_presence() {
    let state = AppState::in_memory().await.unwrap();
    let connections = state.stage_connections_handle();
    let (address, server) = on_a_port(state).await;

    let id = Uuid::new_v4();
    let mut page = stage_page(address, "surface=stage", id).await;
    counted_with(&connections, id).await;

    page.close(None).await.unwrap();
    server.abort();
}

/// The small picture of the stage in the operator's header is a stage page too,
/// but no display (#460). It says so before the real one does, so by the time
/// the real one is counted it would have been.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_ws_preview_client_is_excluded_from_stage_count() {
    let state = AppState::in_memory().await.unwrap();
    let connections = state.stage_connections_handle();
    let (address, server) = on_a_port(state).await;

    let query = "surface=stage&preview=1";
    let mut preview = stage_page(address, query, Uuid::new_v4()).await;
    let id = Uuid::new_v4();
    let mut display = stage_page(address, "surface=stage", id).await;
    assert_eq!(counted_with(&connections, id).await, [id]);

    display.close(None).await.unwrap();
    preview.close(None).await.unwrap();
    server.abort();
}

/// A TV that comes back opens a new socket while the server still holds the old
/// one. When that one ends, the display is still there (#1142).
#[tokio::test]
async fn a_display_that_connected_again_outlives_its_old_socket() {
    let log = presenter_kit::capture::Capture::install();
    let state = AppState::in_memory().await.unwrap();
    let connections = state.stage_connections_handle();
    let mut told = state.live_hub().subscribe();
    let (address, server) = on_a_port(state).await;
    let id = Uuid::new_v4();
    let mut old = stage_page(address, "surface=stage", id).await;
    counted_with(&connections, id).await;
    while told.try_recv().is_ok() {}
    let new = stage_page(address, "surface=stage", id).await;
    let registered =
        async { while !matches!(told.recv().await, Ok(LiveEvent::StageConnection { .. })) {} };
    let registered = tokio::time::timeout(Duration::from_secs(6), registered).await;
    assert!(registered.is_ok(), "the new socket is not known");

    old.close(None).await.unwrap();
    let mut polls = 0;
    while log
        .events_with_message("live ws client disconnected")
        .is_empty()
    {
        polls += 1;
        assert!(polls < 300, "the old socket never ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let display = connections.snapshot().await.remove(0);
    assert_ne!(display.status, StageClientStatus::Disconnected);
    drop(new);
    server.abort();
}

/// A page that was so slow that it missed messages cannot know what it missed.
/// Its socket ends, so that it connects again and learns what is on (#1142).
#[tokio::test]
async fn a_page_that_missed_messages_has_to_connect_again() {
    let state = AppState::in_memory().await.unwrap();
    let (hub, connections) = (state.live_hub(), state.stage_connections_handle());
    let (address, server) = on_a_port(state).await;
    let id = Uuid::new_v4();
    let mut page = stage_page(address, "surface=stage", id).await;
    counted_with(&connections, id).await;

    // There is one thread, so none of them is sent before the last one is told.
    for number in 0..300 {
        let status = format!("status {number}");
        hub.publish(LiveEvent::NdiConnectionStatus { status });
    }
    let over = async { while let Some(Ok(_)) = page.next().await {} };
    let over = tokio::time::timeout(Duration::from_secs(5), over).await;
    assert!(over.is_ok(), "the page goes on without what it missed");
    server.abort();
}
