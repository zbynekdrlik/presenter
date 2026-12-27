//! The settings of the local HTTPS listener (#1011).
//! Without [`NAME_VAR`] nothing here runs. A setting that cannot be used turns
//! HTTPS off with a reason (logged, on `/healthz`); it never stops the server.

use std::net::IpAddr;
use std::path::PathBuf;

use wstack_https::Token;

use super::proxy::ProxyProtocol;
use crate::config::{Shared, GUEST_HOST_VAR};
use presenter_kit::Env;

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

impl HttpsConfig {
    /// `None` = off; `Err` = on, but a value cannot be used (never quoted).
    pub(crate) fn read(env: &Env, shared: &Shared) -> Option<Result<Self, String>> {
        let name = env.text(NAME_VAR)?.to_ascii_lowercase();
        Some(Self::read_enabled(name, env, shared))
    }

    fn read_enabled(name: String, env: &Env, shared: &Shared) -> Result<Self, String> {
        if !wstack_https::is_public(&name) {
            return Err(format!("{NAME_VAR} must be one full host name"));
        }
        if shared.guest_host.as_ref() == Some(&name) {
            return Err(format!(
                "{NAME_VAR} is the guests' name ({GUEST_HOST_VAR}): the app is never served under it"
            ));
        }
        let port = match env.text(PORT_VAR) {
            None => DEFAULT_PORT,
            Some(text) => text
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| format!("{PORT_VAR} must be a port number"))?,
        };
        let (bind, proxy) = read_front(env)?;
        // The reason never quotes the value.
        let token = env
            .text(TOKEN_VAR)
            .map(|token| Token::parse(&token))
            .transpose()
            .map_err(|why| format!("{TOKEN_VAR}: {why}"))?;
        let base = env
            .path(DIR_VAR)
            .or_else(|| dir_next_to(&shared.database_url))
            .ok_or_else(|| format!("{DIR_VAR} is needed: the database is not a file"))?;
        Ok(Self {
            port,
            bind,
            proxy,
            dir: base.join(&name),
            old_certificate: base.join(OLD_FOLDER).join(&name).join("certificate.pem"),
            token,
            name,
        })
    }
}

/// What sits in front of the port (#1078): the bind address and whether a
/// PROXY protocol header comes first.
fn read_front(env: &Env) -> Result<(Option<IpAddr>, ProxyProtocol), String> {
    let bind = match env.text(BIND_VAR) {
        None => None,
        Some(text) => Some(
            text.parse::<IpAddr>()
                .map_err(|_| format!("{BIND_VAR} must be one IP address"))?,
        ),
    };
    let proxy = match env.text(PROXY_VAR) {
        None => ProxyProtocol::Off,
        Some(text) if text.eq_ignore_ascii_case("v2") => ProxyProtocol::V2,
        Some(_) => return Err(format!("{PROXY_VAR} must be v2 or unset")),
    };
    Ok((bind, proxy))
}

fn dir_next_to(db_url: &str) -> Option<PathBuf> {
    let db_file = crate::state::stream_assets::sqlite_file_path(db_url)?;
    Some(db_file.parent()?.join(DEFAULT_DIR_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: (&str, &str) = ("PRESENTER_DB_URL", "sqlite:///opt/site/presenter.db");
    const NAME: (&str, &str) = (NAME_VAR, "app.example.org");
    const TOKEN: &str = "tttttttttttttttttttttttt";

    /// A variable given twice has its later value.
    fn read(variables: &[(&str, &str)]) -> Option<Result<HttpsConfig, String>> {
        let env = Env::of(&[&[DB][..], variables].concat());
        HttpsConfig::read(&env, &Shared::read(&env))
    }

    fn usable(variables: &[(&str, &str)]) -> HttpsConfig {
        read(variables).expect("on").expect("ok")
    }

    fn reason(variables: &[(&str, &str)]) -> String {
        read(variables).expect("enabled").expect_err("refused")
    }

    #[test]
    fn without_a_name_https_is_off_whatever_else_is_set() {
        let token = (TOKEN_VAR, TOKEN);
        let port = (PORT_VAR, "not a port");
        assert_eq!(read(&[(NAME_VAR, "  "), token, port]), None);
        assert_eq!(read(&[token, port]), None);
    }

    #[test]
    fn a_name_alone_gets_the_defaults_next_to_the_database() {
        let config = usable(&[(NAME_VAR, " App.Example.ORG ")]);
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
                reason(&[(NAME_VAR, name)]),
                "PRESENTER_TLS_NAME must be one full host name",
                "{name}"
            );
        }
        for port in ["0", "70000"] {
            assert!(reason(&[NAME, (PORT_VAR, port)]).starts_with(PORT_VAR));
        }
        let token = reason(&[NAME, (TOKEN_VAR, "tttt tttt\nEVIL=1")]);
        assert!(token.starts_with(TOKEN_VAR), "{token}");
        assert!(!token.contains("tttt"), "{token}");
        let no_folder = reason(&[NAME, (DB.0, "sqlite::memory:")]);
        assert!(no_folder.starts_with(DIR_VAR), "{no_folder}");
    }

    #[test]
    fn the_bind_address_and_the_proxy_protocol_are_read() {
        let port = (PORT_VAR, "4443");
        let bind = (BIND_VAR, " 127.0.0.1 ");
        let config = usable(&[NAME, port, bind, (PROXY_VAR, "V2")]);
        assert_eq!(config.port, 4443);
        assert_eq!(config.bind, Some(IpAddr::from([127, 0, 0, 1])));
        assert_eq!(config.proxy, ProxyProtocol::V2);
        let config = usable(&[NAME, port, (BIND_VAR, "::1"), (PROXY_VAR, "  ")]);
        assert_eq!(config.bind, Some("::1".parse::<IpAddr>().expect("ip")));
        assert_eq!(config.proxy, ProxyProtocol::Off, "blank = unset");
        for bind in ["localhost", "127.0.0.1:4443", "0.0.0.0/0"] {
            assert_eq!(
                reason(&[NAME, (BIND_VAR, bind)]),
                "PRESENTER_TLS_BIND must be one IP address"
            );
        }
        for proxy in ["v1", "on", "1", "true"] {
            assert_eq!(
                reason(&[NAME, (PROXY_VAR, proxy)]),
                "PRESENTER_TLS_PROXY_PROTOCOL must be v2 or unset"
            );
        }
    }

    #[test]
    fn the_guests_name_never_gets_the_app() {
        let name = (NAME_VAR, "Listen.example.org");
        let same = (GUEST_HOST_VAR, "Listen.Example.org:443");
        assert!(reason(&[name, same]).contains(GUEST_HOST_VAR));
        let other = (GUEST_HOST_VAR, "other.example.org");
        assert_eq!(usable(&[name, other]).name, "listen.example.org");
    }

    #[test]
    fn debug_never_shows_the_token() {
        let config = usable(&[NAME, (TOKEN_VAR, TOKEN)]);
        assert_eq!(config.token.as_ref().map(Token::secret), Some(TOKEN));
        let shown = format!("{config:?}");
        assert!(!shown.contains(TOKEN), "{shown}");
    }

    #[test]
    fn each_name_has_its_own_files_and_waits() {
        let dir = |name: &str| usable(&[(NAME_VAR, name)]).dir;
        assert_ne!(dir("app.example.org"), dir("new.example.org"));
        assert_eq!(dir("app.example.org"), dir("APP.example.org"));
        assert!(dir("new.example.org").ends_with("new.example.org"));
    }
}
