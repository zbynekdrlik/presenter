//! Who sends a request, as a handler takes it: the address for the logs, and
//! the reader and the address together for a write that is labelled with them.

use std::convert::Infallible;
use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;

use super::access_identity::AccessEmail;
use super::integrations::extract_client_ip;
use crate::state::sermons::SermonOrigin;

/// The device's address by the live socket's rule: `X-Forwarded-For` only from
/// the tunnel on this machine.
pub(super) struct ClientIp(pub(super) String);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Infallible> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
        let peer = peer.map(|ConnectInfo(address)| *address);
        Ok(Self(extract_client_ip(&parts.headers, peer)))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for SermonOrigin {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Infallible> {
        let AccessEmail(author) = AccessEmail::from_request_parts(parts, state).await?;
        let ClientIp(client_ip) = ClientIp::from_request_parts(parts, state).await?;
        Ok(Self { author, client_ip })
    }
}
