//! What a bare `?` in a handler becomes, with no wiring at the call (#633): the
//! conversion is called directly, so no route can hide a gap in it.

use super::*;
use axum::body::to_bytes;
use presenter_kit::capture::Capture;

async fn told(err: anyhow::Error) -> (StatusCode, presenter_api::Refusal) {
    let response = AppError::from(err).into_response();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

/// Until 1.19.0 a page showed "UNIQUE constraint failed: libraries.name", and
/// the log had nothing.
#[tokio::test]
async fn what_broke_inside_is_in_the_log_and_not_on_the_page() {
    let log = Capture::install();
    let broken = anyhow::anyhow!("disk I/O error").context("reading the songs");
    let (status, told) = told(broken).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!((told.message.as_str(), told.detail), (FAULT, None));
    let written = log.events("presenter::fault");
    assert_eq!(written.len(), 1);
    let error = written[0].field("error").unwrap();
    assert!(
        error.contains("reading the songs: disk I/O error"),
        "{error}"
    );
}

/// "Obnov stránku" helps nobody whose file is too large.
#[test]
fn what_is_too_large_is_said_so() {
    let detail = "length limit exceeded";
    let large = AppError::not_understood(StatusCode::PAYLOAD_TOO_LARGE, detail);
    assert_eq!(large.words, "Je to priveľké, server to neprijme.");
    let other = AppError::not_understood(StatusCode::BAD_REQUEST, detail);
    assert_eq!(other.words, NOT_UNDERSTOOD);
}

#[test]
fn not_found_maps_to_404_with_no_call_site_wiring() {
    let err: anyhow::Error = RepositoryError::NotFound("library").into();
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::NOT_FOUND);
}

#[test]
fn target_not_found_maps_to_422_with_no_call_site_wiring() {
    let err: anyhow::Error = RepositoryError::TargetNotFound("target library").into();
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[test]
fn conflict_maps_to_409_with_no_call_site_wiring() {
    let err: anyhow::Error = RepositoryError::Conflict("library still tombstoned").into();
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::CONFLICT);
}

#[test]
fn repository_error_wrapped_in_context_still_maps_correctly() {
    // downcast_ref walks the whole .context() chain, so a bare `?`
    // still resolves correctly even if something upstream added
    // .context(...) between the repository and the router.
    let err: anyhow::Error =
        anyhow::Error::from(RepositoryError::NotFound("library")).context("while renaming");
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::NOT_FOUND);
}

#[test]
fn non_refusal_repository_error_variant_still_defaults_to_500() {
    // InvalidUuid is a data-integrity fault, not a client-facing
    // refusal -- it must NOT be accidentally widened to 404 by the
    // centralized mapping.
    let err: anyhow::Error = RepositoryError::InvalidUuid("not-a-uuid".to_string()).into();
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn non_repository_error_still_defaults_to_500() {
    let err = anyhow::anyhow!("boom");
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::INTERNAL_SERVER_ERROR);
}

// --- #826: a remote Bible translation (the NLT API) that cannot serve ---

#[test]
fn unreachable_remote_bible_maps_to_503_and_the_page_is_told_one_sentence() {
    let err: anyhow::Error = presenter_scripture::RemoteBibleError::Timeout {
        reference: "1Jn.1.1-3".to_string(),
        timeout: std::time::Duration::from_secs(10),
    }
    .into();
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(app_err.words, "NLT nedostupné, skús to o chvíľu");
    let detail = app_err.detail.unwrap();
    assert_eq!(detail, "NLT 1Jn.1.1-3: no answer within 10s");
}

#[test]
fn unusable_remote_bible_answer_maps_to_502_even_under_context() {
    let err: anyhow::Error = anyhow::Error::from(presenter_scripture::RemoteBibleError::Status {
        reference: "1Jn.1.1-3".to_string(),
        status: 500,
    })
    .context("while resolving slides");
    let app_err: AppError = err.into();
    assert_eq!(app_err.status, StatusCode::BAD_GATEWAY);
    let detail = app_err.detail.unwrap();
    assert_eq!(detail, "NLT 1Jn.1.1-3: answered HTTP 500");
}

#[test]
fn each_refusal_of_the_study_has_its_status_and_keeps_its_words() {
    let cases = [
        (Why::NotThere, StatusCode::NOT_FOUND),
        (Why::Unfit, StatusCode::UNPROCESSABLE_ENTITY),
        (Why::Off, StatusCode::CONFLICT),
        (Why::Stale, StatusCode::CONFLICT),
        (Why::Spent, StatusCode::TOO_MANY_REQUESTS),
        (Why::Provider, StatusCode::BAD_GATEWAY),
        (Why::Store, StatusCode::INTERNAL_SERVER_ERROR),
    ];
    for (why, status) in cases {
        let words = "Miesto neexistuje".to_string();
        let err = anyhow::Error::from(Refusal::new(why, words));
        let app_err: AppError = err.context("while reading a place").into();
        assert_eq!(app_err.status, status, "{why:?}");
        assert_eq!(app_err.words, "Miesto neexistuje");
    }
}
