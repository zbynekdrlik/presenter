//! The pictures that an element can draw (#708), served under their id for ever.

use super::super::contract::{Call, Serve, Upload};
use super::super::AppError;
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use presenter_api::stream::files::{AddAsset, DeleteAsset, ListAssets};
use presenter_core::stream::StreamAsset;
use tracing::instrument;

const MAX_BYTES: usize = 20 * 1024 * 1024;

/// Above [`MAX_BYTES`], so that a picture a little too large hears the most it
/// may have, and one far too large is cut off before it is read.
const BODY_LIMIT: usize = MAX_BYTES + 4 * 1024 * 1024;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(AddAsset, add)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .serve(ListAssets, list)
        .serve(DeleteAsset, delete)
        .route("/stream/assets/{id}", get(serve_asset))
        .route("/stream/assets/{id}/download", get(download_asset))
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Upload { name, bytes, .. }: Upload<AddAsset>,
) -> Result<StreamAsset, AppError> {
    if bytes.len() > MAX_BYTES {
        let most = MAX_BYTES / (1024 * 1024);
        let words = format!("Obrázok je priveľký, najviac {most} MB");
        return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, words));
    }
    Ok(state.graphics().assets.add(name, bytes).await?)
}

/// Newest first.
#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListAssets>,
) -> Result<Vec<StreamAsset>, AppError> {
    Ok(state.graphics().assets.list().await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteAsset>,
) -> Result<(), AppError> {
    Ok(state.graphics().assets.delete(id).await?)
}

/// `GET /stream/assets/{id}`, kept by the browser for ever: an id is never used
/// again and its picture never changes, so an answer can only turn into a 404.
#[instrument(skip_all)]
async fn serve_asset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let picture = state.graphics().assets.read(id).await?;
    let for_ever = HeaderValue::from_static("public, max-age=31536000, immutable");
    Ok(image_response(&picture.asset.mime, picture.bytes, for_ever))
}

/// `GET /stream/assets/{id}/download` (#1071): saved under the name it was
/// uploaded with. An address of its own, so the one above can be kept for ever.
#[instrument(skip_all)]
async fn download_asset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let picture = state.graphics().assets.read(id).await?;
    let (asset, size) = (picture.asset, picture.bytes.len());
    tracing::info!(id, size, "a picture was downloaded");
    let disposition = attachment_disposition(&asset.original_filename, picture.ending);
    let disposition = HeaderValue::from_str(&disposition)
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    let no_cache = HeaderValue::from_static("no-cache");
    let mut response = image_response(&asset.mime, picture.bytes, no_cache);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_DISPOSITION, disposition);
    Ok(response)
}

/// The browser goes by the type that the first bytes gave and does not guess.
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

#[cfg(test)]
mod tests;
