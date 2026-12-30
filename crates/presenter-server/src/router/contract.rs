//! Serves the requests of `presenter-api` (#1142). `.serve(ReadChapter, chapter)`
//! takes the address and the method from the contract, and the compiler checks
//! that the handler takes what that request asks and returns what it answers.
//!
//! A handler takes any extractors of the request's head first and its
//! [`Call`] last:
//!
//! ```ignore
//! async fn chapter(State(state): State<AppState>, call: Call<ReadChapter>) -> Result<Chapter, AppError>
//! ```

use std::any::TypeId;
use std::future::Future;

use axum::body::{Body, Bytes};
use axum::extract::multipart::{MultipartError, MultipartRejection};
use axum::extract::rejection::{BytesRejection, JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Multipart, Path, Query, Request, State};
use axum::http::header::{HeaderValue, CACHE_CONTROL};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{on, MethodFilter};
use axum::{Json, Router};
use presenter_api::{Endpoint, Method, OneFile, Wire};

use super::AppError;
use crate::state::AppState;

/// What a page asked of `E`.
#[derive(Debug)]
pub(super) struct Call<E: Endpoint> {
    pub(super) at: E::At,
    pub(super) ask: E::Ask,
}

/// The file a page sent to `E`.
pub(super) struct Upload<E: Endpoint<Ask = OneFile>> {
    pub(super) at: E::At,
    /// As it was called where it came from.
    pub(super) name: Option<String>,
    pub(super) bytes: Bytes,
}

/// An answer that is not sent the usual way.
pub(super) struct Reply<A> {
    status: StatusCode,
    from_a_cache: bool,
    answer: A,
}

impl<A> Reply<A> {
    fn new(status: StatusCode, answer: A) -> Self {
        Self {
            status,
            from_a_cache: true,
            answer,
        }
    }

    /// 201: the answer is what was made.
    pub(super) fn created(answer: A) -> Self {
        Self::new(StatusCode::CREATED, answer)
    }

    /// 202: the work goes on, the page asks again.
    pub(super) fn accepted(answer: A) -> Self {
        Self::new(StatusCode::ACCEPTED, answer)
    }

    /// Only this moment's answer has a meaning: no cache may give it again.
    pub(super) fn of_now(answer: A) -> Self {
        Self {
            from_a_cache: false,
            ..Self::new(StatusCode::OK, answer)
        }
    }
}

impl<A> Reply<Option<A>> {
    /// 204: done, and there is nothing to say about it.
    pub(super) fn done() -> Self {
        Self::new(StatusCode::NO_CONTENT, None)
    }
}

impl<A: Wire> From<A> for Reply<A> {
    fn from(answer: A) -> Self {
        let status = if is_nothing::<A>() {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::OK
        };
        Self::new(status, answer)
    }
}

impl<A: Wire> IntoResponse for Reply<A> {
    fn into_response(self) -> Response {
        if self.status == StatusCode::NO_CONTENT || is_nothing::<A>() {
            return self.status.into_response();
        }
        let mut response = (self.status, Json(self.answer)).into_response();
        if !self.from_a_cache {
            let no_store = HeaderValue::from_static("no-store");
            response.headers_mut().insert(CACHE_CONTROL, no_store);
        }
        response
    }
}

fn is_nothing<T: 'static>() -> bool {
    TypeId::of::<T>() == TypeId::of::<()>()
}

fn filter(method: Method) -> MethodFilter {
    match method {
        Method::Get => MethodFilter::GET,
        Method::Post => MethodFilter::POST,
        Method::Put => MethodFilter::PUT,
        Method::Patch => MethodFilter::PATCH,
        Method::Delete => MethodFilter::DELETE,
    }
}

impl<E: Endpoint> Call<E> {
    async fn read(mut head: Parts, body: Body, state: &AppState) -> Result<Self, AppError> {
        let Path(at) = Path::from_request_parts(&mut head, state).await?;
        let ask = if is_nothing::<E::Ask>() {
            serde_json::from_value(serde_json::Value::Null)
                .map_err(|err| AppError::fault(&err.into()))?
        } else if E::METHOD.asks_in_the_address() {
            Query::from_request_parts(&mut head, state).await?.0
        } else {
            let sent = Bytes::from_request(Request::from_parts(head.clone(), body), state).await?;
            if sent.is_empty() {
                // Nothing said is everything left out.
                Json::from_bytes(b"{}")?.0
            } else {
                Json::from_request(Request::from_parts(head, sent.into()), state)
                    .await?
                    .0
            }
        };
        Ok(Self { at, ask })
    }
}

