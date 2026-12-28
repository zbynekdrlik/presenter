//! A display's connection to the picture (WHEP): what the browser asks over HTTP
//! goes to [`Cameras::connect`](presenter_cameras::Cameras::connect), and its
//! refusals get the status a display can go on with.

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::HeaderMap,
    response::Response,
};
use presenter_cameras::{NdiSessionError, StreamProfile, WhepOp, WhepReply};
use tracing::instrument;

use super::super::AppError;
use super::ndi::not_now;
use crate::state::AppState;

/// Query parameters on the WHEP POST. `?profile=` is parsed but always resolves
/// to the single shared 720p H264 stream (see `StreamProfile::from_query`); the
/// value is accepted for backward-compat and never changes the codec.
#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct WhepPostQuery {
    profile: Option<String>,
}

/// Map the pipeline's WHEP reply 1:1 onto an HTTP response. The reply's status and
/// headers come from the pipeline layer, so an invalid one (a status outside 100..=999,
/// a header name or value HTTP cannot carry) is a server-side fault: it becomes a 500
/// for this one request, logged, never a panic that takes the whole service down.
fn into_response(reply: WhepReply) -> Result<Response, AppError> {
    let status = reply.status;
    let mut builder = Response::builder().status(status);
    for (name, value) in &reply.headers {
        builder = builder.header(name, value);
    }
    builder
        .body(axum::body::Body::from(reply.body.unwrap_or_default()))
        .map_err(|err| {
            tracing::error!(status, error = %err, "WHEP reply is not a valid HTTP response");
            AppError::internal(format!("invalid WHEP reply: {err}"))
        })
}

/// Map a `whep_signaller_call` error to the right HTTP status via the TYPED
/// `NdiSessionError` — never a string match on `Display` text (#589: that
/// silently broke the moment `.context(...)` was added anywhere upstream in
/// `presenter-ndi`, mirroring the persistence-layer `RepositoryError` fix in
/// #584/#586/#587 across a different crate boundary).
///
/// `SourceNotActive` → 404 (the WHEP spec calls for 404 when the resource
/// doesn't exist). `ConsumerCapReached` → 503 + Retry-After: 60 (browser
/// should back off, not hammer). Anything else (pipeline starting / stopped /
/// errored, signaller emit failures, `SessionNotFound`) → 503 so WHEP clients
/// back off and retry.
fn map_signaller_error(err: anyhow::Error) -> AppError {
    match err.downcast_ref::<NdiSessionError>() {
        Some(NdiSessionError::SourceNotActive) => AppError::not_found("NDI source not active"),
        Some(NdiSessionError::ConsumerCapReached { .. }) => {
            AppError::service_unavailable_with_retry(format!("WHEP: {err}"), 60)
        }
        _ => not_now("WHEP", &err),
    }
}

/// #431: map a `whep_signaller_call` POST error to its WHEP response.
///
/// A configured-but-not-currently-producing source (`NdiSessionError::SourceNotActive`)
/// is a transient, EXPECTED state — answer 204 No Content, NOT 404. The stage
/// only POSTs WHEP for a source the operator has activated (it never renders an
/// `<NdiVideo>` for an unknown source), so "source not active" here means
/// "configured, pipeline not producing yet" — the same reconnect-and-wait
/// semantics the client already handles for the placeholder. A 404 made the
/// browser network layer log "Failed to load resource: 404" as a console ERROR
/// on every reconnect poll of the prod stage, violating
/// browser-console-zero-errors. Any OTHER error maps via `map_signaller_error`
/// (404 for unknown on the session-scoped paths, 503 otherwise).
///
/// Pure + directly unit-tested (no live NdiManager needed) so the
/// `SourceNotActive` → 204 vs the fall-through → error distinction is
/// exercised even on a host without libndi — which is required to KILL the
/// mutation-testing mutants on this match guard.
fn map_post_whep_error(err: anyhow::Error) -> Result<WhepReply, AppError> {
    match err.downcast_ref::<NdiSessionError>() {
        Some(NdiSessionError::SourceNotActive) => Ok(WhepReply {
            status: 204,
            headers: Vec::new(),
            body: None,
        }),
        _ => Err(map_signaller_error(err)),
    }
}

