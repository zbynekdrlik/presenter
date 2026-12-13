//! The settings of the local HTTPS listener (#1011), all from the environment.
//! Without [`NAME_VAR`] nothing here runs. A setting that cannot be used turns
//! HTTPS off with a reason (logged, on `/healthz`); it never stops the server.

use std::ffi::OsString;
use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;

use axum::http::Uri;

use super::proxy::ProxyProtocol;
use crate::listen::translate::config::{bare_host, GUEST_HOST_VAR};

pub(crate) const NAME_VAR: &str = "PRESENTER_TLS_NAME";
pub(crate) const PORT_VAR: &str = "PRESENTER_TLS_PORT";
/// #1078: the address the HTTPS port binds (unset = the main port's, 0.0.0.0);
/// behind dcontroller's proxy `127.0.0.1`.
pub(crate) const BIND_VAR: &str = "PRESENTER_TLS_BIND";
/// #1078: `v2` = every connection starts with a PROXY protocol v2 header.
pub(crate) const PROXY_VAR: &str = "PRESENTER_TLS_PROXY_PROTOCOL";
pub(crate) const DIR_VAR: &str = "PRESENTER_TLS_DIR";
pub(crate) const TOKEN_VAR: &str = "PRESENTER_ACME_DNS_TOKEN";
pub(crate) const CONTACT_VAR: &str = "PRESENTER_ACME_CONTACT";
pub(crate) const DIRECTORY_VAR: &str = "PRESENTER_ACME_DIRECTORY";

pub(crate) const DEFAULT_PORT: u16 = 443;
/// Let's Encrypt, production.
pub(crate) const DEFAULT_DIRECTORY: &str = "https://acme-v02.api.letsencrypt.org/directory";
/// The data folder's name next to the sqlite file.
const DEFAULT_DIR_NAME: &str = "tls";

/// A value that never shows in `Debug` (there is no `Display`).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<set>")
    }
}

/// A usable configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HttpsConfig {
    /// The one public name 443 answers (lower case).
    pub(crate) name: String,
    pub(crate) port: u16,
    /// `None` = the main port's address.
    pub(crate) bind: Option<IpAddr>,
    pub(crate) proxy: ProxyProtocol,
    /// The folder of the files for this CA directory AND this name: a new name
    /// neither waits for the old name's certificate nor touches its files.
    pub(crate) dir: PathBuf,
    pub(crate) token: Option<Secret>,
    /// An e-mail address, so it never shows either.
    pub(crate) contact: Option<Secret>,
    pub(crate) directory: String,
}

impl HttpsConfig {
    /// What must never be logged, stored with an error, or shown.
    pub(crate) fn secrets(&self) -> Vec<Secret> {
        [&self.token, &self.contact]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }
}

/// The raw values, so the parsing is tested without the process environment.
#[derive(Clone, Default)]
pub(crate) struct RawEnv {
    pub(crate) name: Option<String>,
    pub(crate) port: Option<String>,
    pub(crate) bind: Option<String>,
    pub(crate) proxy: Option<String>,
    pub(crate) dir: Option<OsString>,
    pub(crate) token: Option<String>,
    pub(crate) contact: Option<String>,
    pub(crate) directory: Option<String>,
    pub(crate) guest_host: Option<String>,
}

impl RawEnv {
    pub(crate) fn read() -> Self {
        let value = |name: &str| std::env::var(name).ok();
        Self {
            name: value(NAME_VAR),
            port: value(PORT_VAR),
            bind: value(BIND_VAR),
            proxy: value(PROXY_VAR),
            dir: std::env::var_os(DIR_VAR),
            token: value(TOKEN_VAR),
            contact: value(CONTACT_VAR),
            directory: value(DIRECTORY_VAR),
            guest_host: value(GUEST_HOST_VAR),
        }
    }
}

/// `None` = off; `Err` = on, but a value cannot be used (never quoted).
pub(crate) fn parse(raw: &RawEnv, db_url: &str) -> Option<Result<HttpsConfig, String>> {
    let name = trimmed(raw.name.as_deref())?.to_ascii_lowercase();
    Some(parse_enabled(name, raw, db_url))
}

