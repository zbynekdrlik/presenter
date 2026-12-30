//! The verse on the wall: what is on it, and the commands that show and clear
//! it. What is sent is exactly what goes to every output.

use anyhow::Context;
use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use chrono::Utc;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::wall::{
    ClearWall, ReadBroadcast, ReadShownSlide, ReadShownToday, ReadSuggestions, ReadWall,
    ShowPreparedSlide, ShowSlide, ShowVerse, ShownPrepared, ShownSlide, ShownVerse, TapAsk,
};
use presenter_core::bible::wall_tap::{TapAnswer, WallState};
use presenter_core::listen::detect::suggestions::SuggestionDto;
use presenter_core::missing;
use presenter_core::{BibleBroadcast, BibleReference, BibleSlideOutput};
use tracing::instrument;

use super::super::client::ClientIp;
use super::super::contract::{Call, Reply, Serve};
use super::super::AppError;
use crate::state::bible::{BibleSlideReferenceMetadata, BibleTriggerOverrides, TappedRequest};
use crate::state::bible_show_log::{client_device, BibleShowOrigin, BibleShowSource};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadBroadcast, broadcast)
        .serve(ReadShownSlide, shown_slide)
        .serve(ReadWall, wall)
        .serve(ReadShownToday, shown_today)
        .serve(ReadSuggestions, suggestions)
        .serve(ShowVerse, show_verse)
        .serve(ShowSlide, show_slide)
        .serve(ShowPreparedSlide, show_prepared_slide)
        .serve(ClearWall, clear)
}

#[instrument(skip(state))]
async fn broadcast(
    State(state): State<AppState>,
    _: Call<ReadBroadcast>,
) -> Result<Option<BibleBroadcast>, AppError> {
    let verse = state.program().shown().verse;
    Ok(verse.map(|verse| verse.broadcast.clone()))
}

#[instrument(skip(state))]
async fn shown_slide(
    State(state): State<AppState>,
    _: Call<ReadShownSlide>,
) -> Result<Option<BibleSlideOutput>, AppError> {
    let verse = state.program().shown().verse;
    Ok(verse.map(|verse| verse.slide.clone()))
}

#[instrument(skip(state))]
async fn wall(
    State(state): State<AppState>,
    _: Call<ReadWall>,
) -> Result<Reply<WallState>, AppError> {
    Ok(Reply::of_now(state.program().wall()))
}

#[instrument(skip(state))]
async fn shown_today(
    State(state): State<AppState>,
    _: Call<ReadShownToday>,
) -> Result<Vec<ShownVerse>, AppError> {
    Ok(state.program().verses_today())
}

#[instrument(skip(state))]
async fn suggestions(
    State(state): State<AppState>,
    _: Call<ReadSuggestions>,
) -> Result<Vec<SuggestionDto>, AppError> {
    Ok(state.bible_suggestions())
}

#[instrument(skip_all)]
async fn show_verse(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Call { ask, .. }: Call<ShowVerse>,
) -> Result<BibleBroadcast, AppError> {
    let (chapter, start) = (ask.chapter, ask.verse_start);
    let end = ask.verse_end.unwrap_or(start);
    let reference = match (ask.book_code, ask.book_number) {
        (Some(code), Some(number)) => {
            BibleReference::new_with_code(ask.book, code, number, chapter, start, end)
        }
        _ => BibleReference::new(ask.book, chapter, start, end),
    }
    .context("failed to parse Bible reference")?;
    let texts = BibleTriggerOverrides {
        main_text: ask.main_text,
        translation_text: ask.translation_text,
    };
    let origin = origin(BibleShowSource::Trigger, client_ip);
    Ok(state
        .trigger_bible_passage(&ask.translation, &reference, texts, origin)
        .await?)
}

