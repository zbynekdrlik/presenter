//! Bible broadcast/trigger endpoints: the active-broadcast readback, the
//! reference-based and single-source-of-truth triggers, clear, and
//! preferences get/set. Split out of `router/bible.rs` (#590) — same
//! pattern as `router/integrations/`.

use anyhow::Context;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use tracing::instrument;

use super::super::AppError;
use super::tapped::read_tap;
use crate::state::bible_show_log::{client_device, BibleShowOrigin, BibleShowSource};
use crate::state::bible_shown::ShownVerse;
use crate::state::AppState;
use presenter_core::{
    BiblePreferences, BiblePreferencesDraft, BiblePresentationId, BibleReference, BibleSlideId,
    BibleSlideOutput,
};

#[instrument(skip_all)]
pub(crate) async fn get_active_bible_broadcast(
    State(state): State<AppState>,
) -> Result<Json<Option<presenter_core::BibleBroadcast>>, AppError> {
    let active = state.active_bible_broadcast().await;
    Ok(Json(active))
}

/// Get the active Bible slide output (single-source-of-truth format).
/// Used by the stage page to load the current Bible display on connect.
#[instrument(skip_all)]
pub(crate) async fn get_active_bible_slide_output(
    State(state): State<AppState>,
) -> Result<Json<Option<presenter_core::BibleSlideOutput>>, AppError> {
    let output = state.active_bible_slide_output().await;
    Ok(Json(output))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BibleTriggerRequest {
    pub(crate) translation: String,
    pub(crate) book: String,
    #[serde(default)]
    pub(crate) book_code: Option<String>,
    #[serde(default)]
    pub(crate) book_number: Option<u16>,
    pub(crate) chapter: u16,
    pub(crate) verse_start: u16,
    #[serde(default)]
    pub(crate) verse_end: Option<u16>,
    #[serde(default)]
    pub(crate) main_text: Option<String>,
    #[serde(default)]
    pub(crate) translation_text: Option<String>,
}

#[instrument(skip_all)]
pub(crate) async fn trigger_bible_broadcast(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<BibleTriggerRequest>,
) -> Result<Json<presenter_core::BibleBroadcast>, AppError> {
    let verse_end = payload.verse_end.unwrap_or(payload.verse_start);
    let reference = match (payload.book_code, payload.book_number) {
        (Some(code), Some(number)) => BibleReference::new_with_code(
            payload.book,
            code,
            number,
            payload.chapter,
            payload.verse_start,
            verse_end,
        )
        .context("failed to parse Bible reference")?,
        _ => BibleReference::new(
            payload.book,
            payload.chapter,
            payload.verse_start,
            verse_end,
        )
        .context("failed to parse Bible reference")?,
    };
    let text_overrides = crate::state::bible::BibleTriggerOverrides {
        main_text: payload.main_text,
        translation_text: payload.translation_text,
    };
    // #633: `RepositoryError::NotFound` maps to 404 by default via the
    // centralized `From<anyhow::Error> for AppError` — `AppError::from` here
    // just performs that conversion explicitly since this is the function's
    // tail expression, not a `?`-propagated call.
    let origin = show_origin(BibleShowSource::Trigger, &headers, connect_info);
    state
        .trigger_bible_passage(&payload.translation, &reference, text_overrides, origin)
        .await
        .map(Json)
        .map_err(AppError::from)
}

/// Request body for the new single-source-of-truth trigger endpoint.
/// What you send is EXACTLY what goes to all outputs.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BibleTriggerSlideRequest {
    /// Main verse text (displayed on main output)
    pub main_text: String,
    /// Main reference label (e.g., "John 3:16 (NIV)")
    pub main_reference: String,
    /// Secondary verse text (may be empty)
    #[serde(default)]
    pub secondary_text: String,
    /// Secondary reference label (e.g., "John 3:16 (ESV)")
    #[serde(default)]
    pub secondary_reference: String,
    // Optional structured reference data for backwards compatibility with /bible/active
    #[serde(default)]
    pub translation_code: Option<String>,
    #[serde(default)]
    pub book: Option<String>,
    #[serde(default)]
    pub book_code: Option<String>,
    #[serde(default)]
    pub book_number: Option<u16>,
    #[serde(default)]
    pub chapter: Option<u16>,
    #[serde(default)]
    pub verse_start: Option<u16>,
    #[serde(default)]
    pub verse_end: Option<u16>,
    /// `console` from the verse console (#850 B2a); only that value counts.
    #[serde(default)]
    pub source: Option<String>,
    /// `touch` / `desktop`, for the show log.
    #[serde(default)]
    pub device: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BibleTriggerSlideResponse {
    success: bool,
    output: BibleSlideOutput,
}

/// Trigger a Bible slide using the single-source-of-truth approach.
/// What you send is EXACTLY what goes to all outputs - no database lookup.
#[instrument(skip_all)]
pub(crate) async fn trigger_bible_slide(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<BibleTriggerSlideRequest>,
) -> Result<Json<BibleTriggerSlideResponse>, AppError> {
    use crate::state::bible::BibleSlideReferenceMetadata;

    let output = BibleSlideOutput::new(
        payload.main_text,
        payload.main_reference,
        payload.secondary_text,
        payload.secondary_reference,
        Utc::now(),
    );
    let reference_metadata = BibleSlideReferenceMetadata {
        translation_code: payload.translation_code,
        book: payload.book,
        book_code: payload.book_code,
        book_number: payload.book_number,
        chapter: payload.chapter,
        verse_start: payload.verse_start,
        verse_end: payload.verse_end,
    };
    let source = BibleShowSource::of_trigger_slide(payload.source.as_deref());
    let mut origin = show_origin(source, &headers, connect_info);
    origin.device = client_device(payload.device.as_deref());
    state
        .trigger_bible_slide_output(output.clone(), reference_metadata, origin)
        .await;
    Ok(Json(BibleTriggerSlideResponse {
        success: true,
        output,
    }))
}

#[instrument(skip_all)]
pub(crate) async fn trigger_presentation_slide(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    axum::extract::Path((presentation_id, slide_id)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, AppError> {
    use crate::state::bible::BibleSlideReferenceMetadata;

    let pres_uuid = presentation_id
        .parse::<uuid::Uuid>()
        .map_err(|_| AppError::bad_request_message("Invalid presentation ID"))?;
    let presentation = state
        .bible_presentation_detail(BiblePresentationId::from_uuid(pres_uuid))
        .await?
        .ok_or_else(|| AppError::not_found("Presentation not found"))?;

    let slide_uuid = slide_id
        .parse::<uuid::Uuid>()
        .map_err(|_| AppError::bad_request_message("Invalid slide ID"))?;
    let slide = presentation
        .slides
        .iter()
        .find(|s| s.id == BibleSlideId::from_uuid(slide_uuid))
        .ok_or_else(|| AppError::not_found("Slide not found in presentation"))?;

    let output = BibleSlideOutput::new(
        slide.main.value().to_string(),
        slide.main_reference.clone(),
        slide.secondary.value().to_string(),
        slide.secondary_reference.clone(),
        Utc::now(),
    );

    let meta = slide.metadata.as_ref();
    let (verse_start, verse_end) = meta
        .and_then(|m| m.verse_span())
        .map(|(s, e)| (Some(s), Some(e)))
        .unwrap_or((None, None));
    let reference_metadata = BibleSlideReferenceMetadata {
        translation_code: meta.map(|m| m.translation_code.clone()),
        book: meta.map(|m| m.book.clone()),
        book_code: meta.and_then(|m| m.book_code.clone()),
        book_number: meta.and_then(|m| m.book_number),
        chapter: meta.map(|m| m.chapter),
        verse_start,
        verse_end,
    };

    let source = if presentation.sermon_date.is_some() {
        BibleShowSource::Sermon
    } else {
        BibleShowSource::Prepared
    };
    let origin = show_origin(source, &headers, connect_info);
    if let Some(request) = read_tap(&body, origin.client_ip.clone())? {
        let answer = state
            .show_tapped_slide(output, reference_metadata, origin, request)
            .await?;
        return Ok(Json(answer).into_response());
    }
    state
        .trigger_bible_slide_output(output.clone(), reference_metadata, origin)
        .await;
    Ok(Json(BibleTriggerSlideResponse {
        success: true,
        output,
    })
    .into_response())
}

/// Who asked for a show (#850 §8): the endpoint's source and the client IP by
/// the live WS rule (X-Forwarded-For only from a loopback peer).
fn show_origin(
    source: BibleShowSource,
    headers: &HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> BibleShowOrigin {
    BibleShowOrigin {
        source,
        device: None,
        client_ip: client_ip(headers, connect_info),
    }
}

fn client_ip(
    headers: &HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> String {
    let peer = connect_info.map(|Extension(ConnectInfo(addr))| addr);
    super::super::integrations::extract_client_ip(headers, peer)
}

/// #1009: the server's time and the wall's newest change, for a page that
/// orders its taps. `no-store`: the answer tells the tablet which server runs
/// now, so it must never come from a cache.
#[instrument(skip_all)]
pub(crate) async fn get_bible_wall(State(state): State<AppState>) -> Response {
    let no_store = [(axum::http::header::CACHE_CONTROL, "no-store")];
    (no_store, Json(state.bible_wall().await)).into_response()
}

/// #852 C4: the verse suggestions heard from the mics, newest first (the
/// console reads it on mount and on every reconnect; changes come as
/// `LiveEvent::BibleSuggestions`).
#[instrument(skip_all)]
pub(crate) async fn get_suggestions(
    State(state): State<AppState>,
) -> Json<Vec<presenter_core::listen::detect::suggestions::SuggestionDto>> {
    Json(state.bible_suggestions())
}

/// "Táto bohoslužba" (#850 B2d): the verses shown today, newest first.
#[instrument(skip_all)]
pub(crate) async fn get_shown_today(State(state): State<AppState>) -> Json<Vec<ShownVerse>> {
    Json(state.shown_verses_today().await)
}

#[instrument(skip_all)]
pub(crate) async fn clear_bible_broadcast(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Some(request) = read_tap(&body, client_ip(&headers, connect_info))? {
        let answer = state.clear_tapped_wall(request).await?;
        return Ok(Json(answer).into_response());
    }
    state.clear_bible_broadcast().await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[instrument(skip_all)]
pub(crate) async fn get_bible_preferences(
    State(state): State<AppState>,
) -> Result<Json<BiblePreferences>, AppError> {
    let prefs = state.get_bible_preferences().await?;
    Ok(Json(prefs))
}

#[instrument(skip_all)]
pub(crate) async fn update_bible_preferences(
    State(state): State<AppState>,
    Json(draft): Json<BiblePreferencesDraft>,
) -> Result<StatusCode, AppError> {
    state.update_bible_preferences(draft).await?;
    Ok(StatusCode::NO_CONTENT)
}
