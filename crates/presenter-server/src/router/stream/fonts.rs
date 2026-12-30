//! The fonts for the texts (#778), served under their id for ever.
//! `/stream/fonts.css` names them all for the pages.

use super::super::contract::{Call, Serve, Upload};
use super::super::AppError;
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use presenter_api::stream::files::{AddFont, DeleteFont, ListFonts};
use presenter_core::stream::StreamFont;
use presenter_kit::sha256_hex;
use tracing::instrument;

const MAX_BYTES: usize = 5 * 1024 * 1024;

/// Above [`MAX_BYTES`], so that a font a little too large hears the most it may
/// have, and one far too large is cut off before it is read.
const BODY_LIMIT: usize = MAX_BYTES + 2 * 1024 * 1024;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(AddFont, add)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .serve(ListFonts, list)
        .serve(DeleteFont, delete)
        .route("/stream/fonts/{id}", get(serve_font))
        .route("/stream/fonts.css", get(fonts_css))
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Upload { name, bytes, .. }: Upload<AddFont>,
) -> Result<StreamFont, AppError> {
    if bytes.len() > MAX_BYTES {
        let most = MAX_BYTES / (1024 * 1024);
        let words = format!("Písmo je priveľké, najviac {most} MB");
        return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, words));
    }
    Ok(state.graphics().fonts.add(name, bytes).await?)
}

/// Newest first; one that no browser would load, or that lost its file, is left out.
#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListFonts>,
) -> Result<Vec<StreamFont>, AppError> {
    Ok(state.graphics().fonts.list().await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteFont>,
) -> Result<(), AppError> {
    Ok(state.graphics().fonts.delete(id).await?)
}

/// `GET /stream/fonts/{id}`, kept by the browser for ever: an id is never used
/// again and its font never changes.
#[instrument(skip_all)]
async fn serve_font(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let (font, bytes) = state.graphics().fonts.read(id).await?;
    let mut response = (StatusCode::OK, Body::from(bytes)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(mime_for(&font.format)),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

/// `GET /stream/fonts.css`: a page asks every time and gets the sheet only when it
/// is another one than it has.
#[instrument(skip_all)]
async fn fonts_css(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let css = build_fonts_css(&state.graphics().fonts.list().await?);
    let tag = format!("\"{}\"", &sha256_hex(css.as_bytes())[..32]);

    let has = headers.get(header::IF_NONE_MATCH);
    let has = has.and_then(|value| value.to_str().ok()).unwrap_or("");
    let has_it = has.split(',').any(|other| other.trim() == tag);
    let mut response = if has_it {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], css).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        headers.insert(header::ETAG, tag);
    }
    Ok(response)
}

/// One rule for each face.
fn build_fonts_css(fonts: &[StreamFont]) -> String {
    let mut css = String::from("/* generated stream web-font faces (#778) */\n");
    for f in fonts {
        // No font with one of these in its name is taken; if one were, it still
        // could not end the name.
        let family = f.family.replace('\\', "\\\\").replace('"', "\\\"");
        let style = if f.italic { "italic" } else { "normal" };
        let format_hint = css_format_hint(&f.format);
        css.push_str(&format!(
            "@font-face {{\n  font-family: \"{family}\";\n  font-style: {style};\n  \
             font-weight: {weight};\n  font-display: block;\n  \
             src: url(\"/stream/fonts/{id}\") format(\"{format_hint}\");\n}}\n",
            weight = f.weight,
            id = f.id,
        ));
    }
    css
}

fn mime_for(format: &str) -> &'static str {
    match format {
        "otf" => "font/otf",
        _ => "font/ttf",
    }
}

fn css_format_hint(format: &str) -> &'static str {
    match format {
        "otf" => "opentype",
        _ => "truetype",
    }
}

#[cfg(test)]
mod tests;
