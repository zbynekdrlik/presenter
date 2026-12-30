//! A request that always ends (#1009): it has a time limit and can be
//! cancelled, so a stalled connection never leaves one hanging. Over plain
//! http a browser opens six connections per server, and six hung requests
//! would keep every later one, a tap included, from leaving the tablet.

use std::future::Future;

use super::call::Outgoing;
use futures_util::future::{select, Either};
use gloo_timers::future::TimeoutFuture;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Sends the request and reads the whole response.
/// `None`: nothing came within `limit_ms`, no connection, or cancelled
/// through `abort`.
///
/// The limit is a race against a timer and does not rely on the abort.
/// `AbortController` stops a fetch in Safari since 12.1 (iOS 12.2); 11.1 to
/// 12.0 have the object, but it stops nothing. There the result still comes
/// in time and only the connection stays busy. (`AbortSignal.timeout()`
/// needs Safari 16.)
pub async fn send_limited(
    request: &Outgoing,
    limit_ms: u32,
    abort: &web_sys::AbortController,
) -> Option<(u16, String)> {
    within(limit_ms, abort, send(request, abort)).await
}

/// The same for a form with a file. The browser writes its header itself.
pub async fn send_form(
    address: &str,
    form: &web_sys::FormData,
    limit_ms: u32,
    abort: &web_sys::AbortController,
) -> Option<(u16, String)> {
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_body(form);
    within(limit_ms, abort, fetched(address, &init, abort)).await
}

async fn within(
    limit_ms: u32,
    abort: &web_sys::AbortController,
    answer: impl Future<Output = Result<(u16, String), JsValue>>,
) -> Option<(u16, String)> {
    match select(Box::pin(answer), TimeoutFuture::new(limit_ms)).await {
        Either::Left((answer, _)) => answer.ok(),
        Either::Right(((), _)) => {
            abort.abort();
            None
        }
    }
}

async fn send(
    Outgoing {
        method,
        address,
        body,
    }: &Outgoing,
    abort: &web_sys::AbortController,
) -> Result<(u16, String), JsValue> {
    let init = web_sys::RequestInit::new();
    init.set_method(method.as_str());
    if let Some(body) = body {
        let headers = web_sys::Headers::new()?;
        headers.set("Content-Type", "application/json")?;
        init.set_headers(&headers);
        init.set_body(&JsValue::from_str(body));
    }
    fetched(address, &init, abort).await
}

async fn fetched(
    address: &str,
    init: &web_sys::RequestInit,
    abort: &web_sys::AbortController,
) -> Result<(u16, String), JsValue> {
    init.set_signal(Some(&abort.signal()));
    let request = web_sys::Request::new_with_str_and_init(address, init)?;
    let window = web_sys::window().ok_or("no window")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request))
        .await?
        .dyn_into()?;
    let text = JsFuture::from(response.text()?).await?;
    Ok((response.status(), text.as_string().unwrap_or_default()))
}
