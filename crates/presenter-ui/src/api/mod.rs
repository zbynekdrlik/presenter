pub mod ai;
pub mod call;
pub mod guest;
pub mod interpreter_places;
pub mod interpreter_tips;
pub mod limited;
pub mod listen;
pub mod ndi;
pub mod network;
pub mod settings;
pub mod study;

use gloo_net::http::{Request, Response};
use serde::de::DeserializeOwned;
use wasm_bindgen::{JsCast, JsValue};

fn api_url(path: &str) -> String {
    path.to_string()
}

pub async fn get_json<T: DeserializeOwned>(path: &str) -> Result<T, ApiError> {
    let response = Request::get(&api_url(path))
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    response.json().await.map_err(ApiError::Deserialize)
}

/// The body of a 2xx answer as text.
pub async fn get_text(path: &str) -> Result<String, ApiError> {
    let response = Request::get(&api_url(path))
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    response.text().await.map_err(ApiError::Network)
}

pub async fn post_json<B: serde::Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ApiError> {
    let response = Request::post(&api_url(path))
        .json(body)
        .map_err(ApiError::Serialize)?
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    response.json().await.map_err(ApiError::Deserialize)
}

pub async fn put_json<B: serde::Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ApiError> {
    let response = Request::put(&api_url(path))
        .json(body)
        .map_err(ApiError::Serialize)?
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    response.json().await.map_err(ApiError::Deserialize)
}

/// A request that outlives the page (`call::send`, #871). Chrome cancels a plain
/// fetch when the page unloads, so a save made as the page is closed never
/// reached the server; one with `keepalive` finishes. (Safari before 13 ignores it.)
///
/// With no answer after `timeout_ms` it is aborted, so its result comes always.
/// An `AbortController` and a timer, not `AbortSignal.timeout()`: Safari before 16
/// (iPad Air 2, iPad mini 4) lacks that, and the call would throw into the WASM.
fn start_keepalive(
    method: &str,
    address: &str,
    json: Option<&str>,
    timeout_ms: u32,
) -> Result<js_sys::Promise, ApiError> {
    let headers = web_sys::Headers::new().map_err(js_error)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(js_error)?;
    let abort = web_sys::AbortController::new().map_err(js_error)?;
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    init.set_headers(&headers);
    if let Some(json) = json {
        init.set_body(&JsValue::from_str(json));
    }
    init.set_signal(Some(&abort.signal()));
    let _ = js_sys::Reflect::set(&init, &"keepalive".into(), &JsValue::TRUE);
    let request = web_sys::Request::new_with_str_and_init(address, &init).map_err(js_error)?;
    let window = web_sys::window().ok_or_else(|| js_error(JsValue::from_str("no window")))?;
    let fetch = window.fetch_with_request(&request);
    // Aborting a fetch that already answered does nothing.
    wasm_bindgen_futures::spawn_local(async move {
        gloo_timers::future::TimeoutFuture::new(timeout_ms).await;
        abort.abort();
    });
    Ok(fetch)
}

/// A JavaScript failure of a fetch we started ourselves (a refused fetch is
/// a `TypeError: Failed to fetch`) as a network error.
fn js_error(value: JsValue) -> ApiError {
    let text = value
        .dyn_ref::<js_sys::Error>()
        .map(|error| String::from(error.message()))
        .or_else(|| value.as_string())
        .unwrap_or_else(|| "fetch failed".to_string());
    ApiError::Network(gloo_net::Error::GlooError(text))
}

pub async fn put_no_content<B: serde::Serialize>(path: &str, body: &B) -> Result<(), ApiError> {
    let response = Request::put(&api_url(path))
        .json(body)
        .map_err(ApiError::Serialize)?
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    Ok(())
}

pub async fn delete(path: &str) -> Result<(), ApiError> {
    let response = Request::delete(&api_url(path))
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    Ok(())
}

pub async fn post_no_content<B: serde::Serialize>(path: &str, body: &B) -> Result<(), ApiError> {
    let response = Request::post(&api_url(path))
        .json(body)
        .map_err(ApiError::Serialize)?
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(ApiError::Status(response.status(), response.status_text()));
    }
    Ok(())
}

/// A body that is the server's own JSON error becomes [`ApiError::Refused`]: its
/// text is the server's (Slovak) message and may be shown as it is. Any other body
/// (a page of a proxy, an empty one) stays an [`ApiError::Status`] whose text is
/// not fit for the user.
async fn status_with_refusal(response: Response) -> ApiError {
    let parts = error_parts(response).await;
    match parts.message {
        Some(message) => ApiError::Refused(parts.code, message),
        None => ApiError::Status(parts.code, parts.fallback),
    }
}

/// What a non-2xx response said.
struct ErrorParts {
    code: u16,
    /// The server's own `message`; `None` when the body is not its JSON error
    /// body (or its message is empty).
    message: Option<String>,
    /// The raw body, or the status text when the body is empty or unreadable.
    fallback: String,
}

async fn error_parts(response: Response) -> ErrorParts {
    let code = response.status();
    let status_text = response.status_text();
    match response.text().await {
        Ok(text) => ErrorParts {
            code,
            message: error_message_of(&text),
            fallback: if text.trim().is_empty() {
                status_text
            } else {
                text
            },
        },
        Err(_) => ErrorParts {
            code,
            message: None,
            fallback: status_text,
        },
    }
}

