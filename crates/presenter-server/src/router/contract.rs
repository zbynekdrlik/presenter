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

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{on, MethodFilter};
use axum::{Json, Router};
use presenter_api::{Endpoint, Method, Wire};

use super::AppError;
use crate::state::AppState;

/// What a page asked of `E`.
#[derive(Debug)]
pub(super) struct Call<E: Endpoint> {
    pub(super) at: E::At,
    pub(super) ask: E::Ask,
}

/// An answer with a status other than the usual one.
pub(super) struct Reply<A> {
    status: StatusCode,
    answer: A,
}

impl<A> Reply<A> {
    /// 202: the work goes on, the page asks again.
    pub(super) fn accepted(answer: A) -> Self {
        Self {
            status: StatusCode::ACCEPTED,
            answer,
        }
    }
}

impl<A: Wire> From<A> for Reply<A> {
    fn from(answer: A) -> Self {
        let status = if is_nothing::<A>() {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::OK
        };
        Self { status, answer }
    }
}

impl<A: Wire> IntoResponse for Reply<A> {
    fn into_response(self) -> Response {
        if is_nothing::<A>() {
            self.status.into_response()
        } else {
            (self.status, Json(self.answer)).into_response()
        }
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
    async fn read(
        mut head: Parts,
        request: axum::body::Body,
        state: &AppState,
    ) -> Result<Self, AppError> {
        let Path(at) = Path::from_request_parts(&mut head, state).await?;
        let ask = if is_nothing::<E::Ask>() {
            serde_json::from_value(serde_json::Value::Null)
                .map_err(|err| AppError::internal(err.to_string()))?
        } else if E::METHOD.asks_in_the_address() {
            Query::from_request_parts(&mut head, state).await?.0
        } else {
            Json::from_request(Request::from_parts(head, request), state)
                .await?
                .0
        };
        Ok(Self { at, ask })
    }
}

/// A function that answers `E`; `T` = what it takes from the head of a request.
pub(super) trait Answers<E: Endpoint, T>: Clone + Send + Sync + 'static {
    fn answer(self, request: Request, state: AppState) -> impl Future<Output = Response> + Send;
}

macro_rules! answers {
    ($($part:ident)*) => {
        impl<E, F, Fut, R, $($part),*> Answers<E, ($($part,)*)> for F
        where
            E: Endpoint,
            F: Fn($($part,)* Call<E>) -> Fut + Clone + Send + Sync + 'static,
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
                let call = match Call::<E>::read(head, body, &state).await {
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

/// A request that does not have the contract's form is refused in its words too.
macro_rules! refused {
    ($($rejection:ty),*) => {$(
        impl From<$rejection> for AppError {
            fn from(rejection: $rejection) -> Self {
                Self::new(rejection.status(), anyhow::anyhow!(rejection.body_text()))
            }
        }
    )*};
}

refused!(PathRejection, QueryRejection, JsonRejection);
