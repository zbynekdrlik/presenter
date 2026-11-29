//! A certificate with its key (#1011): what it covers, until when, and how
//! rustls serves it. [`CertSlot`] is the one place the served certificate
//! lives: a renewed one is put there and the next handshake uses it, while
//! connections that are already open keep theirs.

use std::fmt;
use std::sync::Arc;

use instant_acme::CertificateIdentifier;
use rustls::crypto::ring::default_provider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::ServerConfig;
use tokio::sync::watch;
use x509_parser::extensions::GeneralName;

/// A checked certificate: its key matches and it covers the name.
#[derive(Clone)]
pub(super) struct Certificate {
    pem: String,
    key: Arc<CertifiedKey>,
    pub(super) info: CertInfo,
}

/// What `/healthz` and the renewal need to know of a certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CertInfo {
    /// Unix seconds.
    pub(super) not_before: i64,
    /// Unix seconds.
    pub(super) not_after: i64,
    /// The issuer of the LAST certificate sent: the root a client must trust.
    pub(super) root: String,
}

impl CertInfo {
    pub(super) fn lifetime(&self) -> i64 {
        self.not_after - self.not_before
    }

    /// When it is due without the CA's suggestion: a third is left.
    pub(super) fn backstop(&self) -> i64 {
        self.not_after - self.lifetime() / 3
    }

    /// From when an unrenewed certificate needs a person: an eighteenth of its
    /// lifetime after it was due (5 days of 90, 2.5 of 45). It is due with a
    /// sixth left at the latest, so at least a ninth is left then.
    pub(super) fn warn_at(&self, due: Option<i64>) -> i64 {
        due.unwrap_or_else(|| self.backstop()) + self.lifetime() / 18
    }
}

impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Certificate")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl Certificate {
    /// Check `pem` (the private key and the chain, the leaf first, in one text)
    /// for `name`. No error quotes the text.
    pub(super) fn parse(pem: String, name: &str) -> Result<Self, String> {
        let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(pem.as_bytes())
            .collect::<Result<_, _>>()
            .map_err(|_| "the chain does not parse".to_string())?;
        let info = cert_info(&chain, name)?;
        let key = PrivateKeyDer::from_pem_slice(pem.as_bytes())
            .map_err(|_| "there is no readable private key".to_string())?;
        let key = CertifiedKey::from_der(chain, key, &default_provider())
            .map_err(|err| format!("the key and the certificate do not go together: {err}"))?;
        Ok(Self {
            pem,
            key: Arc::new(key),
            info,
        })
    }

    /// The key and the chain, as stored.
    pub(super) fn pem(&self) -> &str {
        &self.pem
    }

    /// The certificates, the leaf first.
    pub(super) fn chain(&self) -> &[CertificateDer<'static>] {
        &self.key.cert
    }

    /// Its id for the CA's renewal information (RFC 9773); `None` without an
    /// authority key id.
    pub(super) fn ari_id(&self) -> Option<CertificateIdentifier<'static>> {
        CertificateIdentifier::try_from(self.key.cert.first()?)
            .ok()
            .map(CertificateIdentifier::into_owned)
    }
}

pub(super) fn cert_info(chain: &[CertificateDer<'_>], name: &str) -> Result<CertInfo, String> {
    let (Some(leaf), Some(last)) = (chain.first(), chain.last()) else {
        return Err("there is no certificate".to_string());
    };
    let parse = |der| {
        x509_parser::parse_x509_certificate(der)
            .map(|(_, certificate)| certificate)
            .map_err(|_| "a certificate does not parse".to_string())
    };
    let (leaf, last) = (parse(leaf)?, parse(last)?);
    let covers = leaf
        .subject_alternative_name()
        .ok()
        .flatten()
        .is_some_and(|names| {
            names.value.general_names.iter().any(
                |san| matches!(san, GeneralName::DNSName(dns) if dns.eq_ignore_ascii_case(name)),
            )
        });
    if !covers {
        return Err(format!("the certificate does not cover {name}"));
    }
    let root = last
        .issuer()
        .iter_common_name()
        .find_map(|name| name.as_str().ok())
        .unwrap_or("unknown");
    Ok(CertInfo {
        not_before: leaf.validity().not_before.timestamp(),
        not_after: leaf.validity().not_after.timestamp(),
        root: root.to_string(),
    })
}

/// The served certificate, given ONLY to a client that asks for `name`: another
/// name, or none at all, fails the handshake.
pub(super) struct CertSlot {
    name: String,
    current: watch::Sender<Option<Arc<CertifiedKey>>>,
}

impl CertSlot {
    pub(super) fn new(name: &str) -> Arc<Self> {
        Arc::new(Self {
            name: name.to_string(),
            current: watch::Sender::new(None),
        })
    }

    /// Serve `certificate` from the next handshake on.
    pub(super) fn set(&self, certificate: &Certificate) {
        self.current
            .send_replace(Some(Arc::clone(&certificate.key)));
    }

    /// Wait until there is something to serve.
    pub(super) async fn ready(&self) {
        let mut current = self.current.subscribe();
        // `Err` = the sender is gone; `self` owns it, so it cannot be.
        let _ = current.wait_for(Option::is_some).await;
    }
}

impl fmt::Debug for CertSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CertSlot")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl ResolvesServerCert for CertSlot {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        hello
            .server_name()
            .filter(|sni| sni.eq_ignore_ascii_case(&self.name))?;
        self.current.borrow().clone()
    }
}

