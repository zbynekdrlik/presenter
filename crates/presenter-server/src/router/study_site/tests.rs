//! The study's own address (#1114): what it serves, and that nothing else of
//! presenter answers there.

use super::*;
use crate::router::build_router;
use axum::body::Body;
use axum::http::StatusCode;
use futures_util::StreamExt;
use presenter_core::LiveEvent;
use std::time::Duration;

const HOST: &str = "study.example.org";

async fn app() -> (Router, AppState) {
    let state = AppState::in_memory().await.expect("state");
    let app = with_study_site(
        build_router(state.clone()),
        Some(HOST.to_string()),
        state.clone(),
    );
    (app, state)
}

async fn ask(app: &Router, method: &str, host: &str, path: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host)
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// The study's page. In a build without the interface it is the 503 that names
/// the study's missing file, so another program's page never passes for it.
async fn the_study() -> (StatusCode, String) {
    let page = Program::Study.page().await;
    let status = page.status();
    let bytes = axum::body::to_bytes(page.into_body(), usize::MAX)
        .await
        .expect("body");
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn the_study_stands_at_the_root_of_its_own_address_only() {
    let (app, _) = app().await;
    for host in [HOST, "Study.Example.org:443"] {
        assert_eq!(
            ask(&app, "GET", host, "/").await,
            the_study().await,
            "{host}"
        );
    }
    let (status, manifest) = ask(&app, "GET", HOST, "/manifest.json").await;
    assert_eq!(status, StatusCode::OK);
    let manifest: serde_json::Value = serde_json::from_str(&manifest).expect("manifest");
    assert_eq!(manifest["start_url"], "/");
    assert_eq!(manifest["scope"], "/");
    assert_eq!(manifest["short_name"], "Biblia");
    assert_eq!(ask(&app, "GET", HOST, "/sw.js").await.0, StatusCode::OK);

    for host in ["presenter.example.org", "xstudy.example.org"] {
        let (status, body) = ask(&app, "GET", host, "/").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("/ui/operator"), "{host} is presenter's home");
        assert_eq!(ask(&app, "GET", host, "/libraries").await.0, StatusCode::OK);
        assert_eq!(
            ask(&app, "GET", host, "/manifest.json").await.0,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn the_study_finds_there_what_it_asks_for() {
    let (app, _) = app().await;
    assert_eq!(ask(&app, "GET", HOST, "/ui/study").await, the_study().await);
    for path in [
        "/healthz",
        "/favicon.ico",
        "/ui/study/manifest.json",
        "/ui/study/map/era-style.json",
        "/bible/translations",
        "/bible/sermons",
        "/bible/study/identity",
        "/bible/study/bookmarks",
        "/bible/study/places/a0a52ec",
        "/study/talk-summaries",
    ] {
        let (status, body) = ask(&app, "GET", HOST, path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }
}

#[tokio::test]
async fn nothing_else_of_presenter_answers_there() {
    let (app, _) = app().await;
    for (method, path) in [
        ("GET", "/ui/operator"),
        ("GET", "/ui/settings"),
        ("GET", "/ui/tablet"),
        ("GET", "/stage"),
        ("GET", "/libraries"),
        ("GET", "/presentations/trash"),
        ("GET", "/timers/overview"),
        ("GET", "/ai/settings"),
        ("GET", "/bible/wall"),
        ("GET", "/bible/preferences"),
        ("POST", "/bible/trigger"),
        ("POST", "/bible/clear"),
        ("GET", "/bible/presentations"),
        ("GET", "/bible/console-start"),
        ("POST", "/stage/layout"),
        ("GET", "/stream/stream"),
        ("GET", "/listen/transcripts/2026-12-31"),
    ] {
        let (status, _) = ask(&app, method, HOST, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
}

/// The socket there tells a change of a sermon's slides and nothing of the
/// service.
#[tokio::test]
async fn the_live_socket_there_tells_only_the_studys_events() {
    let (app, state) = app().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("port");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await });
    // The host the server is asked for is the study's, the socket is local.
    let stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    let (mut socket, _) =
        tokio_tungstenite::client_async(format!("ws://{HOST}/live/ws?surface=study"), stream)
            .await
            .expect("websocket");

    let hub = state.live_hub();
    let slides = || LiveEvent::BibleSlidesChanged {
        presentation_id: "sermon-1".to_string(),
    };
    // The upgrade subscribes on its own task: repeat until the socket hears.
    let first = loop {
        hub.publish(LiveEvent::StageLayout {
            code: "timer".to_string(),
        });
        hub.publish(slides());
        if let Ok(frame) = tokio::time::timeout(Duration::from_millis(200), socket.next()).await {
            break frame.expect("open").expect("frame");
        }
    };
    let told: LiveEvent = serde_json::from_str(first.to_text().expect("text")).expect("event");
    assert!(
        matches!(told, LiveEvent::BibleSlidesChanged { .. }),
        "{told:?}"
    );
}