fn parse_enabled(name: String, raw: &RawEnv, db_url: &str) -> Result<HttpsConfig, String> {
    if !is_public_name(&name) {
        return Err(format!("{NAME_VAR} must be one full host name"));
    }
    if trimmed(raw.guest_host.as_deref()).is_some_and(|host| bare_host(host) == name) {
        return Err(format!(
            "{NAME_VAR} is the guests' name ({GUEST_HOST_VAR}): the app is never served under it"
        ));
    }
    let port = match trimmed(raw.port.as_deref()) {
        None => DEFAULT_PORT,
        Some(text) => text
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| format!("{PORT_VAR} must be a port number"))?,
    };
    let (bind, proxy) = parse_front(raw)?;
    let directory = trimmed(raw.directory.as_deref()).unwrap_or(DEFAULT_DIRECTORY);
    let folder = directory_folder(directory)
        .ok_or_else(|| format!("{DIRECTORY_VAR} must be https (http only on loopback)"))?;
    let token = match trimmed(raw.token.as_deref()) {
        Some(text) if !is_visible_ascii(text) => {
            return Err(format!("{TOKEN_VAR} holds a character no token has"));
        }
        token => token.map(Secret::new),
    };
    let contact = match trimmed(raw.contact.as_deref()) {
        Some(text) if !is_email(text) => {
            return Err(format!("{CONTACT_VAR} must be one e-mail address"));
        }
        contact => contact.map(Secret::new),
    };
    let base = base_dir(raw.dir.clone(), db_url)
        .ok_or_else(|| format!("{DIR_VAR} is needed: the database is not a file"))?;
    Ok(HttpsConfig {
        port,
        bind,
        proxy,
        dir: base.join(folder).join(&name),
        token,
        contact,
        directory: directory.to_string(),
        name,
    })
}

/// What sits in front of the port (#1078): the bind address and whether a
/// PROXY protocol header comes first.
fn parse_front(raw: &RawEnv) -> Result<(Option<IpAddr>, ProxyProtocol), String> {
    let bind = match trimmed(raw.bind.as_deref()) {
        None => None,
        Some(text) => Some(
            text.parse::<IpAddr>()
                .map_err(|_| format!("{BIND_VAR} must be one IP address"))?,
        ),
    };
    let proxy = match trimmed(raw.proxy.as_deref()) {
        None => ProxyProtocol::Off,
        Some(text) if text.eq_ignore_ascii_case("v2") => ProxyProtocol::V2,
        Some(_) => return Err(format!("{PROXY_VAR} must be v2 or unset")),
    };
    Ok((bind, proxy))
}

fn trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// A host name of two or more labels: letters, digits and inner hyphens; not an
/// address, not a wildcard.
fn is_public_name(name: &str) -> bool {
    name.len() <= 253
        && name.contains('.')
        && name.parse::<IpAddr>().is_err()
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn is_visible_ascii(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// One plain address (it becomes a `mailto:` URL: no list, no parameters).
fn is_email(text: &str) -> bool {
    is_visible_ascii(text)
        && !text.contains([',', '?'])
        && text
            .split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && is_public_name(host))
}

/// Whether `text` is, as it stands, an absolute URL that instant-acme can use.
/// instant-acme PANICS on one it cannot use (contained to the certificate task,
/// #1011; a panic in a task it spawns would still end the whole server), and
/// `reqwest::Url` silently repairs what `http::Uri` refuses. So every URL that
/// reaches instant-acme is checked with its own type.
pub(crate) fn is_request_url(text: &str) -> bool {
    is_visible_ascii(text)
        && text.parse::<Uri>().is_ok_and(|uri| {
            matches!(uri.scheme_str(), Some("https" | "http"))
                && uri.host().is_some_and(|host| !host.is_empty())
        })
}

/// Whether `directory` is plain http on this machine (a test CA).
pub(crate) fn is_loopback_http(directory: &str) -> bool {
    reqwest::Url::parse(directory).is_ok_and(|url| {
        url.scheme() == "http"
            && url
                .host_str()
                .and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback())
    })
}

