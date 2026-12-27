//! The whole local HTTPS path over real TLS: the main router behind it, its
//! peer address, what a client can spoof, certificate changes, a taken port,
//! and the modes in which it must not run.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use futures_util::StreamExt;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

use super::proxy::ProxyProtocol;
use super::test_support::{now, served_end, TestCa, TlsClient, DAY, NAME};
use super::*;
use crate::access;
use crate::config::Env;
use crate::router::{build_guest_router, build_router};
use crate::state::AppState;

/// The certificate as `wstack_https::keep` gives it, changed by the test.
#[derive(Debug, Default)]
struct Shown(RwLock<Option<Arc<CertifiedKey>>>);

impl ResolvesServerCert for Shown {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.read().expect("lock").clone()
    }
}

struct Site {
    addr: SocketAddr,
    shown: Arc<Shown>,
    there: watch::Sender<bool>,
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
    site_on(addr, open, ProxyProtocol::Off).await
}

async fn site_on(addr: SocketAddr, open: Open, proxy: ProxyProtocol) -> Site {
    let status = HttpsStatus::new(NAME, addr.port());
    let plain = main_router().await.layer(Extension(status.clone()));
    let shown = Arc::<Shown>::default();
    let (there, is_there) = watch::channel(false);
    let listener = Listener {
        open,
        app: plain.clone(),
        name: NAME.into(),
        slot: CertSlot::new(NAME, shown.clone(), is_there),
        status: status.clone(),
        bind_retry: Duration::from_millis(50),
        proxy,
        header_timeout: Duration::from_millis(300),
    };
    tokio::spawn(async move { listener.run().await });
    Site {
        addr,
        shown,
        there,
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
        let chain = CertificateDer::pem_slice_iter(pem.as_bytes()).map(|one| one.expect("leaf"));
        let key = PrivateKeyDer::from_pem_slice(pem.as_bytes()).expect("key");
        let provider = rustls::crypto::ring::default_provider();
        let key = CertifiedKey::from_der(chain.collect(), key, &provider).expect("a pair");
        *self.shown.0.write().expect("lock") = Some(Arc::new(key));
        self.status.set_certificate(u64::try_from(end).ok(), None);
        self.there.send_replace(true);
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
    let site = site_on(addr, Box::new(open), ProxyProtocol::Off).await;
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

/// The settings of a site with these variables and its files in `dir`.
fn settings(dir: &Path, variables: &[(&str, &str)]) -> ServerConfig {
    let dir = [("PRESENTER_TLS_DIR", dir.to_str().expect("UTF-8"))];
    ServerConfig::read(&Env::of(&[&dir[..], variables].concat())).expect("settings")
}

/// #1138: the first start after the change uses the certificate that is there,
/// so none is asked for; without a token nobody can be asked anyway.
#[tokio::test]
async fn the_certificate_of_the_old_folder_is_served_and_carried_over_once() {
    let dir = tempfile::tempdir().expect("dir");
    let ca = TestCa::new();
    let old = dir.path().join("acme-v02.api.letsencrypt.org").join(NAME);
    std::fs::create_dir_all(&old).expect("folder");
    let old = old.join("certificate.pem");
    let mut ends = Vec::new();
    for days in [60, 80] {
        let pem = ca.leaf(&[NAME], now() - DAY, now() + days * DAY);
        std::fs::write(&old, &pem).expect("write");
        let settings = settings(dir.path(), &[("PRESENTER_TLS_NAME", NAME)]);
        let https = Https::new(&settings).expect("on");
        let status = https.status.clone();
        let app = with_status(main_router().await, Some(&https));
        let (addr, open) = reserved_port();
        let config = https.config.expect("good settings");
        start(&config, open, app, status.clone());
        // Not from Let's Encrypt, so an old iPad would not trust it.
        wait_for(&status, "certificateProblem").await;
        let problem = status.to_json(now())["problem"].to_string();
        assert!(problem.contains("old devices do not trust"), "{problem}");
        let client = TlsClient::trusting(&ca.pem);
        ends.push(served_end(
            &client.connect(addr, NAME).await.expect("a handshake"),
        ));
        assert_eq!(std::fs::read_to_string(&old).expect("it stays"), pem);
    }
    assert_eq!(ends[0], ends[1], "the second start has its own already");
}

#[test]
fn the_token_is_kept_for_the_certificate_and_forgotten_without_the_setting() {
    let dir = tempfile::tempdir().expect("dir");
    let token = "t".repeat(40);
    for set in [Some(token), None] {
        let given = set.as_deref().unwrap_or("");
        let given = [("PRESENTER_TLS_NAME", NAME), (config::TOKEN_VAR, given)];
        let config = settings(dir.path(), &given).https;
        let config = config.expect("on").expect("ok");
        let kept = store(&config).token().expect("readable");
        assert_eq!(kept.map(|token| token.secret().to_string()), set);
    }
}

#[tokio::test]
async fn the_schema_probe_and_an_unset_name_start_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let files = dir.path().join("tls");
    let probe = [
        ("PRESENTER_TLS_NAME", NAME),
        ("PRESENTER_STARTUP_MODE", "validate"),
    ];
    let probe = settings(&files, &probe);
    assert!(probe.https.is_some(), "it has a name");
    let probe = Https::new(&probe);
    assert!(probe.is_none(), "no listener, no client, no status");
    let unset = Https::new(&settings(&files, &[]));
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
    assert!(!files.exists(), "nothing is written");
}

#[tokio::test]
async fn a_bad_setting_is_on_healthz_and_port_80_goes_on() {
    let name = ("PRESENTER_TLS_NAME", "10.0.0.5");
    let https = Https::new(&settings(Path::new("/nowhere"), &[name])).expect("on");
    let app = with_status(main_router().await, Some(&https));
    let request = Request::builder().uri("/healthz").body(Body::empty());
    let answer = app.clone().oneshot(request.expect("request")).await;
    let body = axum::body::to_bytes(answer.expect("answer").into_body(), usize::MAX);
    let body: Value = serde_json::from_slice(&body.await.expect("body")).expect("JSON");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["https"]["state"], "misconfigured");
    spawn(Some(https), IpAddr::from([127, 0, 0, 1]), app);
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

// #1078: behind dcontroller's HAProxy (`mode tcp`, `send-proxy-v2`).

/// The listener with PROXY protocol v2 required, serving.
async fn proxied_site() -> Site {
    let (addr, open) = reserved_port();
    let site = site_on(addr, open, ProxyProtocol::V2).await;
    site.renew(90);
    site.wait_for("serving").await;
    site
}

fn v2_header(command: ppp::v2::Command, client: &str) -> Vec<u8> {
    use ppp::v2::{Builder, Protocol, Version};
    let client: SocketAddr = client.parse().expect("client");
    let proxy = SocketAddr::from(([127, 0, 0, 1], 4443));
    Builder::with_addresses(Version::Two | command, Protocol::Stream, (client, proxy))
        .build()
        .expect("header")
}

/// One request after `first`; the status and the request log's client.
async fn proxied_request(
    site: &Site,
    capture: &crate::tracing_capture::Capture,
    first: &[u8],
) -> (u16, String) {
    let mut stream = site
        .client()
        .connect_after(site.addr, NAME, first)
        .await
        .expect("a handshake");
    send(&mut stream, "GET /api/network-mode").await;
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer).await;
    let spans = capture.spans("tower_http::trace::make_span");
    let last = spans.last().expect("a request span");
    let client = last.field("client_ip").unwrap_or("").to_string();
    (split(&answer).0, client)
}

