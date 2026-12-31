//! #564: integration tests proving the port-drift auto-recovery loop against
//! a REAL (if minimal) HTTP server — a mock Arena that "moves" from one port
//! to another mid-test, exactly the field incident (resolume-pp configured on
//! 8090, Arena actually on 8091). Uses wiremock's
//! `MockServer::builder().listener(...)` to bind EXPLICIT ports (instead of
//! wiremock's usual random port) so the drift target (`configured_port + 1`)
//! is deterministic and controllable mid-test.

use super::driver::HostDriver;
use super::port_drift::probe_candidate_ports;
use super::types::ClipTarget;
use super::{resolume_http_client, ResolumeConnectionSnapshot, ResolumeConnectionState};
use chrono::Utc;
use presenter_core::{ResolumeHost, ResolumeHostId};
use reqwest::Client;
use std::net::TcpListener as StdTcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::RwLock;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A pair of CONSECUTIVE free ephemeral ports `(base, base + 1)` — both
/// verified bindable, then released. The port-drift tests need the drift
/// target to be exactly `configured_port + 1` (the #564 field incident:
/// resolume-pp configured on 8090, Arena actually on 8091) AND within the
/// driver's probe window, so the two ports must stay contiguous and BOTH be
/// free.
///
/// #744: the old `free_port()` grabbed ONE `:0` port and ASSUMED `+ 1` was
/// free without ever checking it — under parallel `cargo test` load another
/// process routinely held `base + 1`, so the tests' explicit
/// `bind(("127.0.0.1", base + 1))` panicked and red the whole Test job. This
/// binds `base` via `:0`, then ACTUALLY tries to bind `base + 1`; if that is
/// taken (or `base` is `u16::MAX`), it retries with a fresh `base`. `base + 1`
/// is now VERIFIED free at allocation instead of blindly assumed. The residual
/// release-then-rebind TOCTOU is the same negligible on-loopback window the
/// single-port helper already accepted.
pub(super) fn free_port_pair() -> (u16, u16) {
    for _ in 0..100 {
        let base_listener = StdTcpListener::bind("127.0.0.1:0").expect("bind base ephemeral port");
        let base = base_listener.local_addr().expect("base local addr").port();
        let Some(next) = base.checked_add(1) else {
            continue; // base == u16::MAX — no room for base + 1; retry
        };
        // Hold `base` while probing `next`, so a success proves BOTH ports
        // were simultaneously free.
        let Ok(next_listener) = StdTcpListener::bind(("127.0.0.1", next)) else {
            continue; // base + 1 already taken — pick a different base
        };
        drop(next_listener);
        drop(base_listener);
        return (base, next);
    }
    panic!("could not find a free consecutive port pair after 100 attempts");
}

#[test]
fn free_port_pair_returns_two_consecutive_ports() {
    // The port-drift tests rely on the drift target being exactly
    // `configured_port + 1` and inside the driver's probe window — the pair
    // MUST be contiguous. Deterministic: it asserts the invariant only and
    // never rebinds, so it cannot reintroduce the TOCTOU it guards against.
    let (base, next) = free_port_pair();
    assert_eq!(
        next,
        base + 1,
        "free_port_pair must return contiguous ports"
    );
}

async fn mount_arena(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v1/product"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "Arena", "major": 7, "minor": 13, "micro": 2, "revision": 0,
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/composition"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "Composition", "layers": [], "columns": [],
        })))
        .mount(server)
        .await;
}

/// A non-Resolume HTTP server on the drifted port — proves the probe does
/// NOT adopt just any server that happens to answer nearby.
async fn mount_unrelated_server(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v1/product"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "nginx",
        })))
        .mount(server)
        .await;
}

/// No other test binds here: every mock server sits on 127.0.0.1.
const ISOLATED_LOOPBACK: &str = "127.0.0.2";
/// Nor here, except the ports that stay silent.
const SILENT_LOOPBACK: &str = "127.0.0.3";

/// A port that neither takes nor refuses a connection, as on a Windows
/// computer whose firewall drops what nobody serves (#1209). Its queue holds
/// one connection that nobody accepts, and Linux drops the next ones.
struct SilentPort {
    _listener: TcpListener,
    _queued: TcpStream,
}

