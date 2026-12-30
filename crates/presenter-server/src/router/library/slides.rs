//! The slides of a song and the stage layout a slide switches to (#515).

use std::collections::HashMap;

use axum::extract::State;
use axum::Router;
use presenter_api::library::slides::{
    AddSlide, DeleteSlide, DuplicateSlide, EditSlide, OrderSlides, PasteSlides, ReadGroupColors,
    ReadSlideLayouts, SetSlideLayout, SlideTexts,
};
use presenter_core::missing;
use presenter_core::{Slide, SlideId};
use presenter_library::Edit;
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(AddSlide, add)
        .serve(EditSlide, edit)
        .serve(DuplicateSlide, duplicate)
        .serve(DeleteSlide, delete)
        .serve(OrderSlides, order)
        .serve(PasteSlides, paste)
        .serve(SetSlideLayout, set_layout)
        .serve(ReadSlideLayouts, layouts)
        .serve(ReadGroupColors, group_colors)
}

#[instrument(skip_all)]
async fn add(State(state): State<AppState>, call: Call<AddSlide>) -> Result<Vec<Slide>, AppError> {
    let edit = Edit::Add {
        at: call.ask.position,
        texts: SlideTexts::default(),
    };
    Ok(state.songbook().slides.edit(call.at, edit).await?)
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at, ask }: Call<EditSlide>,
) -> Result<Slide, AppError> {
    let (song, slide) = at;
    let edit = Edit::Write { slide, texts: ask };
    let slides = state.songbook().slides.edit(song, edit).await?;
    let written = slides.into_iter().find(|one| one.id == slide);
    written.ok_or_else(|| AppError::not_found(missing::SLIDE))
}

#[instrument(skip_all)]
async fn duplicate(
    State(state): State<AppState>,
    call: Call<DuplicateSlide>,
) -> Result<Vec<Slide>, AppError> {
    let (song, slide) = call.at;
    Ok(state
        .songbook()
        .slides
        .edit(song, Edit::Duplicate(slide))
        .await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    call: Call<DeleteSlide>,
) -> Result<Vec<Slide>, AppError> {
    let (song, slide) = call.at;
    Ok(state
        .songbook()
        .slides
        .edit(song, Edit::Delete(slide))
        .await?)
}

#[instrument(skip_all)]
async fn order(
    State(state): State<AppState>,
    call: Call<OrderSlides>,
) -> Result<Vec<Slide>, AppError> {
    let edit = Edit::Order(call.ask.slide_ids);
    Ok(state.songbook().slides.edit(call.at, edit).await?)
}

#[instrument(skip_all)]
async fn paste(
    State(state): State<AppState>,
    Call { at, ask }: Call<PasteSlides>,
) -> Result<Vec<Slide>, AppError> {
    let edit = Edit::Paste {
        slides: ask.slide_ids,
        before: ask.anchor_slide_id,
    };
    Ok(state.songbook().slides.edit(at, edit).await?)
}

#[instrument(skip_all)]
async fn set_layout(
    State(state): State<AppState>,
    Call { at, ask }: Call<SetSlideLayout>,
) -> Result<(), AppError> {
    let (song, slide) = at;
    let code = ask.layout_code.as_deref().map(str::trim);
    let code = code.filter(|code| !code.is_empty());
    Ok(state
        .songbook()
        .slides
        .set_layout(song, slide, code)
        .await?)
}

#[instrument(skip_all)]
async fn layouts(
    State(state): State<AppState>,
    call: Call<ReadSlideLayouts>,
) -> Result<HashMap<SlideId, String>, AppError> {
    Ok(state.songbook().slides.layouts(call.at).await?)
}

#[instrument(skip_all)]
async fn group_colors(
    State(state): State<AppState>,
    _: Call<ReadGroupColors>,
) -> Result<HashMap<String, String>, AppError> {
    Ok(state.songbook().colors.all().await?)
}
