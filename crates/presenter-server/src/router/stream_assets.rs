//! Stream-graphics asset HTTP surface (#708, epic #718 §5) — multipart upload
//! deduped by sha256, content-addressed serving with immutable cache headers,
//! and guarded delete (409 while an `image` element references the asset).
//!
//! The on-disk byte layer is [`crate::state::stream_assets::AssetStore`]; the
//! `stream_assets` metadata row is the #705 repository. This module wires the
//! two together behind the reserved `/stream/assets*` routes.
//!
//! Routes (mounted via one `.merge(routes())` in `router.rs::build_router`):
//! - `POST   /stream/assets`      multipart upload → `StreamAsset` JSON
//! - `GET    /stream/assets/{id}` serve bytes (immutable cache)
//! - `DELETE /stream/assets/{id}` delete row + file (409 while referenced)
//! - `GET    /stream/assets/{id}/download` the same bytes as an attachment
//!   under the original filename (#1071)
//! - `GET    /stream/api/assets`  list metadata

use super::AppError;
use crate::state::stream_assets::{
    detect_image, ext_for_mime, image_dims, sha256_hex, MAX_UPLOAD_BYTES,
};
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use presenter_core::stream::StreamAsset;
use presenter_persistence::NewStreamAsset;
use tracing::instrument;

/// Raw-body ceiling on the upload route — a DoS guard set generously above the
/// [`MAX_UPLOAD_BYTES`] business cap so a valid 20 MiB image (plus multipart
/// boundary overhead) reaches the handler and gets the precise `413` there,
/// while a wildly oversized body is still cut off by axum first.
const UPLOAD_BODY_LIMIT_BYTES: usize = MAX_UPLOAD_BYTES + 4 * 1024 * 1024;

/// The reserved `/stream/assets*` routes, merged into `build_router`.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/stream/assets",
            post(upload_asset).layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT_BYTES)),
        )
        .route("/stream/assets/{id}", get(serve_asset).delete(delete_asset))
        .route("/stream/assets/{id}/download", get(download_asset))
        .route("/stream/api/assets", get(list_assets))
}

/// `POST /stream/assets` — multipart image upload. Validates by MAGIC BYTES
/// (never the declared content-type), caps at 20 MiB (`413`), hashes, writes the
/// bytes content-addressed to disk (dedup), records/reuses the metadata row, and
/// returns the `StreamAsset`.
#[instrument(skip_all)]
async fn upload_asset(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<StreamAsset>, AppError> {
    let mut uploaded: Option<(Option<String>, bytes::Bytes)> = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e))?
    {
        if field.name() == Some("file") {
            let filename = field.file_name().map(str::to_string);
            let data = field.bytes().await.map_err(|e| AppError::bad_request(e))?;
            uploaded = Some((filename, data));
            break;
        }
    }

    let (filename, data) =
        uploaded.ok_or_else(|| AppError::bad_request_message("missing file field"))?;

    if data.len() > MAX_UPLOAD_BYTES {
        return Err(AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            anyhow::anyhow!(
                "uploaded image is {} bytes, over the {} MiB limit",
                data.len(),
                MAX_UPLOAD_BYTES / (1024 * 1024)
            ),
        ));
    }

    let detected = detect_image(&data).ok_or_else(|| {
        AppError::unprocessable("unsupported image type (only PNG, JPEG and WebP are accepted)")
    })?;

    let sha256 = sha256_hex(&data);
    let (width, height) = match image_dims(&data) {
        Some((w, h)) => (i32::try_from(w).ok(), i32::try_from(h).ok()),
        None => (None, None),
    };

    // Write the bytes FIRST (idempotent on identical content), then the row —
    // so a metadata row always has its file. An orphan file from a failed row
    // insert is harmless and re-used by the next identical upload.
    state
        .asset_store()
        .store(&sha256, detected.ext, &data)
        .await
        .map_err(|e| AppError::internal(format!("failed to store asset bytes: {e}")))?;

    let original_filename = filename
        .filter(|f| !f.trim().is_empty())
        .unwrap_or_else(|| format!("upload.{}", detected.ext));

    let asset = state
        .repository()
        .insert_or_get_stream_asset(NewStreamAsset {
            sha256,
            original_filename,
            mime: detected.mime.to_string(),
            size_bytes: data.len() as i64,
            width,
            height,
        })
        .await?;

    Ok(Json(asset))
}

/// `GET /stream/assets/{id}` — serve the stored image bytes with a
/// forever-immutable cache header. The URL is id-addressed, but the id→bytes
/// binding IS immutable: `stream_assets.id` is AUTOINCREMENT (never reused after
/// delete), there is no sha256-update path, and dedup keeps one row per content
/// — so a cached response can only ever go 200→404, never point at different
/// bytes. `404` for a missing row OR a missing file.
#[instrument(skip_all)]
async fn serve_asset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let (asset, _ext, bytes) = load_asset_bytes(&state, id).await?;
    Ok(image_response(
        &asset.mime,
        bytes,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    ))
}

