//! A request of the contract (`presenter-api`, #1142), made from a page:
//! `call(ReadPlace, id, Reader::of("slk-seb")).await`. The address, what is
//! asked and what comes back are the contract's, the same types the server uses.
//!
//! A refusal in the server's own words is [`ApiError::Refused`]; an answer of
//! somebody else on the way (a proxy's page) is [`ApiError::Status`].

use std::future::Future;

use gloo_net::http::{RequestBuilder, Response};
use presenter_api::{address, Endpoint, Method};
use wasm_bindgen::JsCast;

use super::{js_error, start_keepalive, status_with_refusal, ApiError};

/// A [`send`] that never answers turns into a failure instead of holding the
/// writes that wait for it.
const SEND_TIMEOUT_MS: u32 = 15_000;

pub async fn call<E: Endpoint>(_: E, at: E::At, ask: E::Ask) -> Result<E::Answer, ApiError> {
    let address = address::<E>(&at, &ask).map_err(unsendable)?;
    let request = RequestBuilder::new(&address).method(method(E::METHOD));
    let request = if E::METHOD.asks_in_the_address() {
        request.build()
    } else {
        request.json(&ask)
    };
    let response = request.map_err(ApiError::Serialize)?.send().await;
    answer::<E>(response.map_err(ApiError::Network)?).await
}

/// A write that must not be lost: handed to the browser before this returns,
/// so it is finished also when the page closes, and nobody has to await it
/// ([`start_keepalive`]).
pub fn send<E: Endpoint>(
    _: E,
    at: E::At,
    ask: E::Ask,
) -> impl Future<Output = Result<E::Answer, ApiError>> {
    let name = method(E::METHOD);
    let started = address::<E>(&at, &ask)
        .map_err(unsendable)
        .and_then(|address| start_keepalive(name.as_str(), &address, &ask, SEND_TIMEOUT_MS));
    async move {
        let value = wasm_bindgen_futures::JsFuture::from(started?).await;
        let response = value.map_err(js_error)?.dyn_into::<web_sys::Response>();
        answer::<E>(Response::from(response.map_err(js_error)?)).await
    }
}

async fn answer<E: Endpoint>(response: Response) -> Result<E::Answer, ApiError> {
    if !response.ok() {
        return Err(status_with_refusal(response).await);
    }
    let body = response.text().await.map_err(ApiError::Network)?;
    parsed::<E>(&body).map_err(|err| ApiError::Deserialize(err.into()))
}

/// An empty body (204) is the answer of a request that answers nothing.
fn parsed<E: Endpoint>(body: &str) -> Result<E::Answer, serde_json::Error> {
    serde_json::from_str(if body.is_empty() { "null" } else { body })
}

fn unsendable(err: serde_json::Error) -> ApiError {
    ApiError::Serialize(err.into())
}

fn method(method: Method) -> gloo_net::http::Method {
    match method {
        Method::Get => gloo_net::http::Method::GET,
        Method::Post => gloo_net::http::Method::POST,
        Method::Put => gloo_net::http::Method::PUT,
        Method::Patch => gloo_net::http::Method::PATCH,
        Method::Delete => gloo_net::http::Method::DELETE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_api::study::bookmarks::{ListBookmarks, RewriteBookmark};

    #[test]
    fn an_empty_body_answers_a_request_that_answers_nothing() {
        assert!(parsed::<RewriteBookmark>("").is_ok());
        assert!(parsed::<ListBookmarks>("").is_err(), "a list was promised");
        assert_eq!(parsed::<ListBookmarks>("[]").unwrap(), []);
    }
}
