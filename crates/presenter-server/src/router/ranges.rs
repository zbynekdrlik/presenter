//! A file as the browser plays it: whole, or the part it asked for with
//! `Range: bytes=…`. A film whose index is at its end does not start without that.

use presenter_core::missing;
use std::io::SeekFrom;
use std::path::Path;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::Stream;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::AppError;

/// Bytes read from disk per body chunk.
const CHUNK_BYTES: usize = 64 * 1024;

fn unreadable(err: std::io::Error) -> AppError {
    AppError::fault(&anyhow::Error::from(err).context("a stored file"))
}

/// The response for `path`: 200 (no / ignored range), 206 (one range) or 416.
/// Also the study read-aloud's chapter files (#1051). After each [`CHUNK_BYTES`]
/// the sending rests for `rest`.
pub(super) async fn file_response(
    path: &Path,
    mime: &str,
    range: Option<&str>,
    rest: Duration,
) -> Result<Response, AppError> {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::not_found(missing::FILE));
        }
        Err(err) => return Err(unreadable(err)),
    };
    let len = file.metadata().await.map_err(unreadable)?.len();
    let (status, start, count) = match parse_range(range, len) {
        ByteRange::Full => (StatusCode::OK, 0, len),
        ByteRange::Partial { start, end } => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        ByteRange::Unsatisfiable => {
            let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            insert(
                &mut response,
                header::CONTENT_RANGE,
                &format!("bytes */{len}"),
            );
            insert(&mut response, header::ACCEPT_RANGES, "bytes");
            return Ok(response);
        }
    };
    if start > 0 {
        file.seek(SeekFrom::Start(start))
            .await
            .map_err(unreadable)?;
    }
    let mut response = (status, Body::from_stream(file_chunks(file, count, rest))).into_response();
    insert(&mut response, header::CONTENT_TYPE, mime);
    insert(&mut response, header::CONTENT_LENGTH, &count.to_string());
    insert(&mut response, header::ACCEPT_RANGES, "bytes");
    // The playlist URL carries `?v=<size+date token>`, so a replaced file gets
    // a new URL; an hour of caching saves re-reads of photographs on every loop
    // (a browser keeps no film, #1206).
    insert(&mut response, header::CACHE_CONTROL, "public, max-age=3600");
    insert(&mut response, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if status == StatusCode::PARTIAL_CONTENT {
        let end = start + count - 1;
        insert(
            &mut response,
            header::CONTENT_RANGE,
            &format!("bytes {start}-{end}/{len}"),
        );
    }
    Ok(response)
}

/// The response for bytes made on the fly (#1067: a verse range cut from a
/// chapter recording), with the same Range handling as [`file_response`].
pub(super) fn bytes_response(bytes: Vec<u8>, mime: &str, range: Option<&str>) -> Response {
    let len = bytes.len() as u64;
    let (status, start, end) = match parse_range(range, len) {
        ByteRange::Full => (StatusCode::OK, 0, len),
        ByteRange::Partial { start, end } => (StatusCode::PARTIAL_CONTENT, start, end + 1),
        ByteRange::Unsatisfiable => {
            let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            insert(
                &mut response,
                header::CONTENT_RANGE,
                &format!("bytes */{len}"),
            );
            insert(&mut response, header::ACCEPT_RANGES, "bytes");
            return response;
        }
    };
    let body = Bytes::from(bytes).slice(start as usize..end as usize);
    let count = body.len();
    let mut response = (status, Body::from(body)).into_response();
    insert(&mut response, header::CONTENT_TYPE, mime);
    insert(&mut response, header::CONTENT_LENGTH, &count.to_string());
    insert(&mut response, header::ACCEPT_RANGES, "bytes");
    insert(&mut response, header::CACHE_CONTROL, "public, max-age=3600");
    insert(&mut response, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if status == StatusCode::PARTIAL_CONTENT {
        insert(
            &mut response,
            header::CONTENT_RANGE,
            &format!("bytes {start}-{}/{len}", end - 1),
        );
    }
    response
}

fn insert(response: &mut Response, name: header::HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}

/// `count` bytes of `file` from its current position, as a body stream.
fn file_chunks(
    mut file: tokio::fs::File,
    count: u64,
    rest: Duration,
) -> impl Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    async_stream::try_stream! {
        let mut remaining = count;
        let mut buffer = vec![0u8; CHUNK_BYTES];
        while remaining > 0 {
            let want = usize::try_from(remaining).unwrap_or(CHUNK_BYTES).min(CHUNK_BYTES);
            let read = file.read(&mut buffer[..want]).await?;
            if read == 0 {
                break;
            }
            remaining -= read as u64;
            yield Bytes::copy_from_slice(&buffer[..read]);
            if remaining > 0 && !rest.is_zero() {
                tokio::time::sleep(rest).await;
            }
        }
    }
}

