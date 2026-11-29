//! A request that always ends (#1009): it has a time limit and can be
//! cancelled, so a stalled connection never leaves one hanging. Over plain
//! http a browser opens six connections per server, and six hung requests
//! would keep every later one, a tap included, from leaving the tablet.

use super::{api_url, js_error, ApiError};
use futures_util::future::{select, Either};
use gloo_timers::future::TimeoutFuture;
use serde::de::DeserializeOwned;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Sends `body` as JSON (a GET has none) and reads the whole response.
/// `None`: nothing came within `limit_ms`, no connection, or cancelled
/// through `abort`.
///
/// The limit is a race against a timer and does not rely on the abort.
/// `AbortController` stops a fetch in Safari since 12.1 (iOS 12.2); 11.1 to
/// 12.0 have the object, but it stops nothing. There the result still comes
/// in time and only the connection stays busy. (`AbortSignal.timeout()`
/// needs Safari 16.)
pub async fn send_limited(
    method: &str,
    path: &str,
    body: Option<&str>,
    limit_ms: u32,
    abort: &web_sys::AbortController,
) -> Option<(u16, String)> {
    let answer = Box::pin(send(method, path, body, abort));
    match select(answer, TimeoutFuture::new(limit_ms)).await {
        Either::Left((answer, _)) => answer.ok(),
        Either::Right(((), _)) => {
            abort.abort();
            None
        }
    }
}

async fn send(
    method: &str,
    path: &str,
    body: Option<&str>,
    abort: &web_sys::AbortController,
) -> Result<(u16, String), JsValue> {
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    init.set_signal(Some(&abort.signal()));
    if let Some(body) = body {
        let headers = web_sys::Headers::new()?;
        headers.set("Content-Type", "application/json")?;
        init.set_headers(&headers);
        init.set_body(&JsValue::from_str(body));
    }
    let request = web_sys::Request::new_with_str_and_init(&api_url(path), &init)?;
    let window = web_sys::window().ok_or("no window")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request))
        .await?
        .dyn_into()?;
    let text = JsFuture::from(response.text()?).await?;
    Ok((response.status(), text.as_string().unwrap_or_default()))
}

/// `get_json` with a time limit.
pub async fn get_json_within<T: DeserializeOwned>(
    path: &str,
    limit_ms: u32,
) -> Result<T, ApiError> {
    let abort = web_sys::AbortController::new().map_err(js_error)?;
    let (status, body) = send_limited("GET", path, None, limit_ms, &abort)
        .await
        .ok_or_else(|| js_error(JsValue::from_str("no answer")))?;
    if !(200..300).contains(&status) {
        return Err(ApiError::Status(status, String::new()));
    }
    serde_json::from_str(&body).map_err(|err| ApiError::Deserialize(err.into()))
}
