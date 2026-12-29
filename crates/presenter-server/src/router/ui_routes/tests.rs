use axum::http::{header, Method, StatusCode};

use crate::router::asked::{bytes_of, raw, request, respond};
use crate::state::AppState;

async fn home(state: &AppState) -> String {
    let response = respond(state, request(Method::GET, "/", None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(bytes_of(response).await).unwrap()
}

#[tokio::test]
async fn home_route_returns_menu() {
    let state = AppState::in_memory().await.unwrap();
    let body = home(&state).await;
    // #938: a phone page — laid out at the phone's width, in Slovak.
    assert!(body.contains(r#"<meta name="viewport" content="width=device-width, initial-scale=1""#));
    assert!(body.contains(r#"<html lang="sk""#));
    for label in [
        "Operátor",
        "Študovanie Biblie",
        "AI asistent",
        "Tablet",
        "Stream výstup (OBS)",
        "Nastavenia",
    ] {
        assert!(body.contains(label), "home page must name {label}");
    }
    assert!(body.contains("\"/stream/stream\""));
    assert!(body.contains("\"/ui/stream\""));
    // #938: the most used surfaces first (SNV's /ui/usage), the AI tab one tap
    // away. This replaces #737's "stream output first": OBS opens
    // /stream/stream from its own browser source, not from this page.
    let at = |href: &str| {
        body.find(&format!("href=\"{href}\""))
            .unwrap_or_else(|| panic!("home page must link {href}"))
    };
    let order = [
        "/ui/operator",
        "/ui/study",
        "/ui/operator/ai",
        "/ui/tablet",
        "/stream/stream",
    ];
    for pair in order.windows(2) {
        assert!(
            at(pair[0]) < at(pair[1]),
            "{} must come before {}",
            pair[0],
            pair[1]
        );
    }
}

#[tokio::test]
async fn home_route_links_match_live_routes() {
    let state = AppState::in_memory().await.unwrap();
    let body = home(&state).await;

    assert!(
        body.contains("/ui/camera"),
        "landing page must link to /ui/camera"
    );

    assert!(
        !body.contains("/ui/stage-design"),
        "landing page must not link to /ui/stage-design (no such route)"
    );

    let settings_link_count = body.matches("\"/ui/settings\"").count();
    assert_eq!(
        settings_link_count, 1,
        "landing page must link /ui/settings exactly once (was {settings_link_count})"
    );

    for path in [
        "/ui/operator",
        "/ui/operator/ai",
        "/ui/study",
        "/ui/tablet",
        "/ui/camera",
        "/ui/bible",
        "/ui/settings",
        "/ui/stream",
        "/ui/sepkar",
        "/ui/interpreter",
        "/stream/stream",
        "/stream/timer",
        "/stage",
        "/overlays/timer",
    ] {
        let (status, _) = raw(&state, Method::GET, path, None).await;
        // 200..=399 always acceptable. WASM-shell paths return 503 in
        // tests when the bundle isn't built — still proves the route is
        // registered. 500/502/404 = bug.
        let ok = matches!(status.as_u16(), 200..=399) || status == StatusCode::SERVICE_UNAVAILABLE;
        assert!(
            ok,
            "landing-page link {path} returned {status} — broken link",
        );
    }
}

/// #785: the browser sources of OBS still open the old address.
#[tokio::test]
async fn the_old_address_of_the_timer_leads_to_the_stream_output() {
    let state = AppState::in_memory().await.unwrap();
    let response = respond(&state, request(Method::GET, "/overlays/timer", None)).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(response.headers()[header::LOCATION], "/stream/timer");
}
