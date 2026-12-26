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
//! The certificate is `wstack-https`'s part (#1138): it gets, keeps and renews
//! it on a thread of its own. Here: `config` (environment), `cert` (only our
//! name gets it), `listener`, `proxy`, `guard`, `status`. The rules:
//! `.claude/rules/local-https.md`.

mod cert;
mod config;
mod guard;
mod listener;
mod proxy;
mod status;
mod supervise;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::Arc;

use axum::{Extension, Router};
use tokio::sync::watch;
use wstack_https::{Certificate, Store};

pub(crate) use guard::DirectHttps;
pub use status::HttpsStatus;

use crate::state::StartupMode;
use cert::CertSlot;
use config::{HttpsConfig, RawEnv};
use listener::{Listener, Open};
use supervise::Supervisor;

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
    let addr = SocketAddr::new(config.bind.unwrap_or(ip), config.port);
    if let Some(warning) = front_warning(addr, config.proxy) {
        tracing::warn!(target: LOG_TARGET, %addr, warning);
    }
    let open = Box::new(move || TcpListener::bind(addr));
    start(&config, open, app, status);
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

fn start(config: &HttpsConfig, open: Open, app: Router, status: HttpsStatus) {
    let (there, is_there) = watch::channel(false);
    let told = status.clone();
    let tell = move |https: wstack_https::Https| {
        there.send_replace(https.until.is_some());
        told.set_certificate(https.until, https.error);
    };
    let no_token = format!("{} is not set", config::TOKEN_VAR);
    let store = store(config);
    let kept = wstack_https::keep(config.name.clone(), "presenter", no_token, store, tell);
    let https = Arc::new(Listener {
        open,
        app,
        name: config.name.clone(),
        slot: CertSlot::new(&config.name, Arc::new(kept), is_there),
        status: status.clone(),
        bind_retry: listener::BIND_RETRY,
        proxy: config.proxy,
        header_timeout: listener::HEADER_TIMEOUT,
    });
    let supervisor = Supervisor {
        task: "listener",
        status: status.clone(),
    };
    let make_listener = move || {
        let https = https.clone();
        async move { https.run().await }
    };
    let failed = move |why: &str| status.set_listening(Err(why.to_string()));
    tokio::spawn(supervisor.run(make_listener, failed));
}

/// The files of this name, with the token of the environment and, once, the
/// certificate presenter 1.1 kept elsewhere (#1138): Let's Encrypt gives only a
/// few a week. What fails is logged; the part says on its own what is missing.
fn store(config: &HttpsConfig) -> Store {
    let store = Store::new(&config.dir).for_old_devices();
    let token = match &config.token {
        Some(token) => store.keep_token(token),
        None => store.forget_token(),
    };
    if let Err(error) = token {
        tracing::error!(target: LOG_TARGET, error, "the DNS token is not kept");
    }
    match carry_over(config, &store) {
        Ok(false) => {}
        Ok(true) => {
            tracing::info!(target: LOG_TARGET, name = %config.name, "the certificate of the old folder is used");
        }
        Err(error) => {
            tracing::error!(target: LOG_TARGET, error, "the certificate of the old folder is not used");
        }
    }
    store
}

/// Whether there was one to carry over. The old file stays, for a rollback.
fn carry_over(config: &HttpsConfig, store: &Store) -> Result<bool, String> {
    if store.certificate(&config.name)?.is_some() {
        return Ok(false);
    }
    let pem = match std::fs::read_to_string(&config.old_certificate) {
        Ok(pem) => pem,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.to_string()),
    };
    store.keep_certificate(&Certificate::read(pem, &config.name)?)?;
    Ok(true)
}
