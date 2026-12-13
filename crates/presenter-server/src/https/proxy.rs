//! The client's address on the local HTTPS port (#1078). Behind dcontroller's
//! HAProxy (`mode tcp`, `send-proxy-v2`) every connection comes from the proxy
//! on loopback, and a loopback peer means "the tunnel" in this app (#793,
//! #1062). So with [`ProxyProtocol::V2`] the PROXY protocol v2 header is read
//! BEFORE the TLS handshake, it is REQUIRED (missing, garbled or late = the
//! connection is closed), and its source address becomes the connection's
//! `ConnectInfo<SocketAddr>`: the request log, the tablet taps and every other
//! peer reader see the LAN client. Off = the socket peer, as before.
//!
//! [`PeerAcceptor`] sits in front of axum-server's TLS acceptor and is the one
//! place that sets `ConnectInfo` and logs a refused connection, in both modes,
//! so a failed handshake names the real client too.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::ConnectInfo;
use axum::http::Request;
use axum_server::accept::Accept;
use ppp::v2::{Addresses, Command, Header, PROTOCOL_PREFIX};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::net::TcpStream;
use tower::Service;

use super::LOG_TARGET;
use crate::listen::should_log_event;

/// The fixed part of a v2 header: the 12-byte signature, version + command,
/// family + protocol, and the 2-byte length of the rest.
const FIXED: usize = 16;
/// HAProxy's `send-proxy-v2` sends the addresses (at most 216 bytes, UNIX)
/// and a few TLVs; anything much longer is not a header from our proxy.
const MAX_REST: usize = 1024;

/// Whether the HTTPS port expects a PROXY protocol header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProxyProtocol {
    Off,
    V2,
}

impl ProxyProtocol {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::V2 => "v2",
        }
    }
}

/// Read one v2 header from the start of `stream`, exactly (not a byte of the
/// TLS ClientHello after it). `Ok(None)` = a LOCAL command (the proxy's own
/// health check) or an address family without an IP: keep the socket peer.
pub(crate) async fn read_v2<R>(stream: &mut R) -> io::Result<Option<SocketAddr>>
where
    R: AsyncRead + Unpin,
{
    let mut bytes = vec![0u8; FIXED];
    stream.read_exact(&mut bytes).await.map_err(no_header)?;
    if bytes[..PROTOCOL_PREFIX.len()] != *PROTOCOL_PREFIX {
        return Err(invalid("no PROXY protocol v2 header".to_string()));
    }
    let rest = usize::from(u16::from_be_bytes([bytes[14], bytes[15]]));
    if rest > MAX_REST {
        return Err(invalid(format!("a PROXY header of {rest} bytes")));
    }
    bytes.resize(FIXED + rest, 0);
    stream
        .read_exact(&mut bytes[FIXED..])
        .await
        .map_err(no_header)?;
    let header = Header::try_from(bytes.as_slice())
        .map_err(|error| invalid(format!("a broken PROXY header: {error}")))?;
    if header.command == Command::Local {
        return Ok(None);
    }
    Ok(match header.addresses {
        Addresses::IPv4(ip) => Some(SocketAddr::from((ip.source_address, ip.source_port))),
        Addresses::IPv6(ip) => Some(SocketAddr::new(
            ip.source_address.to_canonical(),
            ip.source_port,
        )),
        // The spec: use the real connection's endpoints.
        Addresses::Unspecified | Addresses::Unix(_) => None,
    })
}

fn invalid(text: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

fn no_header(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => {
            invalid("the connection ended before a PROXY header".into())
        }
        _ => error,
    }
}

/// Sets the connection's peer, then hands it to `inner` (the TLS acceptor).
#[derive(Clone)]
pub(super) struct PeerAcceptor<A> {
    pub(super) inner: A,
    pub(super) proxy: ProxyProtocol,
    /// How long a connection may take to send its PROXY header.
    pub(super) header_timeout: Duration,
    pub(super) refused: Arc<AtomicU64>,
}

impl<A> PeerAcceptor<A> {
    /// The client's address, or the reason the connection is not served.
    async fn peer(&self, stream: &mut TcpStream, socket: SocketAddr) -> io::Result<SocketAddr> {
        if self.proxy == ProxyProtocol::Off {
            return Ok(socket);
        }
        match tokio::time::timeout(self.header_timeout, read_v2(stream)).await {
            Ok(Ok(client)) => Ok(client.unwrap_or(socket)),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no PROXY header in time",
            )),
        }
    }

    /// Log a connection that is not served (gated, #484) and pass the error on.
    fn refuse(&self, peer: Option<SocketAddr>, error: io::Error) -> io::Error {
        log_refused(&self.refused, peer.as_ref(), &error);
        error
    }
}

impl<A, S> Accept<TcpStream, S> for PeerAcceptor<A>
where
    A: Accept<TcpStream, S> + Clone + Send + Sync + 'static,
    A::Future: Send,
    S: Send + 'static,
{
    type Stream = A::Stream;
    type Service = WithPeer<A::Service>;
    type Future = Pin<Box<dyn Future<Output = io::Result<(A::Stream, Self::Service)>> + Send>>;

    fn accept(&self, mut stream: TcpStream, service: S) -> Self::Future {
        let this = self.clone();
        Box::pin(async move {
            let socket = stream
                .peer_addr()
                .map_err(|error| this.refuse(None, error))?;
            let peer = match this.peer(&mut stream, socket).await {
                Ok(peer) => peer,
                Err(error) => return Err(this.refuse(Some(socket), error)),
            };
            match this.inner.accept(stream, service).await {
                Ok((stream, inner)) => Ok((
                    stream,
                    WithPeer {
                        inner,
                        peer: ConnectInfo(peer),
                    },
                )),
                Err(error) => Err(this.refuse(Some(peer), error)),
            }
        })
    }
}

