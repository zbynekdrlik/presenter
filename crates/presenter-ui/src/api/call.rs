//! A request of the contract (`presenter-api`, #1142), made from a page:
//! `call(ReadPlace, id, Reader::of("slk-seb")).await`. The address, what is
//! asked and what comes back are the contract's, the same types the server uses.
//!
//! A refusal in the server's own words is [`ApiError::Refused`]; an answer of
//! somebody else on the way (a proxy's page) is [`ApiError::Status`].

use std::future::Future;

use gloo_net::http::{Method as HttpMethod, RequestBuilder, Response};
use presenter_api::{address, Endpoint, Method, OneFile};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::ReadableStreamDefaultReader;

use super::limited::{send_form, send_limited};
use super::{error_message_of, js_error, start_keepalive, status_with_refusal, ApiError};

/// A [`send`] that never answers turns into a failure instead of holding the
/// writes that wait for it.
const SEND_TIMEOUT_MS: u32 = 15_000;

/// A request as it leaves the page.
pub struct Outgoing {
    pub method: HttpMethod,
    pub address: String,
    /// JSON; a `GET` and a `DELETE` ask in the address and have none.
    pub body: Option<String>,
}

pub fn outgoing<E: Endpoint>(_: E, at: &E::At, ask: &E::Ask) -> Result<Outgoing, ApiError> {
    let body = (!E::METHOD.asks_in_the_address()).then(|| serde_json::to_string(ask));
    Ok(Outgoing {
        method: match E::METHOD {
            Method::Get => HttpMethod::GET,
            Method::Post => HttpMethod::POST,
            Method::Put => HttpMethod::PUT,
            Method::Patch => HttpMethod::PATCH,
            Method::Delete => HttpMethod::DELETE,
        },
        address: address::<E>(at, ask).map_err(unsendable)?,
        body: body.transpose().map_err(unsendable)?,
    })
}

pub async fn call<E: Endpoint>(request: E, at: E::At, ask: E::Ask) -> Result<E::Answer, ApiError> {
    let sent = outgoing(request, &at, &ask)?;
    parsed::<E>(&exchange(sent).await?)
}

/// The part of [`call`] that is the same for every request, once in the page:
/// what depends on `E` is in the page as many times as there are requests.
async fn exchange(sent: Outgoing) -> Result<String, ApiError> {
    answer(respond(sent).await?).await
}

async fn respond(sent: Outgoing) -> Result<Response, ApiError> {
    let request = RequestBuilder::new(&sent.address).method(sent.method);
    let request = match sent.body {
        Some(body) => request
            .header("Content-Type", "application/json")
            .body(body),
        None => request.build(),
    };
    let response = request.map_err(ApiError::Serialize)?.send().await;
    response.map_err(ApiError::Network)
}

/// A request whose answer comes in pieces (`text/event-stream`), each handed
/// over as it arrives. Ends with the answer.
pub async fn stream<E: Endpoint>(
    request: E,
    at: E::At,
    ask: E::Ask,
    mut piece: impl FnMut(&[u8]),
) -> Result<(), ApiError> {
    let response = respond(outgoing(request, &at, &ask)?).await?;
    if !response.ok() {
        return Err(status_with_refusal(response).await);
    }
    let Some(body) = response.body() else {
        return Ok(());
    };
    let reader = body
        .get_reader()
        .unchecked_into::<ReadableStreamDefaultReader>();
    loop {
        let read = JsFuture::from(reader.read()).await.map_err(js_error)?;
        let of = |field: &str| js_sys::Reflect::get(&read, &field.into()).map_err(js_error);
        if of("done")?.is_truthy() {
            return Ok(());
        }
        piece(&of("value")?.unchecked_into::<js_sys::Uint8Array>().to_vec());
    }
}

/// A request that sends one file. The browser writes the header of the form,
/// so none is set here.
pub async fn upload<E: Endpoint<Ask = OneFile>>(
    _: E,
    at: E::At,
    file: &web_sys::File,
) -> Result<E::Answer, ApiError> {
    let form = form_of(file, &file.name())?;
    let address = address::<E>(&at, &OneFile).map_err(unsendable)?;
    let request = RequestBuilder::new(&address).method(HttpMethod::POST);
    let request = request.body(form).map_err(ApiError::Serialize)?;
    parsed::<E>(&answer(request.send().await.map_err(ApiError::Network)?).await?)
}

