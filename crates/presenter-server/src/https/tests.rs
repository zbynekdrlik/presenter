//! The whole local HTTPS path over real TLS: the main router behind it, its
//! peer address, what a client can spoof, certificate changes, a taken port,
//! and the modes in which it must not run.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

use super::cert::Certificate;
use super::test_support::fake_ca::FakeCa;
use super::test_support::fake_cloudflare::{FakeCloudflare, TOKEN};
use super::test_support::fake_dns::FakeDns;
use super::test_support::{now, served_end, TestCa, TlsClient, DAY, NAME};
use super::*;
use crate::access;
use crate::router::{build_guest_router, build_router};
use crate::state::AppState;

struct Site {
    addr: SocketAddr,
    slot: std::sync::Arc<CertSlot>,
    status: HttpsStatus,
    ca: TestCa,
    /// The same router as on port 80.
    plain: Router,
}

/// A port that is ours from now on (no other test can take it) and refuses
/// connections until the listener opens it.
fn reserved_port() -> (SocketAddr, Open) {
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    let any = SocketAddr::from(([127, 0, 0, 1], 0));
    socket.bind(any).expect("bind");
    let addr = socket.local_addr().expect("addr");
    let socket = Mutex::new(Some(socket));
    let open = move || {
        let socket = socket.lock().expect("lock").take();
        let socket = socket.ok_or_else(|| std::io::Error::other("already open"))?;
        socket.listen(128)?.into_std()
    };
    (addr, Box::new(open))
}

async fn main_router() -> Router {
    let mut state = AppState::in_memory().await.expect("state");
    state.set_access_identity(access::test_support::identity());
    build_router(state)
}

/// The listener on a free port, not yet with a certificate.
async fn waiting_site() -> Site {
    let (addr, open) = reserved_port();
    site_on(addr, open).await
}

async fn site_on(addr: SocketAddr, open: Open) -> Site {
    let status = HttpsStatus::new(NAME, addr.port());
    let plain = main_router().await.layer(Extension(status.clone()));
    let slot = CertSlot::new(NAME);
    let listener = Listener {
        open,
        app: plain.clone(),
        name: NAME.into(),
        slot: slot.clone(),
        status: status.clone(),
        bind_retry: Duration::from_millis(50),
    };
    tokio::spawn(async move { listener.run().await });
    Site {
        addr,
        slot,
        status,
        ca: TestCa::new(),
        plain,
    }
}

async fn site() -> Site {
    let site = waiting_site().await;
    site.renew(90);
    site.wait_for("serving").await;
    site
}

impl Site {
    /// Serve a new certificate that ends in `days` days: its end.
    fn renew(&self, days: i64) -> i64 {
        let end = now() + days * DAY;
        let pem = self.ca.leaf(&[NAME], now() - 3600, end);
        let certificate = Certificate::parse(pem, NAME).expect("leaf");
        self.slot.set(&certificate);
        self.status.set_certificate(certificate.info);
        end
    }

    async fn wait_for(&self, state: &str) {
        wait_for(&self.status, state).await;
    }

    fn client(&self) -> TlsClient {
        TlsClient::trusting(&self.ca.pem)
    }

    async fn connect(&self) -> TlsStream<TcpStream> {
        self.client()
            .connect(self.addr, NAME)
            .await
            .expect("a handshake")
    }

    /// A request over HTTPS (`head` = method, path and extra header lines).
    async fn https(&self, head: &str) -> (u16, String, Value) {
        let mut stream = self.connect().await;
        send(&mut stream, head).await;
        let mut answer = String::new();
        // The server may end without a TLS close message; the text is whole.
        let _ = stream.read_to_string(&mut answer).await;
        split(&answer)
    }