/// A parsed `Range` header for a file of a known length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ByteRange {
    /// No range, or one this handler ignores (multi-range, another unit, a
    /// malformed or reversed spec — RFC 9110 lets a server ignore those).
    Full,
    /// One satisfiable range, `end` inclusive and clamped to the file.
    Partial { start: u64, end: u64 },
    /// A range that starts past the end (or an empty suffix) → 416.
    Unsatisfiable,
}

/// Parse a single `bytes=a-b` / `bytes=a-` / `bytes=-n` range.
fn parse_range(header: Option<&str>, len: u64) -> ByteRange {
    let Some(spec) = header
        .map(str::trim)
        .and_then(|h| h.strip_prefix("bytes="))
        .map(str::trim)
    else {
        return ByteRange::Full;
    };
    if spec.contains(',') {
        return ByteRange::Full;
    }
    let Some((first, last)) = spec.split_once('-') else {
        return ByteRange::Full;
    };
    let (first, last) = (first.trim(), last.trim());
    if first.is_empty() {
        // Suffix range: the last `n` bytes.
        let Ok(suffix) = last.parse::<u64>() else {
            return ByteRange::Full;
        };
        if suffix == 0 || len == 0 {
            return ByteRange::Unsatisfiable;
        }
        return ByteRange::Partial {
            start: len.saturating_sub(suffix),
            end: len - 1,
        };
    }
    let Ok(start) = first.parse::<u64>() else {
        return ByteRange::Full;
    };
    let end = if last.is_empty() {
        u64::MAX
    } else {
        match last.parse::<u64>() {
            Ok(end) if end >= start => end,
            _ => return ByteRange::Full,
        }
    };
    if start >= len {
        return ByteRange::Unsatisfiable;
    }
    ByteRange::Partial {
        start,
        end: end.min(len - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_range, ByteRange};

    #[test]
    fn ranges_are_parsed_like_rfc_9110() {
        let len = 100;
        assert_eq!(parse_range(None, len), ByteRange::Full);
        assert_eq!(
            parse_range(Some("bytes=0-9"), len),
            ByteRange::Partial { start: 0, end: 9 }
        );
        assert_eq!(
            parse_range(Some("bytes=90-"), len),
            ByteRange::Partial { start: 90, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=95-500"), len),
            ByteRange::Partial { start: 95, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=-10"), len),
            ByteRange::Partial { start: 90, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=-500"), len),
            ByteRange::Partial { start: 0, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=100-"), len),
            ByteRange::Unsatisfiable
        );
        assert_eq!(parse_range(Some("bytes=-0"), len), ByteRange::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=0-"), 0), ByteRange::Unsatisfiable);
        // Ignored (served whole): multi-range, another unit, junk, reversed.
        for ignored in [
            "bytes=0-1,5-6",
            "items=0-1",
            "bytes=abc",
            "bytes=9-3",
            "bytes",
        ] {
            assert_eq!(
                parse_range(Some(ignored), len),
                ByteRange::Full,
                "{ignored}"
            );
        }
    }
}