/// The sub-folder of a CA directory (its host, and port when it has one): a
/// staging account or certificate is never taken for a production one.
/// `None` = a URL that must not be used (plain http off this machine).
fn directory_folder(directory: &str) -> Option<String> {
    if !is_request_url(directory) {
        return None;
    }
    let url = reqwest::Url::parse(directory).ok()?;
    if url.scheme() != "https" && !is_loopback_http(directory) {
        return None;
    }
    let host = url.host_str()?.replace(
        |c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'),
        "_",
    );
    Some(match url.port() {
        Some(port) => format!("{host}_{port}"),
        None => host,
    })
}

fn base_dir(explicit: Option<OsString>, db_url: &str) -> Option<PathBuf> {
    if let Some(dir) = explicit.filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let db_file = crate::state::stream_assets::sqlite_file_path(db_url)?;
    Some(db_file.parent()?.join(DEFAULT_DIR_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "sqlite:///opt/site/presenter.db";
    const TOKEN: &str = "tttttttttttttttttttttttt";

    fn raw(name: &str) -> RawEnv {
        RawEnv {
            name: Some(name.into()),
            ..RawEnv::default()
        }
    }

    fn reason(raw: &RawEnv) -> String {
        parse(raw, DB).expect("enabled").expect_err("refused")
    }

    #[test]
    fn without_a_name_https_is_off_whatever_else_is_set() {
        let mut env = raw("  ");
        env.token = Some(TOKEN.into());
        env.port = Some("not a port".into());
        assert_eq!(parse(&env, DB), None);
        env.name = None;
        assert_eq!(parse(&env, DB), None);
    }

    #[test]
    fn a_name_alone_gets_the_defaults_next_to_the_database() {
        let config = parse(&raw(" App.Example.ORG "), DB)
            .expect("on")
            .expect("ok");
        assert_eq!(config.name, "app.example.org");
        assert_eq!(config.port, 443);
        assert_eq!((config.bind, config.proxy), (None, ProxyProtocol::Off));
        assert_eq!(config.directory, DEFAULT_DIRECTORY);
        assert_eq!(
            config.dir,
            PathBuf::from("/opt/site/tls/acme-v02.api.letsencrypt.org/app.example.org")
        );
        assert_eq!((config.token, config.contact), (None, None));
    }

    #[test]
    fn every_ca_directory_has_its_own_folder() {
        let mut env = raw("app.example.org");
        env.dir = Some("/data/x".into());
        let dir = |env: &RawEnv| parse(env, "sqlite::memory:").expect("on").expect("ok").dir;
        env.directory = Some("https://acme-staging-v02.api.letsencrypt.org/directory".into());
        assert_eq!(
            dir(&env),
            PathBuf::from("/data/x/acme-staging-v02.api.letsencrypt.org/app.example.org")
        );
        env.directory = Some("http://127.0.0.1:14000/dir".into());
        assert_eq!(
            dir(&env),
            PathBuf::from("/data/x/127.0.0.1_14000/app.example.org")
        );
        env.directory = Some("http://[::1]:14000/dir".into());
        assert_eq!(
            dir(&env),
            PathBuf::from("/data/x/___1__14000/app.example.org")
        );
    }

    #[test]
    fn a_value_that_cannot_be_used_is_refused_without_quoting_it() {
        for name in [
            "localhost",
            "10.0.0.5",
            "*.example.org",
            "a..example.org",
            "-a.example.org",
            "app.example.org:443",
            "app.example.org.",
            "app example.org",
        ] {
            assert_eq!(
                reason(&raw(name)),
                "PRESENTER_TLS_NAME must be one full host name",
                "{name}"
            );
        }
        let with = |change: fn(&mut RawEnv)| {
            let mut env = raw("app.example.org");
            change(&mut env);
            reason(&env)
        };
        assert!(with(|env| env.port = Some("0".into())).starts_with(PORT_VAR));
        assert!(with(|env| env.port = Some("70000".into())).starts_with(PORT_VAR));
        for directory in ["http://ca.example.org/dir", "ftp://127.0.0.1/", "nonsense"] {
            let mut env = raw("app.example.org");
            env.directory = Some(directory.into());
            assert!(reason(&env).starts_with(DIRECTORY_VAR), "{directory}");
        }
        let token = with(|env| env.token = Some("tttt tttt\nEVIL=1".into()));
        assert!(token.starts_with(TOKEN_VAR), "{token}");
        assert!(!token.contains("tttt"), "{token}");
        for contact in ["nobody", "@example.org", "a@example.org,b@example.org"] {
            let mut env = raw("app.example.org");
            env.contact = Some(contact.into());
            let reason = reason(&env);
            assert!(reason.starts_with(CONTACT_VAR), "{reason}");
            assert!(!reason.contains(contact), "{reason}");
        }
        assert!(parse(&raw("app.example.org"), "sqlite::memory:")
            .expect("on")
            .expect_err("no folder")
            .starts_with(DIR_VAR));
    }

    #[test]
    fn the_bind_address_and_the_proxy_protocol_are_read() {
        let mut env = raw("app.example.org");
        env.port = Some("4443".into());
        env.bind = Some(" 127.0.0.1 ".into());
        env.proxy = Some("V2".into());
        let config = parse(&env, DB).expect("on").expect("ok");
        assert_eq!(config.port, 4443);
        assert_eq!(config.bind, Some(IpAddr::from([127, 0, 0, 1])));
        assert_eq!(config.proxy, ProxyProtocol::V2);
        env.bind = Some("::1".into());
        env.proxy = Some("  ".into());
        let config = parse(&env, DB).expect("on").expect("ok");
        assert_eq!(config.bind, Some("::1".parse::<IpAddr>().expect("ip")));
        assert_eq!(config.proxy, ProxyProtocol::Off, "blank = unset");
        for bind in ["localhost", "127.0.0.1:4443", "0.0.0.0/0"] {
            let mut env = raw("app.example.org");
            env.bind = Some(bind.into());
            assert_eq!(reason(&env), "PRESENTER_TLS_BIND must be one IP address");
        }
        for proxy in ["v1", "on", "1", "true"] {
            let mut env = raw("app.example.org");
            env.proxy = Some(proxy.into());
            assert_eq!(
                reason(&env),
                "PRESENTER_TLS_PROXY_PROTOCOL must be v2 or unset"
            );
        }
    }

    #[test]
    fn the_guests_name_never_gets_the_app() {
        let mut env = raw("Listen.example.org");
        env.guest_host = Some("Listen.Example.org:443".into());
        assert!(reason(&env).contains(GUEST_HOST_VAR));
        env.guest_host = Some("other.example.org".into());
        assert!(parse(&env, DB).expect("on").is_ok());
    }

    #[test]
    fn debug_shows_neither_the_token_nor_the_contact() {
        let mut env = raw("app.example.org");
        env.token = Some(TOKEN.into());
        env.contact = Some("admin@example.org".into());
        let config = parse(&env, DB).expect("on").expect("ok");
        assert_eq!(
            config.token.as_ref().map(Secret::expose),
            Some(TOKEN),
            "the value itself is kept"
        );
        let shown = format!("{config:?}");
        assert!(!shown.contains(TOKEN), "{shown}");
        assert!(!shown.contains("admin@"), "{shown}");
        assert!(shown.contains("<set>"), "{shown}");
    }

    #[test]
    fn a_directory_the_acme_library_cannot_take_is_refused_not_repaired() {
        // `reqwest::Url` repairs each of these; instant-acme gets the raw text
        // and panics on it.
        for directory in [
            "https:ca.example.org/directory",
            "https:/ca.example.org/directory",
            "https:///ca.example.org/directory",
            "https://ca.example.org/a directory",
            "https://ca.example.org/\u{e9}directory",
            "https:\\\\ca.example.org\\directory",
            "http:127.0.0.1:14000/directory",
        ] {
            let mut env = raw("app.example.org");
            env.directory = Some(directory.into());
            let parsed = parse(&env, DB).expect("enabled");
            let reason = parsed.expect_err(directory);
            assert!(reason.starts_with(DIRECTORY_VAR), "{reason}");
        }
    }

    #[test]
    fn each_name_has_its_own_files_and_waits() {
        let dir = |name: &str| parse(&raw(name), DB).expect("on").expect("ok").dir;
        assert_ne!(dir("app.example.org"), dir("new.example.org"));
        assert_eq!(dir("app.example.org"), dir("APP.example.org"));
        assert!(dir("new.example.org").ends_with("new.example.org"));
    }
}
