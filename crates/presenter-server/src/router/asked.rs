//! For the tests: a request of the contract through the whole router, the way a
//! page makes it. `asked(&state, SelectLayout, (), code).await`.

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use presenter_api::{address, Endpoint, Refusal};
use tower::ServiceExt;

use super::build_router;
use crate::state::AppState;

/// The answer, or the status and the words of the refusal.
pub(super) async fn asked<E: Endpoint>(
    state: &AppState,
    _: E,
    at: E::At,
    ask: E::Ask,
) -> Result<E::Answer, (StatusCode, String)> {
    let request = Request::builder()
        .method(format!("{:?}", E::METHOD).to_uppercase().as_str())
        .uri(address::<E>(&at, &ask).unwrap());
    let request = if E::METHOD.asks_in_the_address() {
        request.body(Body::empty())
    } else {
        let body = serde_json::to_vec(&ask).unwrap();
        request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
    };
    let router = build_router(state.clone());
    let response = router.oneshot(request.unwrap()).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    if status.is_success() {
        let answer: &[u8] = if body.is_empty() { b"null" } else { &body };
        return Ok(serde_json::from_slice(answer).unwrap());
    }
    let refusal: Refusal = serde_json::from_slice(&body).unwrap();
    Err((status, refusal.message))
}