impl SilentPort {
    /// `None`: somebody has the port.
    async fn take(address: &str, port: u16) -> Option<Self> {
        let at = format!("{address}:{port}").parse().expect("an address");
        let socket = TcpSocket::new_v4().expect("a socket");
        socket.bind(at).ok()?;
        let listener = socket.listen(0).expect("listen");
        let queued = TcpStream::connect(at).await.expect("the one in the queue");
        Some(Self {
            _listener: listener,
            _queued: queued,
        })
    }
}

/// A client that gives up a silent port sooner than the one of the server.
fn impatient_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_millis(300))
        .build()
        .expect("a client")
}

fn host_config(port: u16) -> ResolumeHost {
    let now = Utc::now();
    ResolumeHost::new(
        ResolumeHostId::new(),
        "Test Arena".to_string(),
        "127.0.0.1".to_string(),
        port,
        true,
        now,
        now,
    )
}

/// Drive the fail→classify→probe cycle until the driver's dial state reaches
/// `expected_active`, bounded (retry-with-assert, per the project's E2E
/// discipline). A ONE-SHOT assert on a single cycle is racy on a loaded
/// runner: the dropped mock's shutdown is asynchronous, so the first dial
/// can land accepted-then-reset (classified Reset, not ConnectRefused — no
/// probe), and the 500ms probe budget can starve under llvm-cov
/// instrumentation (both seen as a real coverage-job flake, 2026-07-20).
/// Production recovers the same way this loop does — the driver probes again
/// on the NEXT connect-refused failure — so retrying does not weaken the
/// contract: the driver MUST reach `expected_active` within the bound.
async fn drive_until_active_port(
    driver: &mut HostDriver,
    status: &Arc<RwLock<ResolumeConnectionSnapshot>>,
    expected_active: Option<u16>,
    context: &str,
) {
    for _ in 0..20 {
        if driver.active_port == expected_active {
            return;
        }
        // An Ok here means the OLD mock was still draining its shutdown and
        // answered — not a failure of the drift logic; dial again.
        if let Err(err) = driver.refresh_mapping().await {
            driver.record_error(err, status).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(driver.active_port, expected_active, "{context}");
}

fn fresh_snapshot() -> Arc<RwLock<ResolumeConnectionSnapshot>> {
    Arc::new(RwLock::new(ResolumeConnectionSnapshot {
        state: ResolumeConnectionState::Connecting,
        last_success: None,
        last_latency_ms: None,
        last_error: None,
        last_error_kind: None,
        consecutive_failures: 0,
        last_attempt: None,
        error_since: None,
        next_retry_at: None,
        active_port: None,
        missing_clips: Vec::new(),
    }))
}

#[tokio::test]
async fn driver_adopts_the_drifted_port_after_a_connection_refused_and_reconnects() {
    let (configured_port, drifted_port) = free_port_pair();

    // Arena starts on the CONFIGURED port; a baseline fetch succeeds.
    let listener_a =
        StdTcpListener::bind(("127.0.0.1", configured_port)).expect("bind configured port");
    let server_a = MockServer::builder().listener(listener_a).start().await;
    mount_arena(&server_a).await;

    let mut driver = HostDriver::new(Client::new(), host_config(configured_port));
    let status = fresh_snapshot();

    driver
        .refresh_mapping()
        .await
        .expect("baseline fetch on the configured port succeeds");
    assert_eq!(driver.active_port, None, "no drift yet");

    // Arena "moves": the old listener drops (frees the configured port,
    // guaranteeing the next dial is refused) and a NEW listener is bound
    // EXPLICITLY on drifted_port, simulating Arena rebinding the next port up.
    drop(server_a);
    let listener_b = StdTcpListener::bind(("127.0.0.1", drifted_port)).expect("bind drifted port");
    let server_b = MockServer::builder().listener(listener_b).start().await;
    mount_arena(&server_b).await;

    // Fetches against the (now-refused) configured port fail; record_error
    // classifies ConnectRefused and probes the window until adoption.
    drive_until_active_port(
        &mut driver,
        &status,
        Some(drifted_port),
        "the driver must adopt the drifted port after a connect-refused probe",
    )
    .await;
    let snap = status.read().await.clone();
    assert_eq!(
        snap.active_port,
        Some(drifted_port),
        "the status snapshot must reflect the drift immediately, not after the next success"
    );

    // The NEXT fetch (now dialing the adopted port) succeeds.
    driver
        .refresh_mapping()
        .await
        .expect("subsequent fetch dials the adopted port and succeeds");
}

#[tokio::test]
async fn driver_heals_back_to_the_configured_port_once_it_answers_again() {
    let (configured_port, drifted_port) = free_port_pair();

    // Start drifted: Arena only answers on drifted_port; the driver has
    // already adopted it (simulating a prior drift discovery).
    let listener_b = StdTcpListener::bind(("127.0.0.1", drifted_port)).expect("bind drifted port");
    let server_b = MockServer::builder().listener(listener_b).start().await;
    mount_arena(&server_b).await;

    let mut driver = HostDriver::new(
        Client::new(),
        host_config(configured_port).with_active_port(Some(drifted_port)),
    );
    let status = fresh_snapshot();
    driver
        .refresh_mapping()
        .await
        .expect("baseline fetch on the drifted port succeeds");

    // Arena restarts cleanly and re-binds its CONFIGURED base port; the
    // drifted port goes away.
    drop(server_b);
    let listener_c =
        StdTcpListener::bind(("127.0.0.1", configured_port)).expect("rebind configured port");
    let server_c = MockServer::builder().listener(listener_c).start().await;
    mount_arena(&server_c).await;

    // Fetches (still dialing the now-dead drifted port) fail, and the probe
    // — which ALWAYS scans from the CONFIGURED port first — finds it healthy
    // again and heals back.
    drive_until_active_port(
        &mut driver,
        &status,
        None,
        "healing back to the configured port must clear active_port",
    )
    .await;
    let snap = status.read().await.clone();
    assert_eq!(
        snap.active_port, None,
        "the snapshot must clear the drift note too"
    );

    driver
        .refresh_mapping()
        .await
        .expect("subsequent fetch dials the configured port and succeeds");
}

#[tokio::test]
async fn probe_never_adopts_a_non_resolume_server_on_a_nearby_port() {
    let (configured_port, drifted_port) = free_port_pair();

    // Nothing listens on the configured port (guaranteed refused). A
    // DIFFERENT, non-Resolume HTTP server happens to be up on the next port —
    // the probe must NOT mistake it for a drifted Arena.
    //
    // Its own loopback address: the probe walks +-5 ports, and a parallel
    // test's mock Arena on an ephemeral 127.0.0.1 port inside that window
    // would be adopted, correctly, and fail this "nothing to adopt" assertion.
    let listener = StdTcpListener::bind((ISOLATED_LOOPBACK, drifted_port))
        .expect("bind unrelated server port");
    let unrelated = MockServer::builder().listener(listener).start().await;
    mount_unrelated_server(&unrelated).await;

    let mut host = host_config(configured_port);
    host.host = ISOLATED_LOOPBACK.to_string();
    let mut driver = HostDriver::new(Client::new(), host);
    let status = fresh_snapshot();

    let err = driver
        .refresh_mapping()
        .await
        .expect_err("nothing listens on the configured port");
    driver.record_error(err, &status).await;

    assert_eq!(
        driver.active_port, None,
        "a non-Resolume server on a nearby port must never be adopted as the active port"
    );
    let snap = status.read().await.clone();
    assert_eq!(
        snap.consecutive_failures, 1,
        "the failure is recorded normally — the probe just found nothing to adopt"
    );
}

/// #808: adopting a drifted port forgets that `/product` identified the OLD
/// dial target. Otherwise an Arena on the new port that lacks `/product`
/// (404) would be failed as "the server changed".
#[tokio::test]
async fn adopting_a_drifted_port_forgets_the_old_product_identity() {
    let (configured_port, drifted_port) = free_port_pair();
    let listener = StdTcpListener::bind(("127.0.0.1", drifted_port)).expect("bind drifted port");
    let server = MockServer::builder().listener(listener).start().await;
    mount_arena(&server).await;

    let mut driver = HostDriver::new(Client::new(), host_config(configured_port));
    driver.product_verified = true; // `/product` identified the configured port earlier
    let status = fresh_snapshot();

    drive_until_active_port(
        &mut driver,
        &status,
        Some(drifted_port),
        "the driver must adopt the drifted port after a connect-refused probe",
    )
    .await;

    assert!(
        !driver.product_verified,
        "the new dial target has not identified itself on /product yet"
    );
}

/// #1209: both Resolume computers at SNV drop a connection to a port where
/// nobody listens, so a moved Arena shows as a timeout, never as a refusal.
#[tokio::test]
async fn driver_finds_the_moved_port_on_a_computer_that_stays_silent() {
    let (configured_port, drifted_port) = free_port_pair();
    let _silent = SilentPort::take("127.0.0.1", configured_port)
        .await
        .expect("the configured port");
    let listener = StdTcpListener::bind(("127.0.0.1", drifted_port)).expect("bind drifted port");
    let server = MockServer::builder().listener(listener).start().await;
    mount_arena(&server).await;

    let mut driver = HostDriver::new(impatient_client(), host_config(configured_port));
    let status = fresh_snapshot();
    drive_until_active_port(
        &mut driver,
        &status,
        Some(drifted_port),
        "the driver must look for Arena when nobody took the connection",
    )
    .await;

    driver
        .refresh_mapping()
        .await
        .expect("the next fetch dials the adopted port and succeeds");
    assert_eq!(status.read().await.active_port, Some(drifted_port));
}

/// #1209: the first text that is lost starts the search, not the next look at
/// the wall ten seconds later. So the client of the server has to give up the
/// connection before the time for a text is over.
#[tokio::test]
async fn a_text_that_met_a_silent_port_starts_the_search() {
    let (configured_port, drifted_port) = free_port_pair();
    let _silent = SilentPort::take("127.0.0.1", configured_port)
        .await
        .expect("the configured port");
    let listener = StdTcpListener::bind(("127.0.0.1", drifted_port)).expect("bind drifted port");
    let server = MockServer::builder().listener(listener).start().await;
    mount_arena(&server).await;

    let client = resolume_http_client().expect("the client of the server");
    let mut driver = HostDriver::new(client, host_config(configured_port));
    let status = fresh_snapshot();
    let clip = ClipTarget {
        clip_id: 7,
        text_param_id: None,
        transforms: Vec::new(),
        opacity: None,
        fade: Duration::ZERO,
        connected: false,
        layer: 1,
    };
    let err = driver
        .trigger_clips(&[clip])
        .await
        .expect_err("nobody takes the connection");
    driver.record_error(err, &status).await;

    assert_eq!(driver.active_port, Some(drifted_port));
}

/// #1209: the worker of a wall does nothing else while it searches.
#[tokio::test]
async fn a_silent_computer_holds_the_search_up_only_once() {
    let (configured_port, _window) = silent_window().await;
    let mut host = host_config(configured_port);
    host.host = SILENT_LOOPBACK.to_string();
    let mut driver = HostDriver::new(Client::new(), host);

    let start = Instant::now();
    driver.probe_port_drift(&fresh_snapshot()).await;
    let took = start.elapsed();

    assert_eq!(driver.active_port, None, "no Arena is there");
    assert!(
        took < Duration::from_secs(2),
        "six silent ports were asked one after another: {took:?}"
    );
}

/// Every port that a search from the first one asks, all of them silent.
async fn silent_window() -> (u16, Vec<SilentPort>) {
    for _ in 0..100 {
        let listener = StdTcpListener::bind((SILENT_LOOPBACK, 0)).expect("a free port");
        let base = listener.local_addr().expect("its address").port();
        drop(listener);
        let mut window = Vec::new();
        for port in probe_candidate_ports(base) {
            window.extend(SilentPort::take(SILENT_LOOPBACK, port).await);
        }
        if window.len() == 6 {
            return (base, window);
        }
    }
    panic!("could not find six free ports in a row after 100 attempts");
}