    /// The same request on port 80, as cloudflared sends it (a loopback peer).
    async fn tunnel(&self, path: &str, headers: &[(&str, &str)]) -> (String, Value) {
        let mut request = Request::builder().uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).expect("request");
        let peer = SocketAddr::from(([127, 0, 0, 1], 40_000));
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.plain.clone().oneshot(request).await.expect("answer");
        let cookie = response
            .headers()
            .get("set-cookie")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX);
        let body = body.await.expect("body");
        (cookie, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

async fn wait_for(status: &HttpsStatus, state: &str) {
    for _ in 0..500 {
        if status.to_json(now())["state"] == state {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never {state}: {}", status.to_json(now()));
}

async fn send(stream: &mut TlsStream<TcpStream>, head: &str) {
    let (first, headers) = head.split_once('\n').unwrap_or((head, ""));
    let headers = headers.replace('\n', "\r\n");
    let gap = if headers.is_empty() { "" } else { "\r\n" };
    let text =
        format!("{first} HTTP/1.1\r\nHost: {NAME}\r\nConnection: close\r\n{headers}{gap}\r\n");
    stream.write_all(text.as_bytes()).await.expect("send");
}

/// The status, the lower-case head and the JSON body of an answer.
fn split(answer: &str) -> (u16, String, Value) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    let status = head.split(' ').nth(1).and_then(|code| code.parse().ok());
    (
        status.unwrap_or(0),
        head.to_ascii_lowercase(),
        serde_json::from_str(body).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn nothing_listens_before_there_is_a_certificate() {
    let site = waiting_site().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(TcpStream::connect(site.addr).await.is_err(), "refused");
    let (_, health) = site.tunnel("/healthz", &[]).await;
    assert_eq!(health["status"], "ok");
    assert_eq!(health["https"]["state"], "noCertificate");
    site.renew(90);
    site.wait_for("serving").await;
    assert_eq!(site.https("GET /healthz").await.0, 200);
}

#[tokio::test]
async fn https_serves_the_main_app_and_never_the_guest_one() {
    let site = site().await;
    let (status, head, health) = site.https("GET /healthz").await;
    assert_eq!((status, &health["status"]), (200, &json!("ok")));
    assert_eq!(health["https"]["state"], "serving");
    assert!(!head.contains("strict-transport-security"), "{head}");
    // Settings answer only on the main router; the guest one says 404.
    let path = "/listen/status";
    assert_eq!(site.https(&format!("GET {path}")).await.0, 200);
    let state = AppState::in_memory().await.expect("state");
    let request = Request::builder().uri(path).body(Body::empty());
    let guest = build_guest_router(state)
        .oneshot(request.expect("request"))
        .await
        .expect("answer");
    assert_eq!(guest.status(), 404);
    let other = "GET /healthz\nHost: evil.example.org";
    assert_eq!(site.https(other).await.0, 421, "a second Host");
}

#[tokio::test]
async fn only_the_configured_name_gets_a_handshake() {
    let site = site().await;
    assert!(site.client().connect(site.addr, NAME).await.is_ok());
    let other = site.client().connect(site.addr, "evil.example.org").await;
    let refused = other.expect_err("another name");
    assert!(refused.contains("AccessDenied"), "{refused}");
    let mut no_sni = site.client();
    no_sni.sni = false;
    let refused = no_sni.connect(site.addr, NAME).await;
    assert!(refused.expect_err("no name").contains("AccessDenied"));
    let stranger = TlsClient::trusting(&TestCa::new().pem);
    assert!(stranger.connect(site.addr, NAME).await.is_err());
}

#[tokio::test]
async fn an_ios_12_client_gets_tls_1_2_and_1_3_over_http_1_1() {
    use rustls::crypto::ring::cipher_suite as suite;
    let site = site().await;
    let mut old = site.client();
    old.versions = vec![&rustls::version::TLS12];
    old.provider.cipher_suites = vec![suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256];
    old.provider.kx_groups = vec![rustls::crypto::ring::kx_group::SECP256R1];
    old.alpn = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let stream = old.connect(site.addr, NAME).await.expect("TLS 1.2");
    let connection = stream.get_ref().1;
    let version = connection.protocol_version();
    assert_eq!(version, Some(rustls::ProtocolVersion::TLSv1_2));
    assert_eq!(connection.alpn_protocol(), Some(&b"http/1.1"[..]));
    let version = site.connect().await.get_ref().1.protocol_version();
    assert_eq!(version, Some(rustls::ProtocolVersion::TLSv1_3));
}

#[tokio::test]
async fn a_renewed_certificate_is_used_at_once_and_open_connections_go_on() {
    let site = site().await;
    let mut open = site.connect().await;
    let before = served_end(&open);
    let request = format!("wss://{NAME}/live/ws").into_client_request();
    let stream = site.connect().await;
    let socket = tokio_tungstenite::client_async(request.expect("request"), stream);
    let (mut socket, _) = socket.await.expect("upgrade");
    let first = socket.next().await.expect("open").expect("a message");
    assert!(first.is_text(), "{first:?}");

    let after = site.renew(120);
    assert_ne!(before, after);
    assert_eq!(served_end(&site.connect().await), after);

    send(&mut open, "GET /healthz").await;
    let mut answer = String::new();
    let _ = open.read_to_string(&mut answer).await;
    assert_eq!(split(&answer).0, 200, "{answer}");
    let payload = bytes::Bytes::from_static(b"still here");
    let ping = tokio_tungstenite::tungstenite::Message::Ping(payload.clone());
    futures_util::SinkExt::send(&mut socket, ping)
        .await
        .expect("send");
    let pong = async {
        while let Some(Ok(message)) = socket.next().await {
            if message.is_pong() {
                return message.into_data();
            }
        }
        bytes::Bytes::new()
    };
    let pong = tokio::time::timeout(Duration::from_secs(5), pong).await;
    assert_eq!(pong.expect("in time"), payload);
}

#[tokio::test]
async fn a_websocket_from_another_sites_page_is_refused() {
    let site = site().await;
    let open = |origin: String| {
        let site = &site;
        async move {
            let mut request = format!("wss://{NAME}/live/ws")
                .into_client_request()
                .expect("request");
            let origin = origin.parse().expect("origin");
            request.headers_mut().insert("origin", origin);
            tokio_tungstenite::client_async(request, site.connect().await).await
        }
    };
    assert!(open(format!("https://{NAME}")).await.is_ok());
    match open("https://evil.example.org".into()).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(answer)) => {
            assert_eq!(answer.status(), 403);
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn a_client_cannot_set_its_address_or_where_it_is() {
    let site = site().await;
    let capture = crate::tracing_capture::Capture::install();
    let spoofed = "GET /api/network-mode\nX-Forwarded-For: 203.0.113.9\n\
                   CF-Connecting-IP: 203.0.113.9\nX-Real-IP: 203.0.113.9";
    let (status, _, body) = site.https(spoofed).await;
    assert_eq!((status, body), (200, json!({ "mode": "local" })));
    let address = || {
        let spans = capture.spans("tower_http::trace::make_span");
        let last = spans.last().expect("a request span");
        last.field("client_ip").unwrap_or("").to_string()
    };
    assert_eq!(address(), r#""127.0.0.1""#, "the socket's own address");
    // The same headers through the tunnel keep their meaning on port 80.
    let headers = [
        ("x-forwarded-for", "203.0.113.9"),
        ("cf-connecting-ip", "203.0.113.9"),
    ];
    let (_, body) = site.tunnel("/api/network-mode", &headers).await;
    assert_eq!(body, json!({ "mode": "remote" }));
    assert_eq!(address(), r#""203.0.113.9""#);
}

#[tokio::test]
async fn a_login_never_counts_here_but_a_remembered_device_does() {
    let site = site().await;
    let path = "/bible/study/identity";
    let token = access::test_support::token("preacher@example.org");
    let me = json!({ "email": "preacher@example.org" });
    let nobody = json!({ "email": null });
    // A real token, sent straight to this listener from a loopback peer.
    let spoofed = format!(
        "GET {path}\nCf-Access-Jwt-Assertion: {token}\n\
         Cf-Access-Authenticated-User-Email: boss@example.org\nX-Forwarded-Proto: https"
    );
    let (status, head, body) = site.https(&spoofed).await;
    assert_eq!((status, &body), (200, &nobody));
    assert!(!head.contains("set-cookie"), "{head}");
    let email = format!("GET {path}\nCf-Access-Authenticated-User-Email: boss@example.org");
    assert_eq!(site.https(&email).await.2, nobody);

    // The same token through the tunnel identifies and leaves the cookie.
    let headers = [
        ("cf-access-jwt-assertion", token.as_str()),
        ("x-forwarded-proto", "https"),
    ];
    let (cookie, body) = site.tunnel(path, &headers).await;
    assert_eq!(body, me);
    assert!(cookie.contains("Secure"), "{cookie}");
    // Host-only: the browser sends it to the same name, whoever answers it.
    assert!(!cookie.to_ascii_lowercase().contains("domain="), "{cookie}");
    let pair = cookie.split(';').next().expect("pair");
    let known = site.https(&format!("GET {path}\nCookie: {pair}")).await;
    assert_eq!(known.2, me, "known on the local path");
    assert!(!known.1.contains("set-cookie"), "{}", known.1);
}

#[tokio::test]
async fn a_taken_port_shows_never_touches_port_80_and_is_taken_over_later() {
    // Another program has the port: a real bind fails while `taken` is set.
    // After that its socket is handed over, so no other test can get it.
    let other = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let addr = other.local_addr().expect("addr");
    let taken = std::sync::Arc::new(AtomicBool::new(true));
    let still_taken = taken.clone();
    let open = move || match still_taken.load(Ordering::SeqCst) {
        true => TcpListener::bind(addr),
        false => other.try_clone(),
    };
    let site = site_on(addr, Box::new(open)).await;
    site.renew(90);
    site.wait_for("notListening").await;
    let mut error = Value::Null;
    for _ in 0..500 {
        let (_, health) = site.tunnel("/healthz", &[]).await;
        assert_eq!(health["status"], "ok");
        error = health["https"]["listenError"].clone();
        if error.is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let error = error.as_str().unwrap_or("").to_string();
    assert!(error.contains("Address already in use"), "{error}");
    taken.store(false, Ordering::SeqCst);
    site.wait_for("serving").await;
    assert_eq!(site.https("GET /healthz").await.0, 200);
}

fn raw(directory: &str, dir: PathBuf) -> RawEnv {
    RawEnv {
        name: Some(NAME.into()),
        dir: Some(dir.into()),
        token: Some(TOKEN.into()),
        directory: Some(directory.into()),
        ..RawEnv::default()
    }
}

#[tokio::test]
async fn from_the_settings_to_a_served_certificate_and_again_without_any_network() {
    let dns = FakeDns::default();
    let api = FakeCloudflare::new(&dns, &["example.org"]);
    let (ca, directory) = FakeCa::start(&dns).await;
    let dir = tempfile::tempdir().expect("dir");
    let raw_env = raw(&directory, dir.path().to_path_buf());
    let https = Https::from_raw(StartupMode::Normal, &raw_env, "").expect("on");
    let app = with_status(main_router().await, Some(&https));
    let config = https.config.clone().expect("good settings");
    let http = acme::http_client(&directory).expect("client");
    let (follow, check) = dns.start().await;
    let token = config.token.clone().expect("token");
    let cloudflare = dns01::Cloudflare::at(http.clone(), &api.start().await, token, NAME);
    let resolvers = doh::Doh::at(http.clone(), &follow, &check);
    let waits = doh::Propagation {
        first: Duration::ZERO,
        every: Duration::from_millis(10),
        looks: 3,
    };
    let client = AcmeClient::new(&config, http, Box::new(cloudflare), resolvers)
        .with_waits(waits, Duration::from_secs(20));
    let (addr, open) = reserved_port();
    start(&config, open, app, https.status.clone(), Some(client));
    wait_for(&https.status, "serving").await;
    let trust = TlsClient::trusting(&ca.with(|ca| ca.test_ca.pem.clone()));
    let first = trust.connect(addr, NAME).await.expect("a handshake");

    // Another process on the same folder, when nothing outside answers: the
    // directory is only its folder's name here, the CA behind it is not asked.
    let asked = ca.with(|ca| ca.requests.len());
    let mut raw_env = raw(&directory, dir.path().to_path_buf());
    raw_env.token = None;
    let again = Https::from_raw(StartupMode::Normal, &raw_env, "").expect("on");
    let status = again.status.clone();
    let app = with_status(main_router().await, Some(&again));
    let config = again.config.clone().expect("good settings");
    let (addr, open) = reserved_port();
    start(&config, open, app, status.clone(), super::client(&config));
    wait_for(&status, "serving").await;
    let second = trust.connect(addr, NAME).await.expect("a handshake");
    assert_eq!(served_end(&first), served_end(&second));
    assert_eq!(ca.with(|ca| ca.requests.len()), asked);
}

#[tokio::test]
async fn the_schema_probe_and_an_unset_name_start_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let mut raw_env = raw("http://127.0.0.1:9/dir", dir.path().join("tls"));
    let probe = Https::from_raw(StartupMode::Validate, &raw_env, "");
    assert!(probe.is_none(), "no listener, no client, no status");
    raw_env.name = None;
    let unset = Https::from_raw(StartupMode::Normal, &raw_env, "");
    assert!(unset.is_none());
    let app = with_status(main_router().await, unset.as_ref());
    let request = Request::builder().uri("/healthz").body(Body::empty());
    let answer = app
        .oneshot(request.expect("request"))
        .await
        .expect("answer");
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX);
    let body: Value = serde_json::from_slice(&body.await.expect("body")).expect("JSON");
    assert_eq!(body["status"], "ok");
    assert!(body.get("https").is_none(), "{body}");
    assert!(!dir.path().join("tls").exists(), "nothing is written");
}

#[tokio::test]
async fn a_bad_setting_is_on_healthz_and_port_80_goes_on() {
    let mut raw_env = raw("http://127.0.0.1:9/dir", "/nowhere".into());
    raw_env.name = Some("10.0.0.5".into());
    let https = Https::from_raw(StartupMode::Normal, &raw_env, "").expect("on");
    let app = with_status(main_router().await, Some(&https));
    let request = Request::builder().uri("/healthz").body(Body::empty());
    let answer = app.clone().oneshot(request.expect("request")).await;
    let body = axum::body::to_bytes(answer.expect("answer").into_body(), usize::MAX);
    let body: Value = serde_json::from_slice(&body.await.expect("body")).expect("JSON");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["https"]["state"], "misconfigured");
    spawn(Some(https), IpAddr::from([127, 0, 0, 1]), app);
}

/// A DNS provider with a bug.
struct Panics;

#[async_trait::async_trait]
impl dns01::Dns01 for Panics {
    async fn find_zone(&self, _record: &str) -> Result<Option<dns01::Zone>, String> {
        panic!("a bug with {TOKEN}")
    }
    async fn publish(&self, _: &dns01::Zone, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    async fn remove_own(&self, _: &dns01::Zone, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[tokio::test]
async fn a_task_that_panics_is_logged_shown_and_does_not_touch_the_listener() {
    let dns = FakeDns::default();
    let dir = tempfile::tempdir().expect("dir");
    let raw_env = raw("http://127.0.0.1:9/dir", dir.path().to_path_buf());
    let https = Https::from_raw(StartupMode::Normal, &raw_env, "").expect("on");
    let config = https.config.clone().expect("good settings");
    let http = acme::http_client(&config.directory).expect("client");
    let (follow, check) = dns.start().await;
    let resolvers = doh::Doh::at(http.clone(), &follow, &check);
    let client = AcmeClient::new(&config, http, Box::new(Panics), resolvers);
    let (_addr, open) = reserved_port();
    let capture = crate::tracing_capture::Capture::install();
    let app = with_status(main_router().await, Some(&https));
    start(&config, open, app, https.status.clone(), Some(client));
    wait_for(&https.status, "taskFailed").await;
    let health = https.status.to_json(now());
    let problem = health["problem"].as_str().unwrap_or("").to_string();
    assert!(problem.contains("a bug with <hidden>"), "{problem}");
    let logged = capture.events_with_message("stopped");
    assert!(!logged.is_empty(), "logged as an ERROR");
    assert!(!format!("{logged:?}").contains(TOKEN));
}

#[tokio::test]
async fn http_2_is_refused_also_from_a_client_that_names_no_protocol() {
    let site = site().await;
    // No ALPN: the server cannot refuse HTTP/2 in the handshake.
    let stream = site.connect().await;
    let (send, connection) = h2::client::handshake(stream).await.expect("preface");
    tokio::spawn(connection);
    let mut send = send.ready().await.expect("settings");
    for host in [false, true] {
        let mut request = Request::builder()
            .version(axum::http::Version::HTTP_2)
            .uri(format!("https://{NAME}/healthz"));
        if host {
            request = request.header("host", NAME);
        }
        let request = request.body(()).expect("request");
        let (answer, _) = send.send_request(request, true).expect("send");
        assert_eq!(answer.await.expect("answer").status(), 505, "host: {host}");
    }
}
