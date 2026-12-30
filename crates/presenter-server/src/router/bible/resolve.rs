//! A passage as the slides it would be shown on (`/bible/resolve`), and the
//! journal's line about what the console looked up.

use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use presenter_api::bible::console::{PassageAsk, PassageSlides, ResolvePassage};
use tracing::instrument;

use super::super::contract::Call;
use super::super::AppError;
use crate::state::bible_show_log::client_device;
use crate::state::AppState;

/// The typed text in a lookup line is cut here: it is client input.
const LOOKUP_QUERY_MAX_CHARS: usize = 120;

#[instrument(skip_all)]
pub(super) async fn resolve_passage(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ResolvePassage>,
) -> Result<PassageSlides, AppError> {
    if ask.main_translation.trim().is_empty() {
        return Err(AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "mainTranslation is required",
        ));
    }
    let started = Instant::now();
    let found = state.preparation().passages.resolve(&ask).await?;
    log_console_lookup(&ask, &found, started.elapsed());
    Ok(found)
}

/// The last verse that was asked for; of a whole chapter the last one there is.
fn last_verse(ask: &PassageAsk, found: &PassageSlides) -> u16 {
    let last = || {
        let bible = found.slides.last()?.metadata.as_ref()?.bible.as_ref()?;
        Some(bible.verse_span()?.1)
    };
    let last = ask.verse_end.or_else(last);
    last.unwrap_or(ask.verse_start).max(ask.verse_start)
}

/// One `presenter::bible::lookup` INFO line per console preview (#850 §8);
/// a request without `query` (the old inputs, the AI) logs nothing.
fn log_console_lookup(ask: &PassageAsk, found: &PassageSlides, elapsed: Duration) {
    let Some(query) = ask.query.as_deref() else {
        return;
    };
    let query: String = query.chars().take(LOOKUP_QUERY_MAX_CHARS).collect();
    let verses = format!("{}-{}", ask.verse_start, last_verse(ask, found));
    let device = client_device(ask.device.as_deref());
    tracing::info!(
        target: "presenter::bible::lookup",
        q = query.as_str(),
        book = ask.book_code.as_deref().unwrap_or(ask.book.as_str()),
        chapter = ask.chapter,
        verses = verses.as_str(),
        translation = ask.main_translation.as_str(),
        device = device.as_deref().unwrap_or("-"),
        ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "bible lookup"
    );
}
