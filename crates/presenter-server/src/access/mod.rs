//! Who is reading (#915): the e-mail of a person Cloudflare Access verified, and
//! the device that person used before.
//!
//! - **A verified login** = a `Cf-Access-Jwt-Assertion` token that `jwt` verifies
//!   (RS256 with the team's published keys, the site's AUD, the team issuer). The
//!   bare `Cf-Access-Authenticated-User-Email` header is never read: nothing
//!   proves it came from Cloudflare.
//! - **A remembered device** = the `presenter_device` cookie the server hands out
//!   after a verified login (`device_cookie`). At church the domain is reached
//!   through the Access BYPASS for the church IP (no login, no token), so this
//!   cookie is how the server still knows the person there.
//! - **Neither** (the LAN address, a device that never logged in) = nobody, and
//!   every reader gets the shared list, as before #915.
//!
//! The e-mail is a convenience scope (whose bookmarks, the sermon author label),
//! never a permission. The one permission here is a program's own key
//! (`program_keys`, #1163), and only for what people said. Logs: target `presenter::access`; the cookie value and the
//! token are never logged.

mod device_cookie;
mod jwt;
mod program_keys;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

use presenter_kit::worth_a_line;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::http::HeaderMap;

use crate::config::Shared;
pub(crate) use device_cookie::{CookieState, DeviceClaims, DeviceKey};
pub(crate) use jwt::{JwtConfig, JwtVerifier, KeyTiming};
use presenter_kit::Env;
pub(crate) use program_keys::ProgramKeys;

const LOG_TARGET: &str = "presenter::access";
const JWT_HEADER: &str = "cf-access-jwt-assertion";
const MAX_EMAIL_LEN: usize = 254;
/// The key file's name next to the site's sqlite file.
const DEVICE_KEY_FILE_NAME: &str = "access-device.key";

const TEAM_DOMAIN_ENV: &str = "PRESENTER_ACCESS_TEAM_DOMAIN";
const AUD_ENV: &str = "PRESENTER_ACCESS_AUD";
const CERTS_URL_ENV: &str = "PRESENTER_ACCESS_CERTS_URL";
const DEVICE_KEY_FILE_ENV: &str = "PRESENTER_ACCESS_DEVICE_KEY_FILE";

pub(crate) struct AccessConfig {
    /// The site's Access application; `Err` = what is missing or malformed.
    jwt: Result<JwtConfig, &'static str>,
    /// `None` = the key lives as long as the process.
    device_key_file: Option<PathBuf>,
}

impl AccessConfig {
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        let device_key_file = env.path(DEVICE_KEY_FILE_ENV);
        Self {
            jwt: JwtConfig::parse(
                env.text(TEAM_DOMAIN_ENV).as_deref(),
                env.text(AUD_ENV).as_deref(),
                env.text(CERTS_URL_ENV).as_deref(),
            ),
            device_key_file: device_key_file.or_else(|| device_key_next_to(&shared.database_url)),
        }
    }
}

/// Where an identity came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdentitySource {
    Jwt,
    DeviceCookie,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) email: String,
    pub(crate) source: IdentitySource,
}

/// What the server knows about one request.
#[derive(Debug, Default)]
pub(crate) struct Resolution {
    pub(crate) identity: Option<Identity>,
    /// A `Set-Cookie` value to add to the response (a new or refreshed device,
    /// or the removal of a refused cookie).
    pub(crate) set_cookie: Option<String>,
}

/// The facts of a request the resolution needs, read by the router glue.
#[derive(Clone, Copy)]
pub(crate) struct RequestFacts<'a> {
    pub(crate) headers: &'a HeaderMap,
    /// The socket peer is loopback (`cloudflared`) or unknown (tests): only then
    /// can a token have come from Cloudflare.
    pub(crate) from_tunnel: bool,
    /// The browser reached the site over https (the tunnel's
    /// `X-Forwarded-Proto: https`, or the local HTTPS listener).
    pub(crate) https: bool,
    /// Unix seconds.
    pub(crate) now: i64,
}

/// The identity service, one per site process, shared by every `AppState` clone.
pub(crate) struct AccessIdentity {
    jwt: Option<Arc<JwtVerifier>>,
    device: Option<DeviceKey>,
    /// Refused tokens in a row: logged at WARN on the #484 power-of-two gate.
    refused_tokens: AtomicU64,
}

impl AccessIdentity {
    pub(crate) fn new(jwt: Option<JwtVerifier>, device: Option<DeviceKey>) -> Self {
        Self {
            jwt: jwt.map(Arc::new),
            device,
            refused_tokens: AtomicU64::new(0),
        }
    }

    /// Nobody is identified by a login; a process-lifetime device key. The
    /// in-memory / test `AppState`s start with this, `from_config` replaces it.
    pub(crate) fn unconfigured() -> Self {
        Self::new(None, DeviceKey::open(None))
    }

    /// The site's service (`AppState::from_config`): the validate probe
    /// (`StartupMode::Validate`) writes no key file.
    pub(crate) fn for_site(config: &AccessConfig, mode: crate::state::StartupMode) -> Arc<Self> {
        let key_file = config.device_key_file.as_deref();
        let key_file = key_file.filter(|_| mode.starts_integrations());
        let jwt = Self::verifier(&config.jwt);
        Arc::new(Self::new(jwt, DeviceKey::open(key_file)))
    }

