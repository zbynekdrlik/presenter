//! A passage as the slides it would be shown on (`/bible/resolve`), and the one
//! conversion of a slide for every page that shows them.

use std::time::{Duration, Instant};

use axum::extract::State;
use presenter_api::bible::console::{BibleSlide, PassageAsk, PassageSlides, ResolvePassage};
use presenter_core::slide::SlideMetadata;
use presenter_core::{
    BiblePresentationSlide, BibleReference, BibleSlideId, BibleTranslation, Slide,
};
use tracing::instrument;

use super::super::contract::Call;
use super::super::AppError;
use crate::state::bible_show_log::client_device;
use crate::state::slides::ReferenceScope;
use crate::state::AppState;

/// The typed text in a lookup line is cut here: it is client input.
const LOOKUP_QUERY_MAX_CHARS: usize = 120;

/// A stored slide.
pub(super) fn stored_slide(slide: &BiblePresentationSlide) -> BibleSlide {
    let bible = slide.metadata.clone();
    BibleSlide {
        id: slide.id,
        order: slide.order,
        bible_main: slide.main.value().to_string(),
        bible_translation: slide.secondary.value().to_string(),
        metadata: bible.map(|bible| SlideMetadata::new().with_bible(bible)),
        bible_main_reference: slide.main_reference.clone(),
        bible_translation_reference: slide.secondary_reference.clone(),
    }
}

/// A slide the composer has just made; it is stored nowhere.
fn composed_slide(slide: &Slide) -> BibleSlide {
    let bible = slide.metadata.as_ref().and_then(|all| all.bible.as_ref());
    let label = |label: Option<&String>| label.cloned().unwrap_or_default();
    BibleSlide {
        id: BibleSlideId::from_uuid(slide.id.into_uuid()),
        order: slide.order,
        bible_main: slide.content.main.value().to_string(),
        bible_translation: slide.content.translation.value().to_string(),
        metadata: slide.metadata.clone(),
        bible_main_reference: label(bible.and_then(|of| of.main_reference_label.as_ref())),
        bible_translation_reference: label(
            bible.and_then(|of| of.translation_reference_label.as_ref()),
        ),
    }
}

#[instrument(skip_all)]
pub(super) async fn resolve_passage(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ResolvePassage>,
) -> Result<PassageSlides, AppError> {
    let main_translation = ask.main_translation.trim();
    if main_translation.is_empty() {
        return Err(AppError::bad_request_message("mainTranslation is required"));
    }
    let started = Instant::now();
    let main = state.scripture().translation(main_translation).await?;
    let secondary = match ask.secondary_translation.as_deref() {
        Some(named) => state.scripture().find_translation(named).await?,
        None => None,
    };
    let verse_end = match ask.verse_end {
        Some(end) => end,
        None => last_verse(&state, &main, &ask).await?,
    }
    .max(ask.verse_start);
    let character_limit = match ask.character_limit {
        Some(limit) => limit,
        None => state.scripture().preferences().await?.character_limit,
    };
    // #1028: without an end verse (a whole chapter, "neh 4") each slide names
    // the verses on it, so a shown verse never reads "Nehemiáš 4:1-23"; an
    // explicit start + end keeps that passage's label on every slide.
    let scope = if ask.verse_end.is_some() {
        ReferenceScope::Passage
    } else {
        ReferenceScope::EachSlide
    };
    let at = BibleReference {
        book: ask.book.trim().to_string(),
        book_code: ask.book_code.clone(),
        book_number: None,
        chapter: ask.chapter,
        verse_start: ask.verse_start,
        verse_end,
    };
    let composed = state
        .generate_bible_slides((&main, secondary.as_ref()), &at, character_limit, scope)
        .await?;
    log_console_lookup(&ask, verse_end, started.elapsed());
    Ok(PassageSlides {
        slides: composed.slides.iter().map(composed_slide).collect(),
        main_translation: main,
        secondary_translation: secondary,
        warning: composed.secondary_warning,
    })
}

fn code_of(ask: &PassageAsk) -> Option<&str> {
    let code = ask.book_code.as_deref().map(str::trim);
    code.filter(|code| !code.is_empty())
}

/// The end of the chapter; an unknown one ends where it starts.
async fn last_verse(
    state: &AppState,
    translation: &BibleTranslation,
    ask: &PassageAsk,
) -> anyhow::Result<u16> {
    let chapters = state.scripture().chapters(&translation.code).await?;
    let chapter = chapters.iter().find(|one| {
        one.chapter == ask.chapter
            && match code_of(ask) {
                Some(code) => {
                    let stored = one.book_code.as_deref();
                    stored.is_some_and(|stored| stored.eq_ignore_ascii_case(code))
                }
                None => one.book.eq_ignore_ascii_case(ask.book.trim()),
            }
    });
    Ok(chapter.map_or(ask.verse_start, |chapter| chapter.verse_count))
}

/// One `presenter::bible::lookup` INFO line per console preview (#850 §8);
/// a request without `query` (the old inputs, the AI) logs nothing.
fn log_console_lookup(ask: &PassageAsk, verse_end: u16, elapsed: Duration) {
    let Some(query) = ask.query.as_deref() else {
        return;
    };
    let query: String = query.chars().take(LOOKUP_QUERY_MAX_CHARS).collect();
    let verses = format!("{}-{verse_end}", ask.verse_start);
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
