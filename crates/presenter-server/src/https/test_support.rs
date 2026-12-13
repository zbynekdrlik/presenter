//! Test doubles of the external services (#1011): a certificate authority that
//! signs real certificates, a TLS client that trusts only it, and (in the
//! sub-modules) public DNS, the Cloudflare API and an ACME server. Everything
//! is on loopback; no test reaches the real services.

pub(super) mod fake_ca;
pub(super) mod fake_cloudflare;
pub(super) mod fake_dns;

use std::net::SocketAddr;
use std::sync::Arc;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

pub(super) const NAME: &str = "app.example.org";
pub(super) const DAY: i64 = 24 * 60 * 60;

pub(super) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn at(unix: i64) -> time::OffsetDateTime {
    time::OffsetDateTime::from_unix_timestamp(unix).expect("a time")
}

/// Serve `app` on a free loopback port.
async fn serve(app: axum::Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await });
    addr
}

pub(super) struct TestCa {
    pub(super) pem: String,
    issuer: Issuer<'static, KeyPair>,
}

impl TestCa {
    pub(super) fn new() -> Self {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(DnType::CommonName, "presenter test CA");
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let key = KeyPair::generate().expect("CA key");
        let pem = params.self_signed(&key).expect("CA").pem();
        Self {
            pem,
            issuer: Issuer::new(params, key),
        }
    }

    /// The key and the certificate of a leaf for `names`, as the store keeps
    /// them. The times are Unix seconds.
    pub(super) fn leaf(&self, names: &[&str], not_before: i64, not_after: i64) -> String {
        let names: Vec<String> = names.iter().map(ToString::to_string).collect();
        let mut params = CertificateParams::new(names).expect("names");
        (params.not_before, params.not_after) = (at(not_before), at(not_after));
        params.use_authority_key_identifier_extension = true;
        let key = KeyPair::generate().expect("leaf key");
        let leaf = params.signed_by(&key, &self.issuer).expect("leaf");
        format!("{}{}", key.serialize_pem(), leaf.pem())
    }

    /// Sign a CSR for exactly `name`, as a CA would.
    fn sign_csr(&self, der: &[u8], name: &str, from: i64, to: i64) -> Result<String, String> {
        let mut csr = rcgen::CertificateSigningRequestParams::from_der(&der.into())
            .map_err(|err| format!("bad CSR: {err}"))?;
        let names: Vec<_> = csr
            .params
            .subject_alt_names
            .iter()
            .map(|san| match san {
                rcgen::SanType::DnsName(dns) => dns.as_str().to_string(),
                other => format!("{other:?}"),
            })
            .collect();
        if names != [name] {
            return Err(format!("the CSR asks for {names:?}"));
        }
        (csr.params.not_before, csr.params.not_after) = (at(from), at(to));
        csr.params.use_authority_key_identifier_extension = true;
        csr.signed_by(&self.issuer)
            .map(|leaf| format!("{}{}", leaf.pem(), self.pem))
            .map_err(|err| err.to_string())
    }
}

/// How a test client connects.
pub(super) struct TlsClient {
    roots: rustls::RootCertStore,
    pub(super) provider: CryptoProvider,
    pub(super) versions: Vec<&'static rustls::SupportedProtocolVersion>,
    pub(super) sni: bool,
    pub(super) alpn: Vec<Vec<u8>>,
}

impl TlsClient {
    /// A client that trusts only the CA `ca_pem`.
    pub(super) fn trusting(ca_pem: &str) -> Self {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(ca_pem.as_bytes()).expect("CA"))
            .expect("root");
        Self {
            roots,
            provider: rustls::crypto::ring::default_provider(),
            versions: rustls::ALL_VERSIONS.to_vec(),
            sni: true,
            alpn: Vec::new(),
        }
    }

    /// A handshake with `addr` for `name`: certificate and name are checked.
    pub(super) async fn connect(
        &self,
        addr: SocketAddr,
        name: &str,
    ) -> Result<TlsStream<TcpStream>, String> {
        self.connect_after(addr, name, &[]).await
    }

    /// The same, with `first` sent before the handshake (a PROXY header, #1078).
    pub(super) async fn connect_after(
        &self,
        addr: SocketAddr,
        name: &str,
        first: &[u8],
    ) -> Result<TlsStream<TcpStream>, String> {
        let mut config =
            rustls::ClientConfig::builder_with_provider(Arc::new(self.provider.clone()))
                .with_protocol_versions(&self.versions)
                .expect("versions")
                .with_root_certificates(self.roots.clone())
                .with_no_client_auth();
        config.enable_sni = self.sni;
        config.alpn_protocols = self.alpn.clone();
        let mut tcp = TcpStream::connect(addr)
            .await
            .map_err(|err| err.to_string())?;
        tokio::io::AsyncWriteExt::write_all(&mut tcp, first)
            .await
            .map_err(|err| err.to_string())?;
        let server = ServerName::try_from(name.to_string()).expect("name");
        tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(server, tcp)
            .await
            .map_err(|err| err.to_string())
    }
}

/// The end of validity of the certificate the server showed.
pub(super) fn served_end(stream: &TlsStream<TcpStream>) -> i64 {
    let certificates = stream.get_ref().1.peer_certificates().expect("a chain");
    let (_, leaf) = x509_parser::parse_x509_certificate(&certificates[0]).expect("leaf");
    leaf.validity().not_after.timestamp()
}
