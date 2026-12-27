//! Fonts for the texts (#778): kept once per content under their sha256, served
//! under their id for ever, deleted only when no text is written in their family.
//! `/stream/fonts.css` names them all for the pages.
//!
//! A font no browser would load is refused; one stored earlier is left out of the
//! list and the stylesheet ([`AppState::loadable_stream_fonts`]), never deleted.

use super::super::contract::{Call, Serve, Upload};
use super::super::AppError;
use crate::state::stream_assets::sha256_hex;
use crate::state::stream_fonts::{
    check_browser_loadable, detect_font, parse_font_metadata, DetectedFont, FontMeta,
    MAX_FONT_BYTES,
};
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
use presenter_persistence::NewStreamFont;
use tracing::instrument;

/// Raw-body ceiling on the upload route — a DoS guard generously above the
/// [`MAX_FONT_BYTES`] business cap so a valid font (plus multipart overhead)
/// reaches the handler and gets the precise `413` there.
const UPLOAD_BODY_LIMIT_BYTES: usize = MAX_FONT_BYTES + 2 * 1024 * 1024;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(AddFont, add)
        .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT_BYTES))
        .serve(ListFonts, list)
        .serve(DeleteFont, delete)
        .route("/stream/fonts/{id}", get(serve_font))
        .route("/stream/fonts.css", get(fonts_css))
}

/// Characters that would break out of the double-quoted CSS `font-family` value
/// or a `@font-face` block. A family name carrying any of these — or an ASCII
/// control char — is rejected at upload (`css_font_family` in the UI escapes
/// too, defense in depth).
fn family_name_is_safe(family: &str) -> bool {
    !family.is_empty()
        && !family
            .chars()
            .any(|c| matches!(c, '"' | '\\' | ';' | '{' | '}' | '<' | '>') || c.is_control())
}

/// Checked by [`validate_font_bytes`]; the type the browser declared is not read.
#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Upload {
        name, bytes: data, ..
    }: Upload<AddFont>,
) -> Result<StreamFont, AppError> {
    if data.len() > MAX_FONT_BYTES {
        return Err(AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            anyhow::anyhow!(
                "uploaded font is {} bytes, over the {} MiB limit",
                data.len(),
                MAX_FONT_BYTES / (1024 * 1024)
            ),
        ));
    }

    let (detected, meta) = validate_font_bytes(&data, name.as_deref().unwrap_or_default())?;
    let sha256 = sha256_hex(&data);

    // Write the bytes FIRST (idempotent on identical content), then the row.
    state
        .font_store()
        .store(&sha256, detected.ext, &data)
        .await
        .map_err(|e| AppError::internal(format!("failed to store font bytes: {e}")))?;

    let original_filename = name.unwrap_or_else(|| format!("upload.{}", detected.ext));

    let font = state
        .repository()
        .insert_or_get_stream_font(NewStreamFont {
            sha256,
            original_filename,
            family: meta.family,
            weight: meta.weight,
            italic: meta.italic,
            format: detected.ext.to_string(),
            size_bytes: data.len() as i64,
        })
        .await?;

    Ok(rederive_uploaded_family(&state, font, meta.style_name).await)
}

/// #830: re-derive the uploaded face's family, since a new Black face moves a
/// stored Heavy below it. Answers with the face as stored now, plus its style
/// name. The bytes and the row are already stored, so nothing here fails the
/// upload: a failed re-derive or re-read is logged and the next startup's pass
/// retries it.
async fn rederive_uploaded_family(
    state: &AppState,
    font: StreamFont,
    style_name: Option<String>,
) -> StreamFont {
    rederive_family_logged(state, &font.family, "upload").await;
    let mut current = match state.repository().get_stream_font(font.id).await {
        Ok(current) => current,
        Err(e) => {
            tracing::warn!(
                font_id = font.id,
                error = %e,
                "re-reading the uploaded font failed — answering with the row as inserted"
            );
            font
        }
    };
    current.style_name = style_name;
    current
}

/// Re-derive `family` after an upload or delete changed its faces (#830), with
/// a WARN instead of an error: the change itself already happened.
async fn rederive_family_logged(state: &AppState, family: &str, after: &str) {
    if let Err(e) = state.rederive_stream_font_family(family).await {
        tracing::warn!(
            family,
            after,
            error = %e,
            "font family re-derive failed — weights kept as stored, retried on the next start"
        );
    }
}

