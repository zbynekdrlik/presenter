//! The service the recordings talk to, started the way `main` starts it.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::ableset::SongObservation;
use crate::config::ServerConfig;
use crate::router::build_router;
use crate::state::AppState;

/// It has its own threads, so ending it ends everything it was doing, as the
/// end of the process does.
pub(super) struct Service {
    runtime: Option<Runtime>,
    pub(super) pages: SocketAddr,
    pub(super) buttons: SocketAddr,
    song: watch::Receiver<SongObservation>,
}

impl Service {
    pub(super) async fn start(database: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let port = free_port();
        let mut config = ServerConfig::for_tests(url_of(database));
        config.companion.enabled_override = Some(true);
        config.companion.port_override = Some(port);
        // Known, so the start does not ask the internet for it.
        config.local_public_ip = Some("203.0.113.7".to_string());
        let started = runtime.spawn(async move {
            let state = AppState::from_config(&config).await.unwrap();
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let address = listener.local_addr().unwrap();
            let song = state.subscribe_song_observations();
            let app = build_router(state).into_make_service_with_connect_info::<SocketAddr>();
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            (address, song)
        });
        let (pages, song) = started.await.unwrap();
        Self {
            pages,
            song,
            buttons: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            runtime: Some(runtime),
        }
    }

    /// Waits until it has read that AbleSet plays `song`; how long that took.
    pub(super) async fn learns(&self, song: Option<&str>) -> Duration {
        let began = Instant::now();
        let is_known = |read: &SongObservation| match song {
            Some(name) => read.song_id.is_some() && name.starts_with(read.prefix()),
            None => read.song_id.is_none(),
        };
        let mut read = self.song.clone();
        read.wait_for(is_known).await.unwrap();
        began.elapsed()
    }

    pub(super) async fn end(&mut self) {
        let runtime = self.runtime.take().unwrap();
        let ended = move || runtime.shutdown_timeout(Duration::from_secs(5));
        tokio::task::spawn_blocking(ended).await.unwrap();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

pub(super) fn url_of(database: &Path) -> String {
    format!("sqlite://{}?mode=rwc", database.display())
}

/// A port the service is told to listen on. It is below the range the system
/// gives out by itself, so nobody takes it before the service does.
pub(super) fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(21_000);
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        let here = (Ipv4Addr::UNSPECIFIED, port);
        if std::net::TcpListener::bind(here).is_ok() && std::net::UdpSocket::bind(here).is_ok() {
            return port;
        }
    }
}