/// `GET /stream/assets/{id}/download` (#1071) — the stored bytes as a file
/// download under the name it was uploaded with. A separate route, so the
/// inline serve route keeps its forever-immutable cache contract untouched.
#[instrument(skip_all)]
async fn download_asset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let (asset, ext, bytes) = load_asset_bytes(&state, id).await?;
    tracing::info!(
        asset_id = id,
        size_bytes = bytes.len(),
        "stream asset downloaded"
    );
    let disposition = HeaderValue::from_str(&attachment_disposition(&asset.original_filename, ext))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    let mut response = image_response(&asset.mime, bytes, HeaderValue::from_static("no-cache"));
    response
        .headers_mut()
        .insert(header::CONTENT_DISPOSITION, disposition);
    Ok(response)
}

/// The asset row, its file extension and its stored bytes. Missing row →
/// `RepositoryError::NotFound` → 404 (central mapping); an unknown media type or
/// a missing file → 404; an unreadable file → 500.
async fn load_asset_bytes(
    state: &AppState,
    id: i64,
) -> Result<(StreamAsset, &'static str, Vec<u8>), AppError> {
    let asset = state.repository().get_stream_asset(id).await?;
    let ext = ext_for_mime(&asset.mime)
        .ok_or_else(|| AppError::not_found("asset has an unknown media type"))?;
    let bytes = state
        .asset_store()
        .read(&asset.sha256, ext)
        .await
        .map_err(|e| AppError::internal(format!("failed to read asset bytes: {e}")))?
        .ok_or_else(|| AppError::not_found("asset file not found"))?;
    Ok((asset, ext, bytes))
}

/// A 200 with the stored image bytes, their media type and the given cache
/// policy. Defense-in-depth for a route that streams user-uploaded bytes: even
/// though the content-type is magic-byte-derived and restricted to image/*,
/// the browser is told never to MIME-sniff the body.
fn image_response(mime: &str, bytes: Vec<u8>, cache: HeaderValue) -> Response {
    let content_type = HeaderValue::from_str(mime)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    let mut response = (StatusCode::OK, Body::from(bytes)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(header::CACHE_CONTROL, cache);
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// `Content-Disposition: attachment` for a user-supplied filename (RFC 6266):
/// a plain-ASCII `filename` fallback (anything outside printable ASCII, a quote,
/// a backslash or a path separator becomes `_`) plus the exact UTF-8 name in
/// `filename*` (RFC 5987 percent-encoding), so "Účet č.1.png" keeps its
/// diacritics in every current browser. An empty name becomes `obrazok.<ext>`;
/// a name whose extension is not the stored image's gets `.<ext>` appended. A
/// `%` never reaches the fallback (some agents percent-decode `filename`).
pub(crate) fn attachment_disposition(original: &str, ext: &str) -> String {
    // Only the last path segment: an upload from an old browser may carry a
    // full client path ("C:\\fakepath\\x.png").
    let name = original.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let name = if name.is_empty() {
        format!("obrazok.{ext}")
    } else if has_image_extension(name, ext) {
        name.to_string()
    } else {
        // The bytes are the stored image whatever the uploaded name said: a
        // saved "x.html" or "x" must not open as something else.
        format!("{name}.{ext}")
    };
    let fallback: String = name
        .chars()
        .map(|c| match c {
            ' ' | '!' | '#'..='[' | ']'..='~' if c != '/' && c != '%' => c,
            _ => '_',
        })
        .collect();
    let mut encoded = String::with_capacity(name.len() * 3);
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

/// Does `name` already end in the extension of the stored image (`jpg` and
/// `jpeg` alike, any case)?
fn has_image_extension(name: &str, ext: &str) -> bool {
    let Some((_, have)) = name.rsplit_once('.') else {
        return false;
    };
    let have = have.to_ascii_lowercase();
    have == ext || (ext == "jpg" && have == "jpeg")
}

/// `DELETE /stream/assets/{id}` — delete the row (repository guard ⇒ `409` with
/// referencing scene names while any `image` element points at it) then the
/// file. `404` for a missing row.
#[instrument(skip_all)]
async fn delete_asset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    // Look up first so we can remove the file after the row is gone (404 here
    // if the row is already missing).
    let asset = state.repository().get_stream_asset(id).await?;
    // Guarded delete — ConflictDetail → 409 (central mapping) while referenced;
    // deletes the row when unreferenced.
    state.repository().delete_stream_asset(id).await?;

    // Row is gone; remove the file best-effort. A surviving orphan file is
    // harmless (re-uploadable, dedup re-uses it) and must not fail the request.
    if let Some(ext) = ext_for_mime(&asset.mime) {
        if let Err(e) = state.asset_store().remove(&asset.sha256, ext).await {
            tracing::warn!(
                asset_id = id,
                sha256 = %asset.sha256,
                error = %e,
                "asset row deleted but its file could not be removed"
            );
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /stream/api/assets` — all asset metadata, newest first.
#[instrument(skip_all)]
async fn list_assets(State(state): State<AppState>) -> Result<Json<Vec<StreamAsset>>, AppError> {
    Ok(Json(state.repository().list_stream_assets().await?))
}

#[cfg(test)]
mod tests;
