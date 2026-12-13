//! What the local HTTPS listener accepts (#1011): the outermost layer of its
//! router. Port 80 never runs it (the tunnel's origin stays as it was).
//!
//! - No HTTP/2, else 505. ALPN offers only HTTP/1.1, but a client that skips
//!   ALPN could still use HTTP/2, which our WebSocket routes do not know.
//! - Only requests for the configured name (exactly one `Host`, any port),
//!   else 421. The TLS handshake has already refused every other SNI; together
//!   they stop DNS rebinding.
//! - No write and no WebSocket upgrade from another site's page, else 403. A
//!   WebSocket upgrade is outside the browser's CORS rules, so it is checked
//!   here; the app has no CORS layer, so no other origin has a reason to call.
//! - Everything an HTTP proxy could have set is removed. Only a TCP
//!   pass-through may sit in front of this listener (#1078: dcontroller's SNI
//!   proxy), which adds no header, so such a header can only come from the
//!   client itself. The client address is the connection's `ConnectInfo`, set
//!   by `proxy::PeerAcceptor` (the socket peer, or the PROXY v2 header's
//!   source); no Access token is ever read, and LAN/WAN is "local".

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{HOST, ORIGIN, UPGRADE};
use axum::http::{HeaderMap, Method, StatusCode, Version};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;

use super::LOG_TARGET;

/// On every request of the local HTTPS listener: the browser came over https
/// and never through the tunnel, whatever its peer address is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DirectHttps;

/// Wrap the whole app (its 404 included) for the HTTPS listener.
pub(super) fn guarded(app: Router, name: &str) -> Router {
    app.layer(middleware::from_fn_with_state(
        Arc::<str>::from(name),
        check,
    ))
}

async fn check(State(name): State<Arc<str>>, mut request: Request, next: Next) -> Response {
    if let Err((status, reason)) = allowed(&request, &name) {
        tracing::debug!(target: LOG_TARGET, %status, reason, "request refused");
        return (status, reason).into_response();
    }
    strip_proxy_headers(request.headers_mut());
    request.extensions_mut().insert(DirectHttps);
    next.run(request).await
}

fn allowed(request: &Request, name: &str) -> Result<(), (StatusCode, &'static str)> {
    if request.version() > Version::HTTP_11 {
        return Err((StatusCode::HTTP_VERSION_NOT_SUPPORTED, "HTTP/1.1 only"));
    }
    let misdirected = (StatusCode::MISDIRECTED_REQUEST, "unknown host name");
    let host = single(request.headers(), &HOST).ok_or(misdirected)?;
    let target = request.uri().authority();
    if !names(host, name) || target.is_some_and(|target| !names(target.as_str(), name)) {
        return Err(misdirected);
    }
    let headers = request.headers();
    let reads = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if (reads && !headers.contains_key(UPGRADE)) || !headers.contains_key(ORIGIN) {
        return Ok(());
    }
    match single(headers, &ORIGIN).and_then(|origin| origin.strip_prefix("https://")) {
        Some(origin) if authority(origin) == authority(host) => Ok(()),
        _ => Err((StatusCode::FORBIDDEN, "a page of another site")),
    }
}

/// The header's value when the request has it exactly once, as text.
fn single<'a>(headers: &'a HeaderMap, name: &axum::http::HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

/// `host[:port]` as the lower-case host and its port (443 without one);
/// `None` for anything else.
fn authority(text: &str) -> Option<(String, u16)> {
    let (host, port) = match text.split_once(':') {
        Some((_, port)) if !port.bytes().all(|byte| byte.is_ascii_digit()) => return None,
        Some((host, port)) => (host, port.parse().ok()?),
        None => (text, 443),
    };
    Some((host.to_ascii_lowercase(), port))
}

fn names(text: &str, name: &str) -> bool {
    authority(text).is_some_and(|(host, _)| host == name)
}