/// Idempotent DELETE: a session (or its whole source) that is already gone
/// means the client's desired state holds — answer 204, not 404. The stage UI
/// dispatches teardown DELETEs from both on_cleanup and pagehide, and after a
/// server-side deactivate the session is gone before the DELETE arrives; a 404
/// logged a browser console error ("Failed to load resource") on every
/// deactivate/navigation cycle.
///
/// Pure + directly unit-tested (no live NdiManager needed) so the idempotency
/// guard is exercised on every host — killing the cargo-mutants mutants that
/// replace the match arms with `true`/`false` (which the handler-level test
/// can't catch on a libndi-less CI runner, where the manager-missing 503
/// short-circuits before the guard is reached). Same extraction shape as
/// `map_post_whep_error` above (#431) and #616 Gap B.
fn map_delete_whep_error(err: anyhow::Error) -> Result<WhepReply, AppError> {
    match err.downcast_ref::<NdiSessionError>() {
        Some(NdiSessionError::SourceNotActive) | Some(NdiSessionError::SessionNotFound { .. }) => {
            Ok(WhepReply {
                status: 204,
                headers: Vec::new(),
                body: None,
            })
        }
        _ => Err(map_signaller_error(err)),
    }
}

#[instrument(skip_all, fields(source_id = %source_id))]
pub(crate) async fn post_whep_endpoint(
    Path(source_id): Path<String>,
    Query(query): Query<WhepPostQuery>,
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Response, AppError> {
    // #502: mint (or read cached) the server-side TURN relay URI so the
    // consumer webrtcbin gathers a relay candidate. `None` when TURN is
    // unconfigured → today's LAN-only behavior.
    let turn_server = state.turn().turn_uri().await;
    let opens = WhepOp::Post {
        id: None,
        body: body.to_vec(),
        profile: StreamProfile::from_query(query.profile.as_deref()),
        turn_server,
    };
    let reply = match state.cameras().connect(&source_id, opens).await {
        Ok(reply) => reply,
        Err(err) => map_post_whep_error(err)?,
    };
    into_response(reply)
}

#[instrument(skip_all, fields(source_id = %source_id, session_id = %session_id))]
pub(crate) async fn post_whep_session(
    Path((source_id, session_id)): Path<(String, String)>,
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Response, AppError> {
    let offers_again = WhepOp::Post {
        id: Some(session_id),
        body: body.to_vec(),
        // Session-scoped re-offer is unsupported (501) — the profile
        // and TURN URI are irrelevant on this path.
        profile: StreamProfile::Default,
        turn_server: None,
    };
    let reply = state.cameras().connect(&source_id, offers_again).await;
    into_response(reply.map_err(map_signaller_error)?)
}

#[instrument(skip_all, fields(source_id = %source_id, session_id = %session_id))]
pub(crate) async fn patch_whep_session(
    Path((source_id, session_id)): Path<(String, String)>,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let hs: Vec<(String, String)> = headers
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|s| (k.as_str().to_string(), s.to_string()))
        })
        .collect();
    let candidates = WhepOp::Patch {
        id: session_id,
        body: body.to_vec(),
        headers: hs,
    };
    let reply = state.cameras().connect(&source_id, candidates).await;
    into_response(reply.map_err(map_signaller_error)?)
}

#[instrument(skip_all, fields(source_id = %source_id, session_id = %session_id))]
pub(crate) async fn delete_whep_session(
    Path((source_id, session_id)): Path<(String, String)>,
    State(state): State<AppState>,
) -> Result<Response, AppError> {
    let leaves = WhepOp::Delete { id: session_id };
    let reply = match state.cameras().connect(&source_id, leaves).await {
        Ok(reply) => reply,
        // Idempotent DELETE: a session (or its whole source) that is already
        // gone means the client's desired state holds — answer 204, not 404.
        // Extracted into `map_delete_whep_error` (#616 Gap B) so the guard is
        // directly unit-testable on CI runners without libndi (the handler
        // short-circuits to 503 before reaching the guard when the manager is
        // missing, mirroring #431's extraction of `map_post_whep_error`).
        Err(err) => map_delete_whep_error(err)?,
    };
    into_response(reply)
}