#[instrument(skip_all)]
async fn show_slide(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Call { ask, .. }: Call<ShowSlide>,
) -> Result<ShownSlide, AppError> {
    let output = BibleSlideOutput::new(
        ask.main_text,
        ask.main_reference,
        ask.secondary_text,
        ask.secondary_reference,
        Utc::now(),
    );
    let place = BibleSlideReferenceMetadata {
        translation_code: ask.translation_code,
        book: ask.book,
        book_code: ask.book_code,
        book_number: ask.book_number,
        chapter: ask.chapter,
        verse_start: ask.verse_start,
        verse_end: ask.verse_end,
    };
    let source = BibleShowSource::of_trigger_slide(ask.source.as_deref());
    let origin = BibleShowOrigin {
        device: client_device(ask.device.as_deref()),
        ..origin(source, client_ip)
    };
    state.trigger_bible_slide_output(output.clone(), place, origin);
    Ok(shown(output))
}

#[instrument(skip_all)]
async fn show_prepared_slide(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Call { at, ask }: Call<ShowPreparedSlide>,
) -> Result<ShownPrepared, AppError> {
    let (presentation, slide) = at;
    let presentation = state.preparation().presentations.find(presentation).await?;
    let presentation = presentation.ok_or_else(|| AppError::not_found(missing::PRESENTATION))?;
    let slides = &presentation.slides;
    let slide = slides
        .iter()
        .find(|one| one.id == slide)
        .ok_or_else(|| AppError::not_found(missing::SLIDE))?;
    let output = BibleSlideOutput::new(
        slide.bible_main.as_str(),
        slide.bible_main_reference.clone(),
        slide.bible_translation.as_str(),
        slide.bible_translation_reference.clone(),
        Utc::now(),
    );
    let place = place_of(slide);
    let source = if presentation.sermon_date.is_some() {
        BibleShowSource::Sermon
    } else {
        BibleShowSource::Prepared
    };
    let tapped = tapped(ask, client_ip.clone())?;
    let origin = origin(source, client_ip);
    if let Some(tapped) = tapped {
        let answer = state.show_tapped_slide(output, place, &origin, &tapped);
        return Ok(ShownPrepared::Tapped(answer));
    }
    state.trigger_bible_slide_output(output.clone(), place, origin);
    Ok(ShownPrepared::Shown(shown(output)))
}

#[instrument(skip_all)]
async fn clear(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Call { ask, .. }: Call<ClearWall>,
) -> Result<Reply<Option<TapAnswer>>, AppError> {
    if let Some(tapped) = tapped(ask, client_ip)? {
        return Ok(Some(state.clear_tapped_wall(&tapped)).into());
    }
    state.program().show_verse(None);
    Ok(Reply::done())
}

fn shown(output: BibleSlideOutput) -> ShownSlide {
    ShownSlide {
        success: true,
        output,
    }
}

/// Which verses the slide holds, when it knows.
fn place_of(slide: &BibleSlide) -> BibleSlideReferenceMetadata {
    let Some(place) = slide.metadata.as_ref().and_then(|all| all.bible.as_ref()) else {
        return BibleSlideReferenceMetadata::default();
    };
    let span = place.verse_span();
    BibleSlideReferenceMetadata {
        translation_code: Some(place.translation_code.clone()),
        book: Some(place.book.clone()),
        book_code: place.book_code.clone(),
        book_number: place.book_number,
        chapter: Some(place.chapter),
        verse_start: span.map(|(start, _)| start),
        verse_end: span.map(|(_, end)| end),
    }
}

fn origin(source: BibleShowSource, client_ip: String) -> BibleShowOrigin {
    BibleShowOrigin {
        source,
        device: None,
        client_ip,
    }
}

/// None = an ordinary command. A tap that no page can have sent is refused:
/// without its order it must not touch the wall (#1009). An impossible
/// measurement is only dropped, it never costs the verse.
fn tapped(ask: TapAsk, client_ip: String) -> Result<Option<TappedRequest>, AppError> {
    let Some(tap) = ask.tap else {
        return Ok(None);
    };
    if !tap.is_valid() {
        return Err(AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "Invalid tap",
        ));
    }
    let measured = ask.previous_tap.is_some();
    let previous = ask.previous_tap;
    let previous = previous.filter(|report| report.is_valid_before(&tap));
    if measured && previous.is_none() {
        tracing::debug!(page_id = %tap.page_id, seq = tap.seq, "impossible tap measurement dropped");
    }
    Ok(Some(TappedRequest {
        tap,
        previous,
        client_ip,
    }))
}