fn refused_peers(capture: &crate::tracing_capture::Capture) -> Vec<String> {
    capture
        .events_with_message("an HTTPS connection was not accepted")
        .iter()
        .map(|event| event.field("peer").unwrap_or("").to_string())
        .collect()
}

#[tokio::test]
async fn behind_the_proxy_the_app_sees_the_client_the_header_names() {
    use ppp::v2::Command;
    let site = proxied_site().await;
    let capture = crate::tracing_capture::Capture::install();
    let header = v2_header(Command::Proxy, "192.0.2.10:51000");
    let (status, client) = proxied_request(&site, &capture, &header).await;
    assert_eq!((status, client.as_str()), (200, r#""192.0.2.10""#));
    // The proxy's own check (LOCAL) is the socket's peer, as without a proxy.
    let local = v2_header(Command::Local, "192.0.2.10:51000");
    let (status, client) = proxied_request(&site, &capture, &local).await;
    assert_eq!((status, client.as_str()), (200, r#""127.0.0.1""#));
    // Behind a LOCAL header the peer is loopback, which on port 80 means the
    // tunnel: a spoofed header still changes nothing, because the guard
    // removes it before the address is read.
    let mut stream = site
        .client()
        .connect_after(site.addr, NAME, &local)
        .await
        .expect("a handshake");
    send(
        &mut stream,
        "GET /api/network-mode\nX-Forwarded-For: 203.0.113.9",
    )
    .await;
    let _ = stream.read_to_string(&mut String::new()).await;
    let spans = capture.spans("tower_http::trace::make_span");
    let last = spans.last().expect("a request span");
    assert_eq!(last.field("client_ip"), Some(r#""127.0.0.1""#));
}

#[tokio::test]
async fn behind_the_proxy_a_connection_without_a_good_header_is_closed() {
    let site = proxied_site().await;
    let capture = crate::tracing_capture::Capture::install();
    // A client straight to the port (no header): its ClientHello is no header.
    assert!(site.client().connect(site.addr, NAME).await.is_err());
    // A v1 header, and a v2 signature with a broken rest.
    let v1 = b"PROXY TCP4 192.0.2.10 127.0.0.1 51000 4443\r\n";
    assert!(site
        .client()
        .connect_after(site.addr, NAME, v1)
        .await
        .is_err());
    let mut garbled = v2_header(ppp::v2::Command::Proxy, "192.0.2.10:51000");
    garbled[12] = 0x2f; // version 2, command 15
    assert!(site
        .client()
        .connect_after(site.addr, NAME, &garbled)
        .await
        .is_err());
    // A connection that says nothing is closed after the header time-out.
    let mut silent = TcpStream::connect(site.addr).await.expect("connect");
    let mut byte = [0u8; 1];
    let read = tokio::time::timeout(Duration::from_secs(5), silent.read(&mut byte)).await;
    assert!(matches!(read, Ok(Ok(0)) | Ok(Err(_))), "closed: {read:?}");
    // Each one is logged (gated: WARN on the 1st, 2nd, 4th …) with the
    // socket's peer (no client known).
    let peers = refused_peers(&capture);
    assert_eq!(peers.len(), 4, "{peers:?}");
    assert!(
        peers.iter().all(|peer| peer.contains("127.0.0.1")),
        "{peers:?}"
    );
    // A handshake that fails AFTER a good header names the real client.
    let header = v2_header(ppp::v2::Command::Proxy, "192.0.2.10:51000");
    let client = site.client();
    let other = client.connect_after(site.addr, "evil.example.org", &header);
    assert!(other.await.is_err());
    let mut peers = Vec::new();
    for _ in 0..200 {
        peers = refused_peers(&capture);
        if peers.len() == 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(peers[4].contains("192.0.2.10"), "{peers:?}");
}

#[tokio::test]
async fn without_the_setting_a_proxy_header_is_never_read() {
    // The port as before #1078: the header is just bytes before the TLS
    // handshake, so the connection fails instead of taking the address.
    let site = site().await;
    let header = v2_header(ppp::v2::Command::Proxy, "192.0.2.10:51000");
    assert!(site
        .client()
        .connect_after(site.addr, NAME, &header)
        .await
        .is_err());
    assert!(site.client().connect(site.addr, NAME).await.is_ok());
}

#[tokio::test]
async fn without_the_setting_a_failed_handshake_is_logged_once_with_the_socket_peer() {
    let site = site().await;
    let capture = crate::tracing_capture::Capture::install();
    let client = site.client();
    assert!(client.connect(site.addr, "evil.example.org").await.is_err());
    for _ in 0..200 {
        if !refused_peers(&capture).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Give a second (double) line the time to show up.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let peers = refused_peers(&capture);
    assert_eq!(peers, ["127.0.0.1"], "exactly one line, the socket's peer");
    let events = capture.events_with_message("an HTTPS connection was not accepted");
    assert_eq!(events[0].level, tracing::Level::WARN);
}

#[test]
fn a_bind_address_that_does_not_fit_the_proxy_setting_is_warned_about() {
    let at = |ip: [u8; 4]| SocketAddr::from((ip, 4443));
    let lan = at([0, 0, 0, 0]);
    let loopback = at([127, 0, 0, 1]);
    assert_eq!(front_warning(loopback, ProxyProtocol::V2), None);
    assert_eq!(
        front_warning(lan, ProxyProtocol::Off),
        None,
        "as before #1078"
    );
    let open = front_warning(lan, ProxyProtocol::V2).expect("a warning");
    assert!(open.contains("any client address"), "{open}");
    let blind = front_warning(loopback, ProxyProtocol::Off).expect("a warning");
    assert!(blind.contains("looks like the tunnel"), "{blind}");
}
