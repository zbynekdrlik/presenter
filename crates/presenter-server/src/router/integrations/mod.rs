pub(super) mod ableset;
pub(super) mod android_stage;
pub(super) mod audit;
pub(super) mod ndi;
pub(super) mod ndi_whep;
pub(super) mod osc;
pub(super) mod resolume;
pub(super) mod resolume_push_audit;
pub(super) mod video_source;

use axum::http::HeaderMap;
use std::net::SocketAddr;

/// Serde default for boolean fields that should default to `true`.
pub(super) const fn default_true() -> bool {
    true
}

/// Best-effort actor identification for settings audit rows.
///
/// Prefers the first hop from `X-Forwarded-For`, falls back to `X-Real-IP`,
/// and finally returns `"anonymous"` if neither header is present.
///
/// Audit rows stay header-only; the live WS logs use [`extract_client_ip`],
/// which also falls back to the socket peer (`ConnectInfo`, re-wired in
/// `main.rs` for #793).
pub(super) fn extract_actor(headers: &HeaderMap) -> String {
    forwarded_client_ip(headers).unwrap_or_else(|| "anonymous".to_string())
}

/// The client IP a reverse proxy reported: the first `X-Forwarded-For` hop,
/// else `X-Real-IP`. `None` when neither header carries a value.
fn forwarded_client_ip(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers.get("x-forwarded-for").and_then(|h| h.to_str().ok()) {
        let first = value.split(',').next().unwrap_or("").trim();
        if !first.is_empty() {
            return Some(first.to_string());
        }
    }
    if let Some(value) = headers.get("x-real-ip").and_then(|h| h.to_str().ok()) {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// The #793 rule: a request came through the tunnel (`cloudflared` on the same
/// box, a loopback peer) or has no peer at all (tests). Only then may proxy or
/// Access headers be trusted; a LAN client could send them itself.
pub(in crate::router) fn is_tunnel_peer(peer: Option<SocketAddr>) -> bool {
    peer.is_none_or(|addr| addr.ip().is_loopback())
}

/// Best-effort client IP for the live WS connect/disconnect logs (#793). A
/// non-loopback socket peer IS the client (LAN stage TVs send no forwarding
/// header — they were all logged as `anonymous` before) and a header it sends
/// is ignored, so a LAN client cannot spoof its logged IP. Only from a
/// loopback peer (the Cloudflare tunnel's `cloudflared`) or with no peer at all
/// (a server not served with connect-info, e.g. tests) is the proxy header
/// used; else `"anonymous"`.
pub(super) fn extract_client_ip(headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    match peer {
        Some(addr) if !is_tunnel_peer(peer) => addr.ip().to_string(),
        _ => forwarded_client_ip(headers)
            .or_else(|| peer.map(|addr| addr.ip().to_string()))
            .unwrap_or_else(|| "anonymous".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_actor, extract_client_ip};
    use crate::router::build_router;
    use crate::state::AppState;
    use axum::body::{to_bytes, Body};
    use axum::http::{HeaderMap, Request, StatusCode};
    use serde_json::{json, Value};
    use std::net::SocketAddr;
    use tower::ServiceExt;

    /// A wrong value is a mistake of who sent it, said in the words of the rule
    /// it breaks; until #1142 a wall and a television answered 500.
    #[tokio::test]
    async fn a_wrong_value_of_a_device_is_refused_in_the_words_of_its_rule() {
        let app = build_router(AppState::in_memory().await.unwrap());
        let device = |label: &str, host: &str, port: u16| json!({ "label": label, "host": host, "port": port, "isEnabled": false });
        let osc = |port: u16, address: &str| json!({ "enabled": false, "listenPort": port, "addressPattern": address, "velocityMode": "one_based" });
        let ableset = |host: &str, library: &str| json!({ "enabled": false, "host": host, "oscPort": 1, "httpPort": 1, "libraryName": library });
        let mut wrong: Vec<(&str, &str, Value, &str)> = vec![
            (
                "PUT",
                "/integrations/osc/settings",
                osc(0, "/note"),
                "osc port must be between 1 and 65535",
            ),
            (
                "PUT",
                "/integrations/osc/settings",
                osc(1, " "),
                "osc address cannot be empty",
            ),
            (
                "PUT",
                "/integrations/ableset/settings",
                ableset(" ", "Hymns"),
                "ableset host cannot be empty",
            ),
            (
                "PUT",
                "/integrations/ableset/settings",
                ableset("a.lan", " "),
                "library name cannot be empty",
            ),
            (
                "POST",
                "/integrations/video-sources",
                json!({ "ndiName": " " }),
                "NDI name cannot be empty",
            ),
        ];
        for devices in [
            "/integrations/resolume/hosts",
            "/integrations/android-stage/displays",
        ] {
            wrong.push((
                "POST",
                devices,
                device(" ", "a.lan", 1),
                "label cannot be empty",
            ));
            wrong.push((
                "POST",
                devices,
                device("Side", " ", 1),
                "host cannot be empty",
            ));
            wrong.push((
                "POST",
                devices,
                device("Side", "a.lan", 0),
                "port must be between 1 and 65535",
            ));
        }
        for (method, address, value, words) in wrong {
            let request = Request::builder()
                .method(method)
                .uri(address)
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()));
            let response = app.clone().oneshot(request.unwrap()).await.unwrap();
            let status = response.status();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let refusal = (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "message": words }),
            );
            assert_eq!((status, body), refusal, "{method} {address} {value}");
        }
    }

    #[test]
    fn extract_actor_prefers_first_x_forwarded_for_hop() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "1.2.3.4, 10.0.0.1".parse().unwrap());
        assert_eq!(extract_actor(&headers), "1.2.3.4");
    }

    #[test]
    fn extract_actor_falls_back_to_x_real_ip() {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", "5.6.7.8".parse().unwrap());
        assert_eq!(extract_actor(&headers), "5.6.7.8");
    }

    #[test]
    fn extract_actor_returns_anonymous_when_no_headers_present() {
        let headers = HeaderMap::new();
        assert_eq!(extract_actor(&headers), "anonymous");
    }

    #[test]
    fn extract_actor_skips_empty_x_forwarded_for() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "".parse().unwrap());
        headers.insert("x-real-ip", "9.9.9.9".parse().unwrap());
        assert_eq!(extract_actor(&headers), "9.9.9.9");
    }

    // #793: live WS clients were all logged as `client_ip=anonymous` (LAN TVs
    // send no forwarding header). The socket peer is now the fallback, while a
    // proxy header (Cloudflare tunnel → loopback peer) still wins.
    #[test]
    fn client_ip_falls_back_to_socket_peer_without_proxy_headers() {
        let peer: SocketAddr = "10.77.9.33:41522".parse().unwrap();
        assert_eq!(
            extract_client_ip(&HeaderMap::new(), Some(peer)),
            "10.77.9.33"
        );
    }

    #[test]
    fn client_ip_prefers_forwarded_header_over_tunnel_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
        let tunnel_peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(tunnel_peer)),
            "203.0.113.7",
            "behind the Cloudflare tunnel the peer is loopback — the header is the client",
        );
    }

    #[test]
    fn client_ip_is_anonymous_without_header_or_peer() {
        assert_eq!(extract_client_ip(&HeaderMap::new(), None), "anonymous");
    }

    // #793 review: a LAN client must not be able to spoof its logged IP —
    // the forwarding header is trusted only from a loopback peer (cloudflared).
    #[test]
    fn client_ip_ignores_forwarded_header_from_a_lan_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "1.2.3.4".parse().unwrap());
        let lan_peer: SocketAddr = "10.77.9.32:40000".parse().unwrap();
        assert_eq!(extract_client_ip(&headers, Some(lan_peer)), "10.77.9.32");
    }
}
