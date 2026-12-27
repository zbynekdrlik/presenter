//! The prepared presentations with verses: the list, their slides and their
//! order. A sermon's slides are changed in its text (#1150), so its refusals
//! answer here too.

use axum::extract::State;
use axum::Router;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::{
    AddPrepared, AppendSlides, ArchivePrepared, DeletePrepared, DeleteSlide, EditSlide,
    ListPrepared, NewSlide, OrderPrepared, OrderSlides, Prepared, PreparedRow, ReadPrepared,
    RenamePrepared, RepackPrepared, Repacked, RestorePrepared,
};
use presenter_core::bible::CHARACTER_LIMIT_RANGE;
use presenter_core::{BiblePresentation, BiblePresentationSlide, BibleSlideId, SlideText};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::resolve::stored_slide;
use super::sermons::sermon_error;
use crate::state::sermons::SermonOrigin;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListPrepared, list)
        .serve(AddPrepared, add)
        .serve(ReadPrepared, read)
        .serve(RenamePrepared, rename)
        .serve(DeletePrepared, delete)
        .serve(OrderPrepared, order)
        .serve(ArchivePrepared, archive)
        .serve(RestorePrepared, restore)
        .serve(RepackPrepared, repack)
        .serve(AppendSlides, append)
        .serve(OrderSlides, order_slides)
        .serve(EditSlide, edit_slide)
        .serve(DeleteSlide, delete_slide)
}

fn prepared(presentation: &BiblePresentation) -> Prepared {
    Prepared {
        id: presentation.id,
        name: presentation.name.clone(),
        slides: presentation.slides.iter().map(stored_slide).collect(),
        sermon_date: presentation.sermon_date,
    }
}

fn text(sent: &str) -> Result<SlideText, AppError> {
    SlideText::new(sent).map_err(|err| AppError::bad_request_message(err.to_string()))
}

fn new_slide(sent: NewSlide) -> Result<BiblePresentationSlide, AppError> {
    Ok(BiblePresentationSlide {
        id: BibleSlideId::new(),
        order: 0, // the repository gives the place
        main: text(&sent.text.bible_main)?,
        main_reference: sent.text.bible_main_reference,
        secondary: text(&sent.text.bible_translation)?,
        secondary_reference: sent.text.bible_translation_reference,
        metadata: sent.metadata.and_then(|all| all.bible),
    })
}

fn name(sent: &str) -> Result<&str, AppError> {
    let name = sent.trim();
    if name.is_empty() {
        return Err(AppError::bad_request_message("name cannot be empty"));
    }
    Ok(name)
}

#[instrument(skip(state))]
async fn list(
    State(state): State<AppState>,
    call: Call<ListPrepared>,
) -> Result<Vec<PreparedRow>, AppError> {
    let rows = if call.ask.archived {
        state.list_archived_bible_presentations().await?
    } else {
        state.list_bible_presentations().await?
    };
    let rows = rows.into_iter().map(|row| PreparedRow {
        id: row.id,
        name: row.name,
        slide_count: row.slide_count,
        sermon_date: row.sermon_date,
    });
    Ok(rows.collect())
}

#[instrument(skip(state))]
async fn add(State(state): State<AppState>, call: Call<AddPrepared>) -> Result<Prepared, AppError> {
    let added = state
        .create_bible_presentation(name(&call.ask.name)?)
        .await?;
    Ok(prepared(&added))
}

#[instrument(skip(state))]
async fn read(
    State(state): State<AppState>,
    call: Call<ReadPrepared>,
) -> Result<Prepared, AppError> {
    let found = state.bible_presentation_detail(call.at).await?;
    let found = found.ok_or_else(|| AppError::not_found("presentation not found"))?;
    Ok(prepared(&found))
}

#[instrument(skip(state))]
async fn rename(State(state): State<AppState>, call: Call<RenamePrepared>) -> Result<(), AppError> {
    let name = name(&call.ask.name)?;
    Ok(state.rename_bible_presentation(call.at, name).await?)
}