fn form_of(file: &web_sys::Blob, name: &str) -> Result<web_sys::FormData, ApiError> {
    let form = web_sys::FormData::new().map_err(js_error)?;
    form.append_with_blob_and_filename(OneFile::FIELD, file, name)
        .map_err(js_error)?;
    Ok(form)
}

/// [`upload`] of one piece of a file. Ends within `limit_ms`, or with `abort`.
pub async fn upload_piece<E: Endpoint<Ask = OneFile>>(
    _: E,
    at: E::At,
    piece: &web_sys::Blob,
    limit_ms: u32,
    abort: &web_sys::AbortController,
) -> Result<E::Answer, ApiError> {
    let form = form_of(piece, "piece")?;
    let address = address::<E>(&at, &OneFile).map_err(unsendable)?;
    parsed::<E>(&heard(send_form(&address, &form, limit_ms, abort).await)?)
}

/// [`call`] that ends within `limit_ms` (#1009).
pub async fn call_within<E: Endpoint>(
    request: E,
    at: E::At,
    ask: E::Ask,
    limit_ms: u32,
) -> Result<E::Answer, ApiError> {
    let sent = outgoing(request, &at, &ask)?;
    parsed::<E>(&exchange_within(sent, limit_ms).await?)
}

async fn exchange_within(sent: Outgoing, limit_ms: u32) -> Result<String, ApiError> {
    let abort = web_sys::AbortController::new().map_err(js_error)?;
    heard(send_limited(&sent, limit_ms, &abort).await)
}

/// The body of a success, or the refusal; without an answer nobody was there.
fn heard(answer: Option<(u16, String)>) -> Result<String, ApiError> {
    let (status, body) = answer.ok_or_else(|| js_error(JsValue::from_str("no answer")))?;
    if (200..300).contains(&status) {
        return Ok(body);
    }
    Err(match error_message_of(&body) {
        Some(message) => ApiError::Refused(status, message),
        None => ApiError::Status(status, String::new()),
    })
}

/// A write that must not be lost: handed to the browser before this returns,
/// so it is finished also when the page closes, and nobody has to await it
/// ([`start_keepalive`]).
pub fn send<E: Endpoint>(
    request: E,
    at: E::At,
    ask: E::Ask,
) -> impl Future<Output = Result<E::Answer, ApiError>> {
    let started = outgoing(request, &at, &ask).and_then(started);
    async move { parsed::<E>(&finished(started?).await?) }
}

fn started(sent: Outgoing) -> Result<js_sys::Promise, ApiError> {
    let (method, body) = (sent.method.as_str(), sent.body.as_deref());
    start_keepalive(method, &sent.address, body, SEND_TIMEOUT_MS)
}

async fn finished(started: js_sys::Promise) -> Result<String, ApiError> {
    let value = JsFuture::from(started).await;
    let response = value.map_err(js_error)?.dyn_into::<web_sys::Response>();
    answer(Response::from(response.map_err(js_error)?)).await
}

/// The body of a success, or the refusal.
async fn answer(response: Response) -> Result<String, ApiError> {
    if !response.ok() {
        return Err(status_with_refusal(response).await);
    }
    response.text().await.map_err(ApiError::Network)
}

/// An empty body (204) is the answer of a request that answers nothing.
fn parsed<E: Endpoint>(body: &str) -> Result<E::Answer, ApiError> {
    serde_json::from_str(if body.is_empty() { "null" } else { body }).map_err(unreadable)
}

fn unsendable(err: serde_json::Error) -> ApiError {
    ApiError::Serialize(err.into())
}

fn unreadable(err: serde_json::Error) -> ApiError {
    ApiError::Deserialize(err.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_api::bible::wall::{ClearWall, ReadWall, TapAsk};
    use presenter_api::study::bookmarks::{ListBookmarks, RewriteBookmark};

    #[test]
    fn an_empty_body_answers_a_request_that_answers_nothing() {
        assert!(parsed::<RewriteBookmark>("").is_ok());
        assert!(parsed::<ListBookmarks>("").is_err(), "a list was promised");
        assert_eq!(parsed::<ListBookmarks>("[]").unwrap(), []);
    }

    #[test]
    fn only_a_request_that_does_not_ask_in_its_address_has_a_body() {
        let read = outgoing(ReadWall, &(), &()).unwrap();
        assert_eq!((read.address.as_str(), read.body), ("/bible/wall", None));
        let plain = outgoing(ClearWall, &(), &TapAsk::default()).unwrap();
        assert_eq!(plain.body.as_deref(), Some("{}"));
    }
}