fn strip_proxy_headers(headers: &mut HeaderMap) {
    const NAMES: [&str; 5] = [
        "forwarded",
        "x-real-ip",
        "x-client-ip",
        "true-client-ip",
        "cdn-loop",
    ];
    let stripped: Vec<_> = headers
        .keys()
        .filter(|key| {
            let key = key.as_str();
            key.starts_with("cf-") || key.starts_with("x-forwarded-") || NAMES.contains(&key)
        })
        .cloned()
        .collect();
    for key in stripped {
        headers.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    const NAME: &str = "app.example.org";

    fn app() -> Router {
        async fn echo(request: Request) -> String {
            let direct = request.extensions().get::<DirectHttps>().is_some();
            let mut keys: Vec<_> = request.headers().keys().map(|k| k.as_str()).collect();
            keys.sort_unstable();
            format!("{direct} {}", keys.join(","))
        }
        guarded(Router::new().route("/echo", get(echo).post(echo)), NAME)
    }

    async fn send(method: &str, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::empty()).expect("request");
        let response = app().oneshot(request).await.expect("response");
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("body");
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn only_the_configured_name_is_answered_even_for_a_404() {
        for host in [NAME, "APP.example.ORG", "app.example.org:8443"] {
            assert_eq!(
                send("GET", "/echo", &[("host", host)]).await.0,
                200,
                "{host}"
            );
        }
        for host in [
            "evil.example.org",
            "10.0.0.5",
            "localhost",
            "app.example.org.",
            "app.example.org.evil.org",
            "app.example.org:",
            "app.example.org:x",
            "app.example.org:99999",
            "app.example.org:+443",
            "user@app.example.org",
            "[::1]",
            "",
        ] {
            for path in ["/echo", "/missing"] {
                let status = send("GET", path, &[("host", host)]).await.0;
                assert_eq!(status, 421, "{host:?} {path}");
            }
        }
        assert_eq!(send("GET", "/echo", &[]).await.0, 421, "no Host");
        let two = [("host", NAME), ("host", "evil.example.org")];
        assert_eq!(send("GET", "/echo", &two).await.0, 421, "two Hosts");
        let other = "https://evil.example.org/echo";
        assert_eq!(send("GET", other, &[("host", NAME)]).await.0, 421);
        assert_eq!(send("GET", "/missing", &[("host", NAME)]).await.0, 404);
    }

    #[tokio::test]
    async fn a_page_of_another_site_can_neither_write_nor_open_a_socket() {
        let own = format!("https://{NAME}");
        let upgrade = ("upgrade", "websocket");
        for origin in [
            "https://evil.example.org",
            "http://app.example.org",
            "https://app.example.org:8443",
            "https://app.example.org.evil.org",
            "null",
        ] {
            let headers = [("host", NAME), ("origin", origin)];
            let post = send("POST", "/echo", &headers).await;
            assert_eq!(post.0, 403, "POST {origin}");
            let socket = [headers[0], headers[1], upgrade];
            assert_eq!(send("GET", "/echo", &socket).await.0, 403, "WS {origin}");
            assert_eq!(send("GET", "/echo", &headers).await.0, 200, "GET {origin}");
        }
        let headers = [("host", NAME), ("origin", own.as_str()), upgrade];
        assert_eq!(send("POST", "/echo", &headers).await.0, 200);
        assert_eq!(send("GET", "/echo", &headers).await.0, 200);
        // A client that is no browser (Companion, curl) sends no Origin.
        assert_eq!(send("POST", "/echo", &[("host", NAME)]).await.0, 200);
        let port = [
            ("host", "app.example.org:8443"),
            ("origin", "https://app.example.org:8443"),
        ];
        assert_eq!(send("POST", "/echo", &port).await.0, 200, "same port");
        let twice = [("host", NAME), ("origin", own.as_str()), ("origin", "null")];
        assert_eq!(send("POST", "/echo", &twice).await.0, 403, "two Origins");
    }

    #[tokio::test]
    async fn every_proxy_header_is_gone_and_the_request_is_marked_direct() {
        let (status, body) = send(
            "GET",
            "/echo",
            &[
                ("host", NAME),
                ("CF-Connecting-IP", "203.0.113.9"),
                ("cf-access-jwt-assertion", "x"),
                ("Cf-Access-Authenticated-User-Email", "boss@example.org"),
                ("cf-anything-new", "x"),
                ("X-Forwarded-For", "127.0.0.1"),
                ("x-forwarded-for", "10.0.0.1"),
                ("x-forwarded-proto", "http"),
                ("x-forwarded-host", "evil.example.org"),
                ("forwarded", "for=1.1.1.1"),
                ("x-real-ip", "1.1.1.1"),
                ("x-client-ip", "1.1.1.1"),
                ("true-client-ip", "1.1.1.1"),
                ("cdn-loop", "cloudflare"),
                ("cookie", "presenter_device=x"),
            ],
        )
        .await;
        assert_eq!(
            (status, body.as_str()),
            (StatusCode::OK, "true cookie,host")
        );
    }
}
