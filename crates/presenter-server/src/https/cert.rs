//! One name's certificate (#1011). `wstack_https::keep` gets and renews it and
//! gives it to whoever asks; [`CertSlot`] gives it only to a client that asks
//! for our name, and tells the listener once there is one.

use std::fmt;
use std::sync::Arc;

use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio::sync::watch;

/// The served certificate, given ONLY to a client that asks for `name`: another
/// name, or none at all, fails the handshake.
pub(super) struct CertSlot {
    name: String,
    kept: Arc<dyn ResolvesServerCert>,
    /// Whether there is a certificate.
    there: watch::Receiver<bool>,
}

impl CertSlot {
    pub(super) fn new(
        name: &str,
        kept: Arc<dyn ResolvesServerCert>,
        there: watch::Receiver<bool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            name: name.to_string(),
            kept,
            there,
        })
    }

    /// Wait until there is something to serve.
    pub(super) async fn ready(&self) {
        let mut there = self.there.clone();
        if there.wait_for(|there| *there).await.is_err() {
            // Nobody keeps a certificate any more, so there never will be one.
            std::future::pending::<()>().await;
        }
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
        self.kept.resolve(hello)
    }
}