/// The content checks of an upload, in order, each a `422`: container by magic
/// bytes (ttf/otf only), browser loadability (#778 — a font every browser's
/// OpenType sanitiser drops would never render and make each page log a
/// console warning), readable metadata, and a CSS-safe family name.
/// `filename` is the uploaded file's name, the last place the face's weight is
/// read from (#830).
fn validate_font_bytes(data: &[u8], filename: &str) -> Result<(DetectedFont, FontMeta), AppError> {
    let detected = detect_font(data).ok_or_else(|| {
        AppError::unprocessable(
            "unsupported font type (only raw TTF and OTF are accepted; \
             .ttc / woff / woff2 are not)",
        )
    })?;

    check_browser_loadable(data).map_err(|defect| {
        AppError::unprocessable(format!(
            "browsers would refuse to load this font: {defect}. \
             Re-export or repair the font file and upload it again."
        ))
    })?;

    let meta = parse_font_metadata(data, filename)
        .map_err(|e| AppError::unprocessable(format!("could not read font metadata: {e}")))?;

    if !family_name_is_safe(&meta.family) {
        return Err(AppError::unprocessable(format!(
            "font family name {:?} contains characters that are not allowed",
            meta.family
        )));
    }
    Ok((detected, meta))
}

/// Newest first; one that no browser would load, or that lost its file, is left out.
#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListFonts>,
) -> Result<Vec<StreamFont>, AppError> {
    Ok(state.loadable_stream_fonts().await?)
}

/// `GET /stream/fonts/{id}` — serve the stored font bytes with a
/// forever-immutable cache header (the id→bytes binding is immutable: id is
/// AUTOINCREMENT, dedup keeps one row per content, no sha-update path).
#[instrument(skip_all)]
async fn serve_font(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let font = state.repository().get_stream_font(id).await?;
    let bytes = state
        .font_store()
        .read(&font.sha256, &font.format)
        .await
        .map_err(|e| AppError::internal(format!("failed to read font bytes: {e}")))?
        .ok_or_else(|| AppError::not_found("font file not found"))?;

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

/// The row first (refused with the names of the scenes while it is the last face
/// of a family in use), then its file; then the family's weights are derived
/// again (#830: without its Black face a Heavy moves back to 900).
#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteFont>,
) -> Result<(), AppError> {
    let font = state.repository().get_stream_font(id).await?;
    state.repository().delete_stream_font(id).await?;

    if let Err(e) = state.font_store().remove(&font.sha256, &font.format).await {
        tracing::warn!(
            font_id = id,
            sha256 = %font.sha256,
            error = %e,
            "font row deleted but its file could not be removed"
        );
    }
    rederive_family_logged(&state, &font.family, "delete").await;
    Ok(())
}

/// `GET /stream/fonts.css` — the generated `@font-face` rules for every
/// browser-loadable uploaded face (#778). `Cache-Control: no-cache` + an ETag
/// over the face set so the OBS output and editor pages always revalidate but
/// transfer nothing when unchanged (a fresh upload changes the set → a new
/// ETag → a re-fetch).
#[instrument(skip_all)]
async fn fonts_css(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let fonts = state.loadable_stream_fonts().await?;
    let css = build_fonts_css(&fonts);
    let etag = format!("\"{}\"", &sha256_hex(css.as_bytes())[..32]);

    // Conditional revalidation: 304 when the client already holds this face set.
    if let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if inm.split(',').any(|t| t.trim() == etag) {
            let mut resp = StatusCode::NOT_MODIFIED.into_response();
            set_css_cache_headers(resp.headers_mut(), &etag);
            return Ok(resp);
        }
    }

    let mut resp = (StatusCode::OK, css).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/css; charset=utf-8"),
    );
    set_css_cache_headers(h, &etag);
    Ok(resp)
}

fn set_css_cache_headers(h: &mut HeaderMap, etag: &str) {
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(v) = HeaderValue::from_str(etag) {
        h.insert(header::ETAG, v);
    }
}

/// Build the `@font-face` stylesheet body from the face rows. One rule per face;
/// each `src` points at the id-addressed serve route with a `format()` hint.
fn build_fonts_css(fonts: &[StreamFont]) -> String {
    let mut css = String::from("/* generated stream web-font faces (#778) */\n");
    for f in fonts {
        // Family names are upload-validated to exclude `" \ ; { } < >` + control
        // chars; escape a quote/backslash anyway (defense in depth).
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

/// Served content-type for a stored font format.
fn mime_for(format: &str) -> &'static str {
    match format {
        "otf" => "font/otf",
        _ => "font/ttf",
    }
}

/// CSS `format()` hint for a stored font format.
fn css_format_hint(format: &str) -> &'static str {
    match format {
        "otf" => "opentype",
        _ => "truetype",
    }
}

#[cfg(test)]
mod tests;
