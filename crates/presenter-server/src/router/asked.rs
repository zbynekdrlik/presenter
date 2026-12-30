//! For the tests: one request through the whole router. [`asked`] makes one of
//! the contract, the way a page does: `asked(&state, SelectLayout, (), code)`.
//! [`raw`] makes any other: a wrong body, a plain address. [`sent`] and
//! [`respond`] take a ready [`request`], also [`with`] headers of its own.

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use axum::response::Response;
use presenter_api::{address, Endpoint, Refusal};
use serde_json::Value;
use tower::ServiceExt;

use super::build_router;
use crate::state::AppState;

/// The answer, or the status and the words of the refusal.
pub(crate) async fn asked<E: Endpoint>(
    state: &AppState,
    _: E,
    at: E::At,
    ask: E::Ask,
) -> Result<E::Answer, (StatusCode, String)> {
    let method = format!("{:?}", E::METHOD).to_uppercase().parse().unwrap();
    let address = address::<E>(&at, &ask).unwrap();
    let in_the_body = !E::METHOD.asks_in_the_address();
    let body = in_the_body.then(|| serde_json::to_string(&ask).unwrap());
    let response = respond(state, request(method, &address, body)).await;
    let status = response.status();
    let body = bytes_of(response).await;
    if status.is_success() {
        let answer: &[u8] = if body.is_empty() { b"null" } else { &body };
        return Ok(serde_json::from_slice(answer).unwrap());
    }
    let refusal: Refusal = serde_json::from_slice(&body).unwrap();
    Err((status, refusal.message))
}

/// The status and the JSON of the answer, `Null` when it is none.
pub(crate) async fn raw(
    state: &AppState,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let body = body.map(|body| body.to_string());
    sent(state, request(method, uri, body)).await
}

/// As [`raw`], for a request that is ready.
pub(crate) async fn sent(state: &AppState, request: Request<Body>) -> (StatusCode, Value) {
    let response = respond(state, request).await;
    let status = response.status();
    let json = serde_json::from_slice(&bytes_of(response).await);
    (status, json.unwrap_or(Value::Null))
}

/// A body is sent as JSON, whatever is in it.
pub(crate) fn request(method: Method, uri: &str, body: Option<String>) -> Request<Body> {
    let request = Request::builder().method(method).uri(uri);
    match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body)),
        None => request.body(Body::empty()),
    }
    .unwrap()
}

/// The request with these headers too; one it has already is replaced.
pub(crate) fn with(mut request: Request<Body>, headers: &[(&'static str, &str)]) -> Request<Body> {
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    request
}

/// A file, as a form of a page sends it.
pub(crate) fn upload(uri: &str, name: &str, bytes: &[u8]) -> Request<Body> {
    let head = format!(
        "--EDGE\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n"
    );
    let form = [head.as_bytes(), bytes, b"\r\n--EDGE--\r\n"].concat();
    let kind = "multipart/form-data; boundary=EDGE";
    with(request(Method::POST, uri, None), &[("content-type", kind)]).map(|_| Body::from(form))
}

/// For a test that reads the headers of the answer, or its [`bytes_of`].
pub(crate) async fn respond(state: &AppState, request: Request<Body>) -> Response {
    let router = build_router(state.clone());
    router.oneshot(request).await.unwrap()
}

pub(crate) async fn bytes_of(response: Response) -> Vec<u8> {
    let body = to_bytes(response.into_body(), usize::MAX).await;
    body.unwrap().into()
}
