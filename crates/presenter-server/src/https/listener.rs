//! The local HTTPS listener (#1011). It binds once there is a certificate to
//! serve (before that a client is refused at once instead of waiting), retries
//! a taken port, and picks up a renewed certificate from the [`CertSlot`].

use std::io;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum_server::accept::{TcpConfigAcceptor, TcpKeepaliveConfig, TcpSocketConfig};
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};

use super::cert::{server_config, CertSlot};
use super::status::HttpsStatus;
use super::{guard, LOG_TARGET};
use crate::listen::should_log_event;

/// The pause before a taken port is tried again.
pub(super) const BIND_RETRY: Duration = Duration::from_secs(60);
/// A client that vanished (a tablet out of Wi-Fi reach) is noticed after about
/// `KEEPALIVE_IDLE` + 3 probes, so its connection does not stay open for good.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(20);
const KEEPALIVE_PROBES: u32 = 3;

/// Opens the listening socket, on every try.
pub(super) type Open = Box<dyn Fn() -> io::Result<TcpListener> + Send + Sync>;

pub(super) struct Listener {
    pub(super) open: Open,
    /// The main app; the guard is added here, so it cannot be left out.
    pub(super) app: Router,
    pub(super) name: String,
    pub(super) slot: Arc<CertSlot>,
    pub(super) status: HttpsStatus,
    pub(super) bind_retry: Duration,
}

impl Listener {
    /// Serve for the life of the process.
    pub(super) async fn run(&self) {
        self.slot.ready().await;
        let mut failures = 0u64;
        loop {
            let error = match self.serve_once(&mut failures).await {
                Ok(()) => "the listener ended".to_string(),
                Err(err) => err.to_string(),
            };
            self.status.set_listening(Err(error.clone()));
            failures += 1;
            if should_log_event(failures) {
                tracing::error!(
                    target: LOG_TARGET, name = %self.name, %error, failures,
                    "no HTTPS (port 80 is not affected): trying again"
                );
            } else {
                tracing::debug!(target: LOG_TARGET, name = %self.name, %error, failures, "still no HTTPS");
            }
            tokio::time::sleep(self.bind_retry).await;
        }
    }

    async fn serve_once(&self, failures: &mut u64) -> io::Result<()> {
        let tls = server_config(Arc::clone(&self.slot)).map_err(io::Error::other)?;
        let socket = (self.open)()?;
        let addr = socket.local_addr()?;
        let tcp = TcpSocketConfig::new().nodelay(true).keepalive(
            TcpKeepaliveConfig::new()
                .time(KEEPALIVE_IDLE)
                .interval(KEEPALIVE_INTERVAL)
                .retries(KEEPALIVE_PROBES),
        );
        let acceptor = RustlsAcceptor::new(RustlsConfig::from_config(tls))
            .acceptor(TcpConfigAcceptor::new(tcp));
        let refused = AtomicU64::new(0);
        let server = axum_server::from_tcp(socket)?
            .acceptor(acceptor)
            .accept_error_handler(move |peer, error| log_refused(&refused, peer, error));
        self.status.set_listening(Ok(()));
        *failures = 0;
        tracing::info!(target: LOG_TARGET, %addr, name = %self.name, "HTTPS is served on the local network");
        let app = guard::guarded(self.app.clone(), &self.name);
        server
            .serve(app.into_make_service_with_connect_info::<SocketAddr>())
            .await
    }
}

/// A handshake that failed is the only trace an old device leaves here. Any
/// client can cause one, so the log is gated (#484).
fn log_refused(refused: &AtomicU64, peer: Option<&SocketAddr>, error: &io::Error) {
    let count = refused.fetch_add(1, Ordering::Relaxed) + 1;
    let peer = peer.map_or_else(|| "-".to_string(), |peer| peer.ip().to_string());
    if should_log_event(count) {
        tracing::warn!(target: LOG_TARGET, %peer, %error, count, "an HTTPS connection was not accepted");
    } else {
        tracing::debug!(target: LOG_TARGET, %peer, %error, count, "an HTTPS connection was not accepted");
    }
}