    fn verifier(config: &Result<JwtConfig, &'static str>) -> Option<JwtVerifier> {
        let config = match config {
            Ok(config) => config.clone(),
            Err(reason) => {
                tracing::warn!(
                    target: LOG_TARGET,
                    reason,
                    "Cloudflare Access is not configured: no reader is identified by a login \
                     (set {TEAM_DOMAIN_ENV} and {AUD_ENV})"
                );
                return None;
            }
        };
        let team = config.team_domain().to_string();
        let audiences = config.audiences().len();
        match JwtVerifier::new(config, KeyTiming::default()) {
            Ok(verifier) => {
                tracing::info!(target: LOG_TARGET, team = %team, audiences, "Cloudflare Access logins are verified");
                Some(verifier)
            }
            Err(err) => {
                tracing::warn!(target: LOG_TARGET, error = %err, "no HTTP client for the Access keys: no reader is identified by a login");
                None
            }
        }
    }

    /// Who sent this request, and a `Set-Cookie` to send: a new or refreshed
    /// device after a verified login, or the removal of a refused cookie.
    pub(crate) async fn resolve(&self, facts: RequestFacts<'_>) -> Resolution {
        let device = match &self.device {
            Some(key) => key.read(facts.headers, facts.now),
            None => CookieState::Absent,
        };
        if let Some(email) = self.verified_login(facts).await {
            let set_cookie = match &device {
                CookieState::Valid(claims) => self.cookie_for(&email, Some(claims), facts),
                // A stand-in key (key file unreadable) must not overwrite a cookie
                // of the real key: fixing the file brings that device back.
                CookieState::Refused if !self.key_is_persisted() => None,
                _ => self.cookie_for(&email, None, facts),
            };
            tracing::debug!(target: LOG_TARGET, source = "jwt", email = %email, "reader identified");
            return Resolution {
                identity: Some(Identity {
                    email,
                    source: IdentitySource::Jwt,
                }),
                set_cookie,
            };
        }
        match device {
            CookieState::Valid(claims) => {
                tracing::debug!(target: LOG_TARGET, source = "device-cookie", email = %claims.email, "reader identified");
                Resolution {
                    identity: Some(Identity {
                        email: claims.email,
                        source: IdentitySource::DeviceCookie,
                    }),
                    set_cookie: None,
                }
            }
            CookieState::Refused => {
                // A rotated key or a year-old cookie: remove it, so the browser
                // stops sending it (and the log stops seeing it). Never with a
                // stand-in key: the key file may be fixed, and these devices
                // must be known again then.
                let persisted = self.key_is_persisted();
                tracing::debug!(target: LOG_TARGET, source = "none", removed = persisted, "device cookie refused");
                Resolution {
                    identity: None,
                    set_cookie: persisted.then(|| device_cookie::removal(facts.https)),
                }
            }
            CookieState::Absent => {
                tracing::debug!(target: LOG_TARGET, source = "none", "reader not identified");
                Resolution::default()
            }
        }
    }

    fn key_is_persisted(&self) -> bool {
        self.device.as_ref().is_some_and(DeviceKey::is_persisted)
    }

    /// The e-mail of a token that verifies; a refused token is logged on the
    /// #484 power-of-two gate (a WARN per request would flood the journal while
    /// Cloudflare's keys are out of reach).
    async fn verified_login(&self, facts: RequestFacts<'_>) -> Option<String> {
        let token = facts.headers.get(JWT_HEADER)?.to_str().ok()?;
        if !facts.from_tunnel {
            tracing::debug!(target: LOG_TARGET, "Access token from a LAN peer ignored");
            return None;
        }
        let Some(verifier) = &self.jwt else {
            tracing::debug!(target: LOG_TARGET, "Access token ignored: Access is not configured");
            return None;
        };
        match verifier.verify(token).await {
            Ok(email) => {
                let refused = self.refused_tokens.swap(0, Ordering::Relaxed);
                if refused > 0 {
                    tracing::info!(target: LOG_TARGET, refused, "Access tokens verify again");
                }
                Some(email)
            }
            Err(err) => {
                let streak = self.refused_tokens.fetch_add(1, Ordering::Relaxed) + 1;
                if worth_a_line(streak) {
                    tracing::warn!(target: LOG_TARGET, reason = %err, streak, "Access token refused");
                } else {
                    tracing::debug!(target: LOG_TARGET, reason = %err, streak, "Access token refused");
                }
                None
            }
        }
    }

    /// A `Set-Cookie` for a verified login whose device has no current cookie
    /// for this e-mail (or one older than the refresh age).
    fn cookie_for(
        &self,
        email: &str,
        current: Option<&DeviceClaims>,
        facts: RequestFacts<'_>,
    ) -> Option<String> {
        let key = self.device.as_ref()?;
        if current.is_some_and(|claims| !claims.needs_refresh(email, facts.now)) {
            return None;
        }
        tracing::info!(
            target: LOG_TARGET,
            email = %email,
            secure = facts.https,
            refresh = current.is_some(),
            "device remembered for the reader"
        );
        Some(key.issue(email, facts.now, facts.https))
    }
}

/// The trimmed, lower-case e-mail; `None` when the value is no e-mail (no `@`,
/// longer than 254 characters).
pub(crate) fn normalize_email(raw: &str) -> Option<String> {
    let email = raw.trim().to_lowercase();
    (email.contains('@') && email.chars().count() <= MAX_EMAIL_LEN).then_some(email)
}

/// `access-device.key` next to the sqlite file of `db_url`; `None` for an
/// in-memory or empty url.
fn device_key_next_to(db_url: &str) -> Option<PathBuf> {
    let db_file = crate::state::stream_assets::sqlite_file_path(db_url)?;
    let parent = db_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    Some(parent.join(DEVICE_KEY_FILE_NAME))
}