/// TLS 1.2 + 1.3 with rustls's default suites (ECDHE with AES-GCM or ChaCha20,
/// which iOS 12 speaks). ALPN offers only HTTP/1.1: our WebSocket routes are
/// GET upgrades, which HTTP/2 does not have. A client may skip ALPN, so `guard`
/// refuses HTTP/2 too.
pub(super) fn server_config(slot: Arc<CertSlot>) -> Result<Arc<ServerConfig>, rustls::Error> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(slot);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{now, TestCa, DAY, NAME};
    use super::*;

    #[test]
    fn a_certificate_tells_its_end_its_name_and_the_root_to_trust() {
        let ca = TestCa::new();
        let (start, end) = (now() - DAY, now() + 90 * DAY);
        let pem = ca.leaf(&["other.example.org", NAME], start, end);
        let parsed = Certificate::parse(pem.clone(), "APP.example.org").expect("parses");
        assert_eq!(
            parsed.info,
            CertInfo {
                not_before: start,
                not_after: end,
                root: "presenter test CA".into()
            }
        );
        assert_eq!(parsed.pem(), pem);
        for other in ["example.org", "x.app.example.org"] {
            let error = Certificate::parse(pem.clone(), other).expect_err("name");
            assert_eq!(error, format!("the certificate does not cover {other}"));
        }
    }

    #[test]
    fn a_broken_or_foreign_pair_is_refused_and_never_quoted() {
        let ca = TestCa::new();
        let pem = ca.leaf(&[NAME], now() - DAY, now() + DAY);
        let other = ca.leaf(&[NAME], now() - DAY, now() + DAY);
        let split = |text: &str| {
            let at = text.find("-----BEGIN CERTIFICATE").expect("chain");
            (text[..at].to_string(), text[at..].to_string())
        };
        let (key, chain) = split(&pem);
        let (_, foreign_chain) = split(&other);
        let cases = [
            (String::new(), "there is no certificate"),
            (key.clone(), "there is no certificate"),
            (chain.clone(), "there is no readable private key"),
            (
                format!("{key}{foreign_chain}"),
                "the key and the certificate do not go together",
            ),
            (
                format!("{key}-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n"),
                "a certificate does not parse",
            ),
        ];
        for (text, expected) in cases {
            let error = Certificate::parse(text, NAME).expect_err(expected);
            assert!(error.starts_with(expected), "{error}");
        }
        let shown = format!("{:?}", Certificate::parse(pem, NAME).expect("good"));
        assert!(shown.starts_with("Certificate { info: CertInfo"), "{shown}");
        assert!(!shown.contains("PRIVATE KEY"), "{shown}");
    }

    #[tokio::test]
    async fn the_slot_is_ready_once_it_has_a_certificate() {
        let slot = CertSlot::new(NAME);
        let early = tokio::time::timeout(std::time::Duration::from_millis(20), slot.ready()).await;
        assert!(early.is_err(), "nothing to serve yet");
        let pem = TestCa::new().leaf(&[NAME], now() - DAY, now() + DAY);
        slot.set(&Certificate::parse(pem, NAME).expect("good"));
        let ready = tokio::time::timeout(std::time::Duration::from_secs(5), slot.ready()).await;
        assert!(ready.is_ok());
    }
}