#[instrument(skip(state))]
async fn delete(State(state): State<AppState>, call: Call<DeletePrepared>) -> Result<(), AppError> {
    Ok(state.delete_bible_presentation(call.at).await?)
}

#[instrument(skip(state))]
async fn order(State(state): State<AppState>, call: Call<OrderPrepared>) -> Result<(), AppError> {
    Ok(state.reorder_bible_presentations(&call.ask.ids).await?)
}

#[instrument(skip(state))]
async fn archive(
    State(state): State<AppState>,
    call: Call<ArchivePrepared>,
) -> Result<(), AppError> {
    Ok(state.archive_bible_presentation(call.at).await?)
}

#[instrument(skip(state))]
async fn restore(
    State(state): State<AppState>,
    call: Call<RestorePrepared>,
) -> Result<(), AppError> {
    Ok(state.restore_bible_presentation(call.at).await?)
}

/// A limit outside the range, also a saved one, is refused.
#[instrument(skip(state))]
async fn repack(
    State(state): State<AppState>,
    call: Call<RepackPrepared>,
) -> Result<Repacked, AppError> {
    let limit = match call.ask.character_limit {
        Some(limit) => limit,
        None => state.scripture().preferences().await?.character_limit,
    };
    if !CHARACTER_LIMIT_RANGE.contains(&limit) {
        return Err(AppError::unprocessable(format!(
            "characterLimit must be between {} and {}",
            CHARACTER_LIMIT_RANGE.start(),
            CHARACTER_LIMIT_RANGE.end()
        )));
    }
    Ok(state.repack_bible_presentations(limit).await?)
}

/// The NLT and verses a translation lacks are refused by a sermon in its own
/// words.
#[instrument(skip_all)]
async fn append(
    State(state): State<AppState>,
    origin: SermonOrigin,
    call: Call<AppendSlides>,
) -> Result<Prepared, AppError> {
    if call.ask.slides.is_empty() {
        return Err(AppError::bad_request_message("slides cannot be empty"));
    }
    let after = call.ask.after;
    let slides = call.ask.slides.into_iter().map(new_slide);
    let slides = slides.collect::<Result<Vec<_>, _>>()?;
    let longer = state
        .add_bible_slides(call.at, after, slides, &origin)
        .await
        .map_err(sermon_error)?;
    Ok(prepared(&longer))
}

#[instrument(skip(state))]
async fn order_slides(
    State(state): State<AppState>,
    call: Call<OrderSlides>,
) -> Result<Prepared, AppError> {
    let ordered = state
        .reorder_bible_slides(call.at, call.ask.slide_ids)
        .await
        .map_err(sermon_error)?;
    Ok(prepared(&ordered))
}

/// The page edits the texts; which verses the slide holds stays as it was. A
/// sermon's slide takes the main text and computes the rest.
#[instrument(skip_all)]
async fn edit_slide(
    State(state): State<AppState>,
    Call { at, ask }: Call<EditSlide>,
) -> Result<BibleSlide, AppError> {
    let (presentation, slide) = at;
    let stored = state
        .bible_presentation_detail(presentation)
        .await?
        .ok_or_else(|| AppError::not_found("Presentation not found"))?;
    let stored = stored.slides.into_iter().find(|one| one.id == slide);
    let stored = stored.ok_or_else(|| AppError::not_found("Slide not found in presentation"))?;
    let edited = state
        .update_bible_slide(
            presentation,
            slide,
            ask.bible_main,
            ask.bible_main_reference,
            ask.bible_translation,
            ask.bible_translation_reference,
            stored.metadata,
        )
        .await
        .map_err(sermon_error)?;
    Ok(stored_slide(&edited))
}

#[instrument(skip(state))]
async fn delete_slide(
    State(state): State<AppState>,
    call: Call<DeleteSlide>,
) -> Result<Prepared, AppError> {
    let (presentation, slide) = call.at;
    let shorter = state
        .delete_bible_slide(presentation, slide)
        .await
        .map_err(sermon_error)?;
    Ok(prepared(&shorter))
}
