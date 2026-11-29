//! Whether the preacher's old iPad trusts a chain (#1011). iOS 12.5 has ISRG
//! Root X1 but neither X2 (iOS 16) nor the newer Let's Encrypt roots, so a
//! production chain must verify up to X1. This checks the signatures against
//! the pinned root itself; a name in the chain proves nothing.

use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::ServerCertVerifier;
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::ring::default_provider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::RootCertStore;

use super::cert::{CertInfo, Certificate};
use super::config::is_loopback_http;

/// ISRG Root X1, valid until 2035. A test pins its SHA-256.
const ISRG_ROOT_X1: &str = include_str!("fixtures/isrg-root-x1.pem");
/// Its certificates are for trials and no device trusts them.
const STAGING_HOST: &str = "acme-staging-v02.api.letsencrypt.org";

/// The one root a chain must lead to. `Err` = that root cannot be used, and
/// then no chain is trusted.
#[derive(Clone)]
pub(super) struct Trust(Result<Arc<WebPkiServerVerifier>, String>);

impl Trust {
    /// The check for the certificates of this CA. Only a test CA on this
    /// machine and Let's Encrypt's staging CA go without one. There is no
    /// setting for it, and every CA keeps its files in a folder of its own, so
    /// no unchecked certificate can become a production one.
    pub(super) fn for_directory(directory: &str) -> Option<Self> {
        let staging = reqwest::Url::parse(directory).is_ok_and(|url| {
            url.scheme() == "https" && url.host_str() == Some(STAGING_HOST) && url.port().is_none()
        });
        (!staging && !is_loopback_http(directory)).then(|| Self::root(ISRG_ROOT_X1))
    }

    /// Trust only the root in `pem`.
    pub(super) fn root(pem: &str) -> Self {
        let verifier = || {
            let mut roots = RootCertStore::empty();
            let root = CertificateDer::from_pem_slice(pem.as_bytes()).map_err(|e| e.to_string())?;
            roots.add(root).map_err(|e| e.to_string())?;
            WebPkiServerVerifier::builder_with_provider(
                Arc::new(roots),
                Arc::new(default_provider()),
            )
            .build()
            .map_err(|e| e.to_string())
        };
        Self(verifier().map_err(|why| format!("the pinned root cannot be used: {why}")))
    }

    /// Whether `certificate` verifies for `name` up to the root at `now` (Unix
    /// seconds; moved into the leaf's lifetime, which is checked elsewhere).
    pub(super) fn verify(
        &self,
        certificate: &Certificate,
        name: &str,
        now: i64,
    ) -> Result<(), String> {
        self.verify_chain(certificate.chain(), &certificate.info, name, now)
    }

    fn verify_chain(
        &self,
        chain: &[CertificateDer<'_>],
        info: &CertInfo,
        name: &str,
        now: i64,
    ) -> Result<(), String> {
        let verifier = self.0.as_ref().map_err(Clone::clone)?;
        let Some((leaf, rest)) = chain.split_first() else {
            return Err("there is no certificate".to_string());
        };
        let name = ServerName::try_from(name).map_err(|e| e.to_string())?;
        let at = now.min(info.not_after - 1).max(info.not_before);
        let at = Duration::from_secs(u64::try_from(at).unwrap_or(0));
        verifier
            .verify_server_cert(leaf, rest, &name, &[], UnixTime::since_unix_epoch(at))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::super::cert::cert_info;
    use super::super::config::DEFAULT_DIRECTORY;
    use super::super::test_support::{now, TestCa, DAY, NAME};
    use super::*;
    use sha2::{Digest, Sha256};

    /// Let's Encrypt's own public test sites and published certificates
    /// (29.11.2026). `AT` is a moment when all of them are valid.
    const AT: i64 = 1_796_000_000;
    const DEFAULT_CHAIN: &str = include_str!("fixtures/le-ecdsa-default.pem");
    const RSA_CHAIN: &str = include_str!("fixtures/le-rsa-default.pem");
    const TO_X2: &str = include_str!("fixtures/le-ecdsa-to-x2.pem");
    const TO_YE: &str = include_str!("fixtures/le-ecdsa-to-ye.pem");

    fn verify(chain: &str, site: &str) -> Result<(), String> {
        let name = format!("valid.{site}.test-certs.letsencrypt.org");
        let chain: Vec<_> = CertificateDer::pem_slice_iter(chain.as_bytes())
            .collect::<Result<_, _>>()
            .expect("fixture");
        let info = cert_info(&chain, &name).expect("info");
        let trust = Trust::for_directory(DEFAULT_DIRECTORY).expect("production is checked");
        trust.verify_chain(&chain, &info, &name, AT)
    }

    #[test]
    fn the_pinned_root_is_isrg_root_x1() {
        let root = CertificateDer::from_pem_slice(ISRG_ROOT_X1.as_bytes()).expect("root");
        let sha256: String = Sha256::digest(&root)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            sha256,
            "96bcec06264976f37460779acf28c5a7cfe8a3c0aae11a8ffcee05c0bddf08c6"
        );
    }

    #[test]
    fn lets_encrypts_default_chains_lead_to_x1_and_its_shorter_ones_do_not() {
        assert_eq!(verify(DEFAULT_CHAIN, "ye"), Ok(()));
        assert_eq!(verify(RSA_CHAIN, "x1"), Ok(()));
        for (chain, site) in [(TO_X2, "x2"), (TO_YE, "ye")] {
            let error = verify(chain, site).expect_err("no way to X1");
            assert!(error.contains("UnknownIssuer"), "{error}");
        }
    }

    #[test]
    fn a_root_of_the_same_name_is_not_the_root() {
        let (ours, same_name) = (TestCa::new(), TestCa::new());
        let pem = ours.leaf(&[NAME], now() - DAY, now() + DAY);
        let certificate = Certificate::parse(pem, NAME).expect("leaf");
        let check = |ca: &TestCa| Trust::root(&ca.pem).verify(&certificate, NAME, now());
        assert_eq!(check(&ours), Ok(()));
        assert!(check(&same_name).is_err(), "same name, another key");
        assert!(Trust::root(&ours.pem)
            .verify(&certificate, "other.example.org", now())
            .is_err());
    }

    #[test]
    fn only_staging_and_a_ca_on_this_machine_go_without_the_check() {
        let checked = |directory| Trust::for_directory(directory).is_some();
        assert!(!checked(
            "https://acme-staging-v02.api.letsencrypt.org/directory"
        ));
        assert!(!checked("http://127.0.0.1:14000/dir"));
        for directory in [
            DEFAULT_DIRECTORY,
            "https://ca.example.org/directory",
            "https://acme-staging-v02.api.letsencrypt.org.evil.example/directory",
            "https://acme-staging-v02.api.letsencrypt.org:444/directory",
            "https://127.0.0.1/directory",
            "http://ca.example.org/directory",
            "nonsense",
        ] {
            assert!(checked(directory), "{directory}");
        }
    }

    #[test]
    fn without_a_usable_root_nothing_is_trusted() {
        let pem = TestCa::new().leaf(&[NAME], now() - DAY, now() + DAY);
        let certificate = Certificate::parse(pem, NAME).expect("leaf");
        let error = Trust::root("broken").verify(&certificate, NAME, now());
        let error = error.expect_err("no root");
        assert!(error.starts_with("the pinned root cannot"), "{error}");
    }
}
