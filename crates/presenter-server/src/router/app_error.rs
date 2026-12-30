//! Why a request was not done, and what the page is told about it (#1142).
//!
//! `words` is what a person reads: a Slovak sentence that says what is wrong
//! (`scripts/ci/check_refusals.py` goes through all of them). What broke inside
//! the server is written in the log whole; the page is told only that the server
//! has a problem. A request no page of ours sends gets one sentence too, and its
//! `detail` says to a programmer what was wrong with it.

#[cfg(test)]
mod tests;

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use presenter_api::FAULT;
use presenter_core::StageLayoutRefusal;
use presenter_kit::{Refusal, Why};
use presenter_persistence::RepositoryError;
use presenter_scripture::RemoteBibleError;

/// An old page after a new version of the server is the usual sender.
pub(super) const NOT_UNDERSTOOD: &str =
    "Stránka poslala požiadavku, ktorej server nerozumie. Obnov stránku.";
const TOO_LARGE: &str = "Je to priveľké, server to neprijme.";

#[derive(Debug)]
pub(super) struct AppError {
    pub(super) status: StatusCode,
    pub(super) words: String,
    detail: Option<String>,
    /// Seconds, sent as `Retry-After`.
    retry_after: Option<u64>,
}

impl AppError {
    pub(super) fn new(status: StatusCode, words: impl Into<String>) -> Self {
        Self {
            status,
            words: words.into(),
            detail: None,
            retry_after: None,
        }
    }

    pub(super) fn bad_request(words: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, words)
    }

    /// No page of ours sends such a request, only more than the server takes.
    pub(super) fn not_understood(status: StatusCode, detail: impl Into<String>) -> Self {
        let words = match status {
            StatusCode::PAYLOAD_TOO_LARGE => TOO_LARGE,
            _ => NOT_UNDERSTOOD,
        };
        Self::new(status, words).because(detail)
    }

    /// `detail` is for a programmer, or for who repairs the file that was sent.
    pub(super) fn because(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(super) fn not_found(words: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, words)
    }

    pub(super) fn unprocessable(words: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, words)
    }

    /// A broken rule `R` of the core is said in its own words (422); anything
    /// else by the conversion below.
    pub(super) fn by_rule<R>(err: anyhow::Error) -> Self
    where
        R: std::fmt::Display + std::fmt::Debug + Send + Sync + 'static,
    {
        match err.downcast_ref::<R>() {
            Some(rule) => Self::unprocessable(rule.to_string()),
            None => Self::from(err),
        }
    }

    /// 409: the request targeted state that changed underneath it (#558). The
    /// page reads again, it never sends the same once more.
    pub(super) fn conflict(words: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, words)
    }

    /// Something broke here. The log has the whole of it, with what led to it.
    pub(super) fn fault(err: &anyhow::Error) -> Self {
        tracing::error!(target: "presenter::fault", error = %format!("{err:#}"), "a request failed");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, FAULT)
    }

    pub(super) fn service_unavailable(words: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, words)
    }

    /// #826: a failed remote Bible fetch: 503 when the API could not be reached,
    /// 502 when it answered unusably.
    fn remote_bible(err: &RemoteBibleError) -> Self {
        let status = if err.is_unreachable() {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::BAD_GATEWAY
        };
        Self::new(status, RemoteBibleError::TOLD).because(err.to_string())
    }

    /// What a part of the server does not do, in its own words (#1142).
    fn refused(refusal: &Refusal) -> Self {
        let status = match refusal.why {
            Why::NotThere => StatusCode::NOT_FOUND,
            Why::Unfit => StatusCode::UNPROCESSABLE_ENTITY,
            Why::Off | Why::Stale => StatusCode::CONFLICT,
            Why::Spent => StatusCode::TOO_MANY_REQUESTS,
            Why::Provider => StatusCode::BAD_GATEWAY,
            Why::Store => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            detail: refusal.detail.clone(),
            ..Self::new(status, refusal.words.clone())
        }
    }

    /// Who asks so often waits: 429, or 503 for a connection that has no room.
    pub(super) fn after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds);
        self
    }
}

/// #633: a bare `?` in a handler comes here. A refusal carries its type, so its
/// status does not depend on any route remembering to map it; `downcast_ref`
/// looks through every `.context(...)` (`repository-error-pattern.md`). Whatever
/// is not a refusal is a fault, the other variants of [`RepositoryError`] too:
/// they say that the stored data are broken.
impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        if let Some(remote) = err.downcast_ref::<RemoteBibleError>() {
            return Self::remote_bible(remote);
        }
        if let Some(refusal) = err.downcast_ref::<Refusal>() {
            return Self::refused(refusal);
        }
        if let Some(refusal) = err.downcast_ref::<StageLayoutRefusal>() {
            return Self::bad_request(refusal.to_string());
        }
        match err.downcast_ref::<RepositoryError>() {
            Some(RepositoryError::NotFound(words)) => Self::not_found(*words),
            Some(RepositoryError::TargetNotFound(words)) => Self::unprocessable(*words),
            Some(RepositoryError::Conflict(words)) => Self::conflict(*words),
            Some(RepositoryError::ConflictDetail(words)) => Self::conflict(words.as_str()),
            Some(RepositoryError::Invalid(words)) => Self::unprocessable(words.as_str()),
            _ => Self::fault(&err),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = Json(presenter_api::Refusal {
            message: self.words,
            detail: self.detail,
        });
        let mut response = (self.status, body).into_response();
        if let Some(seconds) = self.retry_after {
            let headers = response.headers_mut();
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

/// What was typed as a name.
pub(super) fn typed_name(sent: &str) -> Result<&str, AppError> {
    match sent.trim() {
        "" => Err(AppError::bad_request("Zadaj názov")),
        name => Ok(name),
    }
}
