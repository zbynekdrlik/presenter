//! #915: the identity middleware over HTTP — the token sets the remembered
//! device, the cookie alone identifies the reader at church, the LAN and a
//! spoofed header identify nobody.

use std::net::SocketAddr;

use axum::extract::ConnectInfo;
use axum::http::header::SET_COOKIE;
use axum::http::{Method, StatusCode};
use serde_json::{json, Value};

use crate::access::test_support;
use crate::router::asked::{bytes_of, request, respond, with};
use crate::state::AppState;

async fn site() -> AppState {
    let mut state = AppState::in_memory().await.expect("state");
    state.set_access_identity(test_support::identity());
    state
}

/// `GET /bible/study/identity` → (status, body, Set-Cookie values).
async fn identity(
    state: &AppState,
    headers: &[(&'static str, &str)],
    lan: bool,
) -> (StatusCode, Value, Vec<String>) {
    let request = request(Method::GET, "/bible/study/identity", None);
    let mut request = with(request, headers);
    if lan {
        let peer: SocketAddr = "192.0.2.7:40000".parse().expect("peer");
        request.extensions_mut().insert(ConnectInfo(peer));
    }
    let response = respond(state, request).await;
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|value| value.to_str().expect("ascii").to_string())
        .collect();
    let body = serde_json::from_slice(&bytes_of(response).await).expect("json");
    (status, body, cookies)
}

#[tokio::test]
async fn a_login_at_home_is_remembered_for_the_church_bypass() {
    let state = site().await;
    let token = test_support::token("Preacher@Example.org");
    let (status, body, cookies) = identity(
        &state,
        &[
            ("cf-access-jwt-assertion", &token),
            ("x-forwarded-proto", "https"),
        ],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "email": "preacher@example.org" }));
    assert_eq!(cookies.len(), 1, "{cookies:?}");
    assert!(
        cookies[0].contains("HttpOnly") && cookies[0].contains("Secure"),
        "{cookies:?}"
    );

    // At church: no token, the browser sends the cookie back.
    let pair = cookies[0].split(';').next().expect("pair").to_string();
    let (_, body, cookies) = identity(&state, &[("cookie", &pair)], false).await;
    assert_eq!(body, json!({ "email": "preacher@example.org" }));
    assert!(cookies.is_empty(), "no new cookie for a remembered device");

    // Plain http through the tunnel: the cookie is not marked Secure.
    let (_, _, cookies) = identity(&state, &[("cf-access-jwt-assertion", &token)], false).await;
    assert!(!cookies[0].contains("Secure"), "{cookies:?}");
}

#[tokio::test]
async fn the_lan_a_spoofed_header_or_a_forged_token_is_nobody() {
    let state = site().await;
    let (_, body, cookies) = identity(
        &state,
        &[("cf-access-authenticated-user-email", "boss@example.org")],
        false,
    )
    .await;
    assert_eq!((body, cookies.len()), (json!({ "email": null }), 0));

    let forged = test_support::forge(&test_support::claims("boss@example.org"));
    let (_, body, cookies) = identity(&state, &[("cf-access-jwt-assertion", &forged)], false).await;
    assert_eq!((body, cookies.len()), (json!({ "email": null }), 0));

    let token = test_support::token("boss@example.org");
    let (_, body, cookies) = identity(&state, &[("cf-access-jwt-assertion", &token)], true).await;
    assert_eq!((body, cookies.len()), (json!({ "email": null }), 0));

    let (_, body, _) = identity(&state, &[], false).await;
    assert_eq!(body, json!({ "email": null }));
}

#[tokio::test]
async fn a_site_without_access_config_identifies_nobody() {
    let state = AppState::in_memory().await.expect("state");
    let token = test_support::token("preacher@example.org");
    let (_, body, cookies) = identity(&state, &[("cf-access-jwt-assertion", &token)], false).await;
    assert_eq!((body, cookies.len()), (json!({ "email": null }), 0));
}

#[test]
fn the_cookie_goes_only_on_responses_no_shared_cache_keeps() {
    use super::may_carry_cookie;
    use axum::http::header::CACHE_CONTROL;
    use axum::http::HeaderMap;
    let with = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(CACHE_CONTROL, value.parse().expect("value"));
        headers
    };
    assert!(may_carry_cookie(StatusCode::OK, &HeaderMap::new()));
    assert!(may_carry_cookie(StatusCode::OK, &with("no-store")));
    assert!(may_carry_cookie(
        StatusCode::OK,
        &with("private, max-age=60")
    ));
    assert!(!may_carry_cookie(
        StatusCode::OK,
        &with("public, max-age=31536000, immutable")
    ));
    assert!(!may_carry_cookie(StatusCode::OK, &with("max-age=3600")));
    assert!(!may_carry_cookie(
        StatusCode::SWITCHING_PROTOCOLS,
        &HeaderMap::new()
    ));
}

#[tokio::test]
async fn the_cookie_response_is_private_and_a_cached_asset_carries_none() {
    let state = site().await;
    let token = test_support::token("preacher@example.org");
    let token = [("cf-access-jwt-assertion", token.as_str())];
    let identity = request(Method::GET, "/bible/study/identity", None);
    let identity = respond(&state, with(identity, &token)).await;
    assert!(identity.headers().contains_key(SET_COOKIE));
    assert_eq!(
        identity
            .headers()
            .get(axum::http::header::CACHE_CONTROL)
            .map(|v| v.to_str().expect("ascii")),
        Some("private, no-store")
    );
    // `/favicon.ico` is `public, max-age=86400`: a shared cache may keep it.
    let asset = request(Method::GET, "/favicon.ico", None);
    let asset = respond(&state, with(asset, &token)).await;
    assert_eq!(asset.status(), StatusCode::OK);
    assert!(!asset.headers().contains_key(SET_COOKIE));
}
