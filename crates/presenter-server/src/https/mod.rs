//! Local HTTPS (#1011): the main app is also served on 443 for ONE public
//! name, with a Let's Encrypt certificate this server obtains and renews over
//! DNS-01, so a device on the church network reaches it directly (the router
//! answers the name with the LAN address) and not through the tunnel.
//!
//! - Opt-in: without `PRESENTER_TLS_NAME` nothing here runs.
//! - [`spawn`] is called after port 80 is bound and starts its own tasks. No
//!   failure here stops or delays port 80; it is logged and on `/healthz`.
//! - Only the main app's router is ever served here, behind `guard`; the guest
//!   listener (#999) is never reachable on it.
//!
//! Parts: `config` (environment), `keeper` (when to ask the CA), `acme` (one
//! attempt), `doh` + `dns01` (the challenge record), `store` (files), `cert`,
//! `listener`, `guard`, `status`. The rules: `.claude/rules/local-https.md`.
//! Ported in part from fohmixer (`fohmixer-hub` `acme.rs`, `cloudflare.rs`,
//! `tls.rs`, `https.rs`).

mod acme;
mod cert;
mod config;
mod dns01;
mod doh;
mod guard;
mod keeper;
mod listener;
mod proxy;
mod status;
mod store;
mod supervise;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod trust;

use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::Arc;

use axum::{Extension, Router};

pub(crate) use guard::DirectHttps;
pub use status::HttpsStatus;

use crate::state::StartupMode;
use acme::AcmeClient;
use cert::CertSlot;
use config::{HttpsConfig, RawEnv};
use keeper::Keeper;
use listener::{Listener, Open};
use store::Store;
use supervise::Supervisor;
use trust::Trust;

pub(crate) const LOG_TARGET: &str = "presenter::https";

/// What the environment asks for. `None` from [`Https::from_env`] = off.
pub struct Https {
    status: HttpsStatus,
    /// `None` = a setting that cannot be used (the status says which).
    config: Option<HttpsConfig>,
}

impl Https {
    /// Always `None` for the schema probe: it binds nothing and asks nobody.
    #[must_use]
    pub fn from_env(mode: StartupMode, db_url: &str) -> Option<Self> {
        Self::from_raw(mode, &RawEnv::read(), db_url)
    }

    fn from_raw(mode: StartupMode, raw: &RawEnv, db_url: &str) -> Option<Self> {
        if !mode.starts_integrations() {
            return None;
        }
        match config::parse(raw, db_url)? {
            Ok(config) => Some(Self {
                status: HttpsStatus::new(&config.name, config.port),
                config: Some(config),
            }),
            Err(reason) => {
                tracing::error!(target: LOG_TARGET, reason, "no local HTTPS: a setting cannot be used (port 80 is not affected)");
                Some(Self {
                    status: HttpsStatus::misconfigured(&reason),
                    config: None,
                })
            }
        }
    }
}

/// Give `/healthz` of `app` the status; without HTTPS the app is unchanged.
pub fn with_status(app: Router, https: Option<&Https>) -> Router {
    match https {
        Some(https) => app.layer(Extension(https.status.clone())),
        None => app,
    }
}

/// Start serving `app` (the MAIN router, with its status) on `ip` (or the
/// configured bind address, #1078), in tasks of their own. Returns at once.
pub fn spawn(https: Option<Https>, ip: IpAddr, app: Router) {
    let Some(Https { status, config }) = https else {
        tracing::info!(target: LOG_TARGET, "no local HTTPS ({} unset)", config::NAME_VAR);
        return;
    };
    let Some(config) = config else {
        return;
    };
    let client = client(&config);
    let addr = SocketAddr::new(config.bind.unwrap_or(ip), config.port);
    if let Some(warning) = front_warning(addr, config.proxy) {
        tracing::warn!(target: LOG_TARGET, %addr, warning);
    }
    let open = Box::new(move || TcpListener::bind(addr));
    start(&config, open, app, status, client);
}

/// A bind address and PROXY setting that do not fit together (#1078).
fn front_warning(addr: SocketAddr, proxy: proxy::ProxyProtocol) -> Option<&'static str> {
    match (proxy, addr.ip().is_loopback()) {
        // Anyone who reaches the port could name any client address.
        (proxy::ProxyProtocol::V2, false) => Some(
            "PROXY protocol on an address the network reaches: anyone there can name any \
             client address; bind it to loopback (PRESENTER_TLS_BIND)",
        ),
        // Only a proxy reaches it, and every client would look like the tunnel.
        (proxy::ProxyProtocol::Off, true) => Some(
            "HTTPS on loopback without the PROXY protocol: every client looks like the \
             tunnel (127.0.0.1); set PRESENTER_TLS_PROXY_PROTOCOL=v2 behind a proxy",
        ),
        _ => None,
    }
}

/// The ACME client; `None` without a DNS token (the stored certificate is
/// still served).
fn client(config: &HttpsConfig) -> Option<AcmeClient> {
    let token = config.token.clone()?;
    match acme::http_client(&config.directory) {
        Ok(http) => {
            let site = dns01::site_id(&config.name, &host_name());
            let dns = dns01::Cloudflare::new(http.clone(), token, &site);
            let doh = doh::Doh::new(http.clone());
            Some(AcmeClient::new(config, http, Box::new(dns), doh))
        }
        Err(error) => {
            tracing::error!(target: LOG_TARGET, %error, "the certificate cannot be renewed");
            None
        }
    }
}

fn start(
    config: &HttpsConfig,
    open: Open,
    app: Router,
    status: HttpsStatus,
    client: Option<AcmeClient>,
) {
    let slot = CertSlot::new(&config.name);
    let supervisor = |task| Supervisor {
        task,
        status: status.clone(),
        secrets: config.secrets(),
    };
    let store = Store::new(&config.dir);
    let (keeper, listener) = (supervisor("certificate task"), supervisor("listener"));
    let (name, secrets) = (config.name.clone(), config.secrets());
    let trust = Trust::for_directory(&config.directory);
    let (keeper_slot, keeper_status) = (slot.clone(), status.clone());
    let make_keeper = move || {
        Keeper::new(
            &name,
            store.clone(),
            keeper_slot.clone(),
            keeper_status.clone(),
            client.clone(),
            secrets.clone(),
        )
        .with_trust(trust.clone())
        .run()
    };
    tokio::spawn(keeper.run(make_keeper, |_| {}));
    let https = Arc::new(Listener {
        open,
        app,
        name: config.name.clone(),
        slot,
        status: status.clone(),
        bind_retry: listener::BIND_RETRY,
        proxy: config.proxy,
        header_timeout: listener::HEADER_TIMEOUT,
    });
    let make_listener = move || {
        let https = https.clone();
        async move { https.run().await }
    };
    let failed = move |why: &str| status.set_listening(Err(why.to_string()));
    tokio::spawn(listener.run(make_listener, failed));
}

/// This machine's name, for the challenge record's marker.
fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|name| name.trim().to_string())
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown host".to_string())
}