/// Gives every request of a connection its peer (what axum's
/// `into_make_service_with_connect_info` does with the socket peer).
#[derive(Clone)]
pub(super) struct WithPeer<S> {
    inner: S,
    peer: ConnectInfo<SocketAddr>,
}

impl<S, B> Service<Request<B>> for WithPeer<S>
where
    S: Service<Request<B>>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut request: Request<B>) -> Self::Future {
        request.extensions_mut().insert(self.peer);
        self.inner.call(request)
    }
}

/// A connection that was not served is the only trace an old device (or a
/// proxy without `send-proxy-v2`) leaves here. Any client can cause one, so
/// the log is gated (#484).
pub(super) fn log_refused(refused: &AtomicU64, peer: Option<&SocketAddr>, error: &io::Error) {
    let count = refused.fetch_add(1, Ordering::Relaxed) + 1;
    let peer = peer.map_or_else(|| "-".to_string(), |peer| peer.ip().to_string());
    if should_log_event(count) {
        tracing::warn!(target: LOG_TARGET, %peer, %error, count, "an HTTPS connection was not accepted");
    } else {
        tracing::debug!(target: LOG_TARGET, %peer, %error, count, "an HTTPS connection was not accepted");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppp::v2::{Builder, Protocol, Version};

    fn header(command: Command, addresses: Addresses) -> Vec<u8> {
        Builder::with_addresses(Version::Two | command, Protocol::Stream, addresses)
            .build()
            .expect("header")
    }

    async fn read(bytes: &[u8]) -> (io::Result<Option<SocketAddr>>, Vec<u8>) {
        let mut reader = bytes;
        let result = read_v2(&mut reader).await;
        (result, reader.to_vec())
    }

    #[tokio::test]
    async fn a_proxy_header_gives_the_clients_address_and_leaves_the_rest() {
        let client: SocketAddr = "192.0.2.10:51000".parse().expect("addr");
        let proxy: SocketAddr = "127.0.0.1:4443".parse().expect("addr");
        let mut bytes = header(Command::Proxy, (client, proxy).into());
        bytes.extend_from_slice(b"\x16\x03\x01 the ClientHello");
        let (result, rest) = read(&bytes).await;
        assert_eq!(result.expect("read"), Some(client));
        assert_eq!(rest, b"\x16\x03\x01 the ClientHello", "not a byte more");
    }

    #[tokio::test]
    async fn an_ipv4_mapped_ipv6_client_is_its_ipv4_address() {
        let client: SocketAddr = "[::ffff:192.0.2.10]:51000".parse().expect("addr");
        let proxy: SocketAddr = "[::1]:4443".parse().expect("addr");
        let bytes = header(Command::Proxy, (client, proxy).into());
        let (result, _) = read(&bytes).await;
        let expected: SocketAddr = "192.0.2.10:51000".parse().expect("addr");
        assert_eq!(result.expect("read"), Some(expected));
        let v6: SocketAddr = "[2001:db8::7]:51000".parse().expect("addr");
        let (result, _) = read(&header(Command::Proxy, (v6, proxy).into())).await;
        assert_eq!(result.expect("read"), Some(v6));
    }

    #[tokio::test]
    async fn local_and_addressless_headers_keep_the_socket_peer() {
        let client: SocketAddr = "192.0.2.10:51000".parse().expect("addr");
        let proxy: SocketAddr = "127.0.0.1:4443".parse().expect("addr");
        let (local, _) = read(&header(Command::Local, (client, proxy).into())).await;
        assert_eq!(local.expect("read"), None);
        let (unspec, _) = read(&header(Command::Proxy, Addresses::Unspecified)).await;
        assert_eq!(unspec.expect("read"), None);
    }

    #[tokio::test]
    async fn anything_but_a_whole_v2_header_is_refused() {
        let client: SocketAddr = "192.0.2.10:51000".parse().expect("addr");
        let proxy: SocketAddr = "127.0.0.1:4443".parse().expect("addr");
        let good = header(Command::Proxy, (client, proxy).into());
        let mut v1 = b"PROXY TCP4 192.0.2.10 127.0.0.1 51000 4443\r\n".to_vec();
        v1.extend_from_slice(&[0; 8]);
        let mut hello = vec![0x16, 0x03, 0x01, 0x02, 0x00];
        hello.extend_from_slice(&[0; 40]);
        let mut wrong_version = good.clone();
        wrong_version[12] = 0x11;
        let mut too_long = good[..FIXED].to_vec();
        too_long[14..16].copy_from_slice(&2000u16.to_be_bytes());
        let mut short_addresses = good[..FIXED].to_vec();
        short_addresses[15] = 4;
        short_addresses.extend_from_slice(&[0; 4]);
        let cut = &good[..good.len() - 1];
        let cases: [(&str, &[u8]); 7] = [
            ("a v1 header", &v1),
            ("a TLS ClientHello", &hello),
            ("another version", &wrong_version),
            ("too long", &too_long),
            ("addresses cut short", &short_addresses),
            ("a cut header", cut),
            ("nothing", &[]),
        ];
        for (what, bytes) in cases {
            let (result, _) = read(bytes).await;
            let error = result.expect_err(what);
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{what}: {error}");
        }
    }
}