/// The `message` of the server's JSON error body, `None` for anything else
/// (an HTML gateway page, an empty body, JSON without a message).
fn error_message_of(body: &str) -> Option<String> {
    serde_json::from_str::<presenter_api::Refusal>(body)
        .ok()
        .map(|refusal| refusal.message)
        .filter(|message| !message.is_empty())
}

/// `post_json`, but a non-2xx whose body is the server's JSON error body is an
/// [`ApiError::Refused`] carrying that message (see [`status_with_refusal`]).
pub async fn post_json_refusal<B: serde::Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ApiError> {
    let response = Request::post(&api_url(path))
        .json(body)
        .map_err(ApiError::Serialize)?
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(status_with_refusal(response).await);
    }
    response.json().await.map_err(ApiError::Deserialize)
}

/// `put_json`, but a non-2xx whose body is the server's JSON error body is an
/// [`ApiError::Refused`] carrying that message (see [`status_with_refusal`]).
pub async fn put_json_refusal<B: serde::Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ApiError> {
    let response = Request::put(&api_url(path))
        .json(body)
        .map_err(ApiError::Serialize)?
        .send()
        .await
        .map_err(ApiError::Network)?;
    if !response.ok() {
        return Err(status_with_refusal(response).await);
    }
    response.json().await.map_err(ApiError::Deserialize)
}

/// Response from the /healthz endpoint.
#[derive(serde::Deserialize)]
pub struct HealthzResponse {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub channel: String,
}

#[derive(Debug)]
pub enum ApiError {
    Network(gloo_net::Error),
    Status(u16, String),
    /// A non-2xx whose body was the server's own JSON error body: the text is
    /// the server's message (only [`post_json_refusal`] / [`put_json_refusal`]
    /// produce it).
    Refused(u16, String),
    Serialize(gloo_net::Error),
    Deserialize(gloo_net::Error),
    NotFound(String),
}

impl ApiError {
    /// The request or its body never finished, as when a reload tears the
    /// page down mid-read. Reading the body fails as `Deserialize`, not
    /// `Network`, with the same browser text.
    pub fn is_cut_off(&self) -> bool {
        match self {
            Self::Network(_) => true,
            Self::Deserialize(err) => err.to_string().contains("Failed to fetch"),
            _ => false,
        }
    }
}

impl ApiError {
    /// The HTTP status of an answer that was no success.
    fn status(&self) -> Option<u16> {
        match self {
            Self::Refused(status, _) | Self::Status(status, _) => Some(*status),
            _ => None,
        }
    }

    /// Did the write lose to another device?
    pub fn is_conflict(&self) -> bool {
        self.status() == Some(409)
    }

    /// The server read this write and will never take it: no retry can store it.
    pub fn is_refused_write(&self) -> bool {
        self.status() == Some(422)
    }

    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }
}

impl ApiError {
    /// What a toast says about a failed `action` (#917): the server's own Slovak
    /// reason when it refused, else "<action> zlyhalo: <error>".
    pub fn user_text(&self, action: &str) -> String {
        match self {
            Self::Refused(_, message) => message.clone(),
            other => format!("{action} zlyhalo: {other}"),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(err) => write!(f, "Network error: {err}"),
            Self::Status(code, text) | Self::Refused(code, text) => {
                write!(f, "HTTP {code}: {text}")
            }
            Self::Serialize(err) => write!(f, "Serialization error: {err}"),
            Self::Deserialize(err) => write!(f, "Deserialization error: {err}"),
            Self::NotFound(msg) => write!(f, "Not found: {msg}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_shows_the_servers_reason_and_anything_else_the_action() {
        let refused =
            ApiError::Refused(422, "Do kázne sa pridávajú len verše z Biblie".to_string());
        assert_eq!(
            refused.user_text("Pridanie snímok"),
            "Do kázne sa pridávajú len verše z Biblie"
        );
        let status = ApiError::Status(500, "boom".to_string());
        assert_eq!(
            status.user_text("Pridanie snímok"),
            "Pridanie snímok zlyhalo: HTTP 500: boom"
        );
    }

    #[test]
    fn a_read_cut_off_is_told_from_a_wrong_answer() {
        let lost = || gloo_net::Error::GlooError("TypeError: Failed to fetch".to_string());
        let garbled = gloo_net::Error::GlooError("expected value at line 1".to_string());
        assert!(ApiError::Network(lost()).is_cut_off());
        assert!(ApiError::Deserialize(lost()).is_cut_off());
        assert!(!ApiError::Deserialize(garbled).is_cut_off());
        assert!(!ApiError::Status(500, "boom".to_string()).is_cut_off());
    }

    #[test]
    fn only_the_servers_json_error_body_gives_a_message() {
        assert_eq!(
            error_message_of(r#"{"message":"Poznámka môže mať najviac 200 znakov."}"#),
            Some("Poznámka môže mať najviac 200 znakov.".to_string())
        );
        assert_eq!(
            error_message_of("<html><body>429 Too Many Requests</body></html>"),
            None,
            "a proxy page is not the server's message"
        );
        assert_eq!(error_message_of(""), None);
        assert_eq!(error_message_of(r#"{"message":""}"#), None);
        assert_eq!(error_message_of(r#"{"error":"nope"}"#), None);
        assert_eq!(error_message_of(r#""just a string""#), None);
    }
}