impl<E: Endpoint<Ask = OneFile>> Upload<E> {
    async fn read(mut head: Parts, body: Body, state: &AppState) -> Result<Self, AppError> {
        let Path(at) = Path::from_request_parts(&mut head, state).await?;
        let request = Request::from_parts(head, body);
        let mut form = Multipart::from_request(request, state).await?;
        while let Some(field) = form.next_field().await? {
            if field.name() == Some(OneFile::FIELD) {
                let name = field
                    .file_name()
                    .map(str::trim)
                    .filter(|name| !name.is_empty());
                let name = name.map(str::to_string);
                let bytes = field.bytes().await?;
                return Ok(Self { at, name, bytes });
            }
        }
        Err(AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "the form has no field `file`",
        ))
    }
}

/// A function that answers `E`; `T` = what it takes from the head of a request,
/// for an [`Upload`] all it takes.
pub(super) trait Answers<E: Endpoint, T>: Clone + Send + Sync + 'static {
    fn answer(self, request: Request, state: AppState) -> impl Future<Output = Response> + Send;
}

macro_rules! answers {
    ($($part:ident)*) => {
        answers!(Endpoint, Call, ($($part,)*), $($part)*);
        answers!(Endpoint<Ask = OneFile>, Upload, fn($($part,)* Upload<E>), $($part)*);
    };
    ($endpoint:path, $call:ident, $taken:ty, $($part:ident)*) => {
        impl<E, F, Fut, R, $($part),*> Answers<E, $taken> for F
        where
            E: $endpoint,
            F: Fn($($part,)* $call<E>) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = Result<R, AppError>> + Send,
            R: Into<Reply<E::Answer>>,
            $($part: FromRequestParts<AppState> + Send,)*
        {
            #[allow(non_snake_case)]
            async fn answer(self, request: Request, state: AppState) -> Response {
                #[allow(unused_mut)]
                let (mut head, body) = request.into_parts();
                $(
                    let $part = match $part::from_request_parts(&mut head, &state).await {
                        Ok(part) => part,
                        Err(refusal) => return refusal.into_response(),
                    };
                )*
                let call = match $call::<E>::read(head, body, &state).await {
                    Ok(call) => call,
                    Err(refusal) => return refusal.into_response(),
                };
                match self($($part,)* call).await {
                    Ok(answer) => answer.into().into_response(),
                    Err(refusal) => refusal.into_response(),
                }
            }
        }
    };
}

answers!();
answers!(P1);
answers!(P1 P2);
answers!(P1 P2 P3);

pub(super) trait Serve {
    fn serve<E, H, T>(self, endpoint: E, handler: H) -> Self
    where
        E: Endpoint,
        H: Answers<E, T>,
        T: 'static;
}

impl Serve for Router<AppState> {
    fn serve<E, H, T>(self, _endpoint: E, handler: H) -> Self
    where
        E: Endpoint,
        H: Answers<E, T>,
        T: 'static,
    {
        self.route(
            E::PATH,
            on(
                filter(E::METHOD),
                move |State(state): State<AppState>, request: Request| async move {
                    handler.answer(request, state).await
                },
            ),
        )
    }
}

/// For the few routes that are not [`Serve::serve`]d, because what they answer
/// is no JSON (a stream).
impl<E: Endpoint> FromRequest<AppState> for Call<E> {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, AppError> {
        let (head, body) = request.into_parts();
        Self::read(head, body, state).await
    }
}

/// A request that does not have the contract's form.
macro_rules! refused {
    ($($rejection:ty),*) => {$(
        impl From<$rejection> for AppError {
            fn from(rejection: $rejection) -> Self {
                Self::not_understood(rejection.status(), rejection.body_text())
            }
        }
    )*};
}

refused!(
    BytesRejection,
    JsonRejection,
    MultipartError,
    MultipartRejection,
    PathRejection,
    QueryRejection
);
