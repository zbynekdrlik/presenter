//! The settings of the local HTTPS listener (#1011), all from the environment.
//! Without [`NAME_VAR`] nothing here runs. A setting that cannot be used turns
//! HTTPS off with a reason (logged, on `/healthz`); it never stops the server.

use std::ffi::OsString;
use std::net::IpAddr;
use std::path::PathBuf;

use wstack_https::Token;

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

pub(crate) const DEFAULT_PORT: u16 = 443;
/// The folder of the files up to 1.1: the CA's host, then the name (#1138).
const OLD_FOLDER: &str = "acme-v02.api.letsencrypt.org";
/// The data folder's name next to the sqlite file.
const DEFAULT_DIR_NAME: &str = "tls";

/// A usable configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HttpsConfig {
    /// The one public name 443 answers (lower case).
    pub(crate) name: String,
    pub(crate) port: u16,
    /// `None` = the main port's address.
    pub(crate) bind: Option<IpAddr>,
    pub(crate) proxy: ProxyProtocol,
    /// The folder of this name's files: a new name neither waits for the old
    /// name's certificate nor touches its files.
    pub(crate) dir: PathBuf,
    /// Where presenter 1.1 kept this name's certificate (#1138).
    pub(crate) old_certificate: PathBuf,
    pub(crate) token: Option<Token>,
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
    if !wstack_https::is_public(&name) {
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
    // The reason never quotes the value.
    let token = trimmed(raw.token.as_deref())
        .map(Token::parse)
        .transpose()
        .map_err(|why| format!("{TOKEN_VAR}: {why}"))?;
    let base = base_dir(raw.dir.clone(), db_url)
        .ok_or_else(|| format!("{DIR_VAR} is needed: the database is not a file"))?;
    Ok(HttpsConfig {
        port,
        bind,
        proxy,
        dir: base.join(&name),
        old_certificate: base.join(OLD_FOLDER).join(&name).join("certificate.pem"),
        token,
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
        assert_eq!(config.dir, PathBuf::from("/opt/site/tls/app.example.org"));
        assert_eq!(config.token, None);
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
        let token = with(|env| env.token = Some("tttt tttt\nEVIL=1".into()));
        assert!(token.starts_with(TOKEN_VAR), "{token}");
        assert!(!token.contains("tttt"), "{token}");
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
    fn debug_never_shows_the_token() {
        let mut env = raw("app.example.org");
        env.token = Some(TOKEN.into());
        let config = parse(&env, DB).expect("on").expect("ok");
        assert_eq!(config.token.as_ref().map(Token::secret), Some(TOKEN));
        let shown = format!("{config:?}");
        assert!(!shown.contains(TOKEN), "{shown}");
    }

    #[test]
    fn each_name_has_its_own_files_and_waits() {
        let dir = |name: &str| parse(&raw(name), DB).expect("on").expect("ok").dir;
        assert_ne!(dir("app.example.org"), dir("new.example.org"));
        assert_eq!(dir("app.example.org"), dir("APP.example.org"));
        assert!(dir("new.example.org").ends_with("new.example.org"));
    }
}