/// Test-only: simulate an `ndisrc` "Internal data stream error" by
/// forcing the source's pipeline into `Errored` state. The supervisor
/// task (still alive, still watching the state channel) reacts as it
/// would for a real fault: rebuilds the pipeline via
/// `NdiManager::rebuild_pipeline`. The browser-side `Watchdog` sees the
/// resulting WebRTC stall, dispatches a fresh WHEP POST, and the new
/// pipeline accepts it — end-to-end recovery in 3-5s.
///
/// Exposed ONLY when compiled with the `test-helpers` cargo feature;
/// production binaries (built without the feature) do not contain this
/// route. The Playwright recovery test calls it to make the recovery
/// assertion deterministic.
///
/// Note: `simulate_pipeline_error` acquires the active mutex once. There
/// is no two-acquire TOCTOU like the previous `stop_pipeline`
/// implementation, and the source remains active — what we're injecting
/// is a fault that the supervisor recovers from, not a deactivation.
#[cfg(feature = "test-helpers")]
#[instrument(skip_all, fields(source_id = %source_id))]
pub(crate) async fn kill_pipeline_for_test(
    Path(source_id): Path<String>,
    State(state): State<AppState>,
) -> Result<Response, AppError> {
    let broken = state
        .cameras()
        .break_receiver(&source_id, "simulated ndisrc crash")
        .await;
    if !broken.map_err(|err| AppError::service_unavailable(err.to_string()))? {
        return Err(AppError::not_found("NDI source not active"));
    }
    into_response(WhepReply {
        status: 204,
        headers: Vec::new(),
        body: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use presenter_cameras::Answer;

    const NOBODY: &str = "00000000-0000-0000-0000-000000000000";

    /// A hall whose receiver knows no source, or refuses with `answer`.
    async fn hall(answer: Answer) -> AppState {
        let (state, receiver) = AppState::with_a_receiver().await;
        receiver.answers(answer);
        state
    }

    fn at() -> Path<(String, String)> {
        Path((NOBODY.to_string(), "session-id".to_string()))
    }

    fn status(answer: Result<Response, AppError>) -> StatusCode {
        match answer {
            Ok(response) => response.status(),
            Err(err) => err.into_response().status(),
        }
    }

    /// The stage asks only for the source that is on, so "not active" means that
    /// its sender is quiet: 204, and the stage asks again. A 404 was an error in
    /// the browser's console on every try (#431). The profile of an old page
    /// changes nothing.
    #[tokio::test]
    async fn a_source_without_a_picture_is_no_error_for_a_display() {
        for profile in [None, Some("compat".to_string())] {
            let state = State(hall(Answer::NotActive).await);
            let query = Query(WhepPostQuery { profile });
            let source = Path(NOBODY.to_string());
            let answer = post_whep_endpoint(source, query, state, Bytes::new()).await;
            assert_eq!(status(answer), StatusCode::NO_CONTENT);
        }
    }

    /// The later steps belong to a connection, and one that is gone is 404.
    #[tokio::test]
    async fn the_later_steps_of_a_connection_that_is_gone_are_refused() {
        let state = State(hall(Answer::NotActive).await);
        let again = post_whep_session(at(), state, Bytes::new()).await;
        assert_eq!(status(again), StatusCode::NOT_FOUND);

        let state = State(hall(Answer::NotActive).await);
        let candidates = patch_whep_session(at(), state, HeaderMap::new(), Bytes::new()).await;
        assert_eq!(status(candidates), StatusCode::NOT_FOUND);
    }

    /// Leaving twice is no error: a display says it when it stops and once more
    /// when its page closes, and a source that was switched off has ended the
    /// connection before both.
    #[tokio::test]
    async fn leaving_a_connection_that_is_gone_is_no_error() {
        let state = State(hall(Answer::NotActive).await);
        let left = delete_whep_session(at(), state).await;
        assert_eq!(status(left), StatusCode::NO_CONTENT);
    }

    /// Too many displays: they are told when to come again.
    #[tokio::test]
    async fn a_receiver_that_is_full_says_when_to_come_again() {
        let state = State(hall(Answer::Full { max: 8 }).await);
        let query = Query(WhepPostQuery::default());
        let source = Path(NOBODY.to_string());
        let refused = post_whep_endpoint(source, query, state, Bytes::new()).await;
        let refused = refused.expect_err("it is full").into_response();
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(refused.headers()["retry-after"], "60");
    }

    #[test]
    fn without_the_ndi_library_no_step_is_possible() {
        let no_library = || anyhow::Error::from(presenter_cameras::NoLibrary);
        for refused in [
            map_post_whep_error(no_library()),
            map_delete_whep_error(no_library()),
            Err(map_signaller_error(no_library())),
        ] {
            let refused = status(refused.and_then(into_response));
            assert_eq!(refused, StatusCode::SERVICE_UNAVAILABLE);
        }
    }

    #[test]
    fn into_response_passes_status_headers_and_body() {
        let reply = WhepReply {
            status: 201,
            headers: vec![("location".to_string(), "/whep/abc".to_string())],
            body: Some(b"v=0\r\ns=-\r\n".to_vec()),
        };
        let resp = into_response(reply).expect("a valid reply maps to a response");
        assert_eq!(resp.status(), StatusCode::CREATED);
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok());
        assert_eq!(location, Some("/whep/abc"));
    }

    /// #431 + mutation-kill: `map_post_whep_error` must return a 204 reply for a
    /// `NdiSessionError::SourceNotActive` (configured-but-not-producing) and an
    /// Err for anything else. Tested directly (no NdiManager) so the
    /// downcast-match guard is exercised on every host — killing the
    /// cargo-mutants mutants that replace it with `true`/`false` (which the
    /// handler-level tests couldn't catch on a libndi-less CI runner, where
    /// the manager-missing 503 short-circuits before the guard).
    #[test]
    fn map_post_whep_error_returns_204_for_source_not_active() {
        // Guard MUST be true for a not-active error → 204 reply, NOT an Err.
        // Kills the "guard with false" mutant.
        match map_post_whep_error(NdiSessionError::SourceNotActive.into()) {
            Ok(reply) => {
                assert_eq!(
                    reply.status, 204,
                    "configured-but-not-producing POST must be 204 (#431)"
                );
                assert!(reply.body.is_none(), "204 reply carries no body");
            }
            Err(err) => panic!(
                "not-active POST error must map to a 204 reply, got HTTP {}",
                err.into_response().status()
            ),
        }
    }

    #[test]
    fn map_post_whep_error_passes_through_non_not_active_errors() {
        // Guard MUST be false for a non-not-active error → it maps to an
        // AppError (here: 503), NOT a 204. Kills the "guard with true" mutant.
        match map_post_whep_error(anyhow::anyhow!("pipeline errored: ndisrc crash")) {
            Ok(reply) => panic!(
                "a non-not-active error must NOT become a 204 reply, got status {}",
                reply.status
            ),
            Err(err) => assert_eq!(
                err.into_response().status(),
                StatusCode::SERVICE_UNAVAILABLE,
                "a generic pipeline error maps to 503, not 204"
            ),
        }

        // A consumer-cap error also passes through (503 + Retry-After), never 204.
        match map_post_whep_error(NdiSessionError::ConsumerCapReached { max: 8 }.into()) {
            Ok(reply) => panic!(
                "consumer-cap must not become a 204 reply, got status {}",
                reply.status
            ),
            Err(err) => assert_eq!(
                err.into_response().status(),
                StatusCode::SERVICE_UNAVAILABLE,
                "consumer cap maps to 503, not 204"
            ),
        }
    }

    #[test]
    fn map_signaller_error_consumer_cap_emits_503_with_retry_after() {
        let err: anyhow::Error = NdiSessionError::ConsumerCapReached { max: 8 }.into();
        let app_err = map_signaller_error(err);
        let resp = app_err.into_response();

        assert_eq!(
            resp.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "consumer cap must map to 503"
        );
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok());
        assert_eq!(
            retry_after,
            Some("60"),
            "Retry-After header must be 60 seconds"
        );
    }

    /// #616 Gap B: `map_delete_whep_error` must return 204 for a
    /// `SourceNotActive` — the DELETE is idempotent, a source that's already
    /// gone means the client's desired state holds. The handler-level test
    /// can't exercise this guard on a CI runner without libndi (the manager
    /// is `None` → 503 short-circuit), so the extracted pure function is
    /// tested directly. Kills the "guard with false" mutant.
    #[test]
    fn map_delete_whep_error_returns_204_for_source_not_active() {
        match map_delete_whep_error(NdiSessionError::SourceNotActive.into()) {
            Ok(reply) => {
                assert_eq!(
                    reply.status, 204,
                    "DELETE of an inactive source must be 204 (idempotent)"
                );
                assert!(reply.body.is_none(), "204 reply carries no body");
            }
            Err(err) => panic!(
                "not-active DELETE error must map to a 204 reply, got HTTP {}",
                err.into_response().status()
            ),
        }
    }

    /// #616 Gap B: `SessionNotFound` is the other half of the idempotency
    /// guard — a session that's already gone means the client's desired state
    /// holds. Deliberately preserved even though production code rarely
    /// reaches it (see the issue note about not "cleaning up" this branch).
    #[test]
    fn map_delete_whep_error_returns_204_for_session_not_found() {
        match map_delete_whep_error(
            NdiSessionError::SessionNotFound {
                session_id: "test-session".to_string(),
            }
            .into(),
        ) {
            Ok(reply) => {
                assert_eq!(
                    reply.status, 204,
                    "DELETE of a non-existent session must be 204 (idempotent)"
                );
            }
            Err(err) => panic!(
                "session-not-found DELETE error must map to a 204 reply, got HTTP {}",
                err.into_response().status()
            ),
        }
    }

    /// #616 Gap B: a non-idempotent error must NOT become 204 — it maps to
    /// `map_signaller_error` (503 for pipeline errors, 404 for unknown
    /// sources via the generic path). Kills the "guard with true" mutant.
    #[test]
    fn map_delete_whep_error_passes_through_non_idempotent_errors() {
        match map_delete_whep_error(anyhow::anyhow!("pipeline errored: ndisrc crash")) {
            Ok(reply) => panic!(
                "a non-idempotent error must NOT become a 204 reply, got status {}",
                reply.status
            ),
            Err(err) => assert_eq!(
                err.into_response().status(),
                StatusCode::SERVICE_UNAVAILABLE,
                "a generic pipeline error maps to 503, not 204"
            ),
        }
    }

    /// A reply the pipeline layer built with a status HTTP cannot carry used to PANIC
    /// the handler (`.expect("valid response")` on the builder); it is a 500 for that
    /// one request now.
    #[test]
    fn into_response_maps_an_invalid_status_to_500_instead_of_panicking() {
        let reply = WhepReply {
            status: 0,
            headers: Vec::new(),
            body: None,
        };
        let err = into_response(reply).expect_err("status 0 is not a valid HTTP status");
        assert_eq!(
            err.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn into_response_maps_an_invalid_header_to_500_instead_of_panicking() {
        let reply = WhepReply {
            status: 201,
            headers: vec![("not a header name".to_string(), "x".to_string())],
            body: None,
        };
        let err = into_response(reply).expect_err("a header name with spaces is invalid");
        assert_eq!(
            err.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn into_response_defaults_to_empty_body_when_none() {
        let reply = WhepReply {
            status: 204,
            headers: Vec::new(),
            body: None,
        };
        let resp = into_response(reply).expect("a valid reply maps to a response");
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    }

    /// #589: `map_signaller_error`'s SOURCE_NOT_ACTIVE_ERR → 404 branch had NO
    /// unit test at all — only the consumer-cap branch was covered. Worse,
    /// the branch decides status by `err.to_string().contains(...)`, which
    /// breaks the moment upstream code wraps the error with `.context(...)`
    /// (a `.context()` call replaces the anyhow `Display` text with the
    /// context message — the original "source not active" text is no longer
    /// visible to a string match, only to a downcast that walks the chain).
    /// This test simulates exactly that: a genuinely "source not active"
    /// error that picked up an unrelated context wrapper somewhere upstream.
    /// It must still map to 404.
    #[test]
    fn map_signaller_error_source_not_active_survives_context_wrapping() {
        let err = anyhow::Error::from(NdiSessionError::SourceNotActive)
            .context("signaller call failed while forwarding to the pipeline");
        let app_err = map_signaller_error(err);
        assert_eq!(
            app_err.into_response().status(),
            StatusCode::NOT_FOUND,
            "a source-not-active error must map to 404 even wrapped in extra context (#589)"
        );
    }

    #[cfg(feature = "test-helpers")]
    #[tokio::test]
    async fn only_a_receiver_that_is_there_can_be_broken() {
        let (state, receiver) = AppState::with_a_receiver().await;
        let break_it = || kill_pipeline_for_test(Path(NOBODY.to_string()), State(state.clone()));
        assert_eq!(status(break_it().await), StatusCode::NOT_FOUND);
        let streams = presenter_cameras::ReceiverState::Streaming;
        receiver.has_the_pipeline(NOBODY, Some(streams));
        assert_eq!(status(break_it().await), StatusCode::NO_CONTENT);
    }
}
