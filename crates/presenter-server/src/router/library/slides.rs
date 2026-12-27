//! The slides of a song and the stage layout a slide switches to (#515).

use std::collections::HashMap;

use axum::extract::State;
use axum::Router;
use presenter_api::library::slides::{
    AddSlide, DeleteSlide, DuplicateSlide, EditSlide, OrderSlides, PasteSlides, ReadGroupColors,
    ReadSlideLayouts, SetSlideLayout,
};
use presenter_core::{Slide, SlideId};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::slides::PasteSlidesError;
use crate::state::stage_display::StageLayoutRefusal;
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
    let position = call.ask.position;
    Ok(state.insert_blank_slide(call.at, position).await?)
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at, ask }: Call<EditSlide>,
) -> Result<Slide, AppError> {
    let (song, slide) = at;
    Ok(state
        .update_slide_content(
            song,
            slide,
            ask.main,
            ask.translation,
            ask.stage,
            ask.group,
            ask.metadata,
        )
        .await?)
}

#[instrument(skip_all)]
async fn duplicate(
    State(state): State<AppState>,
    call: Call<DuplicateSlide>,
) -> Result<Vec<Slide>, AppError> {
    let (song, slide) = call.at;
    Ok(state.duplicate_slide(song, slide).await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    call: Call<DeleteSlide>,
) -> Result<Vec<Slide>, AppError> {
    let (song, slide) = call.at;
    Ok(state.delete_slide(song, slide).await?)
}

#[instrument(skip_all)]
async fn order(
    State(state): State<AppState>,
    call: Call<OrderSlides>,
) -> Result<Vec<Slide>, AppError> {
    Ok(state.reorder_slides(call.at, call.ask.slide_ids).await?)
}

#[instrument(skip_all)]
async fn paste(
    State(state): State<AppState>,
    Call { at, ask }: Call<PasteSlides>,
) -> Result<Vec<Slide>, AppError> {
    let pasted = state.paste_slides(at, ask.slide_ids, ask.anchor_slide_id);
    pasted.await.map_err(|refusal| match refusal {
        PasteSlidesError::UnknownSlides => {
            AppError::unprocessable("one or more slides no longer exist")
        }
        PasteSlidesError::AnchorVanished => {
            AppError::conflict("the paste position no longer exists — refresh and try again")
        }
        PasteSlidesError::Internal(err) => err.into(),
    })
}

#[instrument(skip_all)]
async fn set_layout(
    State(state): State<AppState>,
    Call { at, ask }: Call<SetSlideLayout>,
) -> Result<(), AppError> {
    let (song, slide) = at;
    let code = ask.layout_code.as_deref().map(str::trim);
    let code = code.filter(|code| !code.is_empty());
    let set = state.assign_slide_stage_layout(song, slide, code).await;
    // Only an unknown layout is the page's mistake (#615).
    set.map_err(|err| match err.downcast_ref::<StageLayoutRefusal>() {
        Some(refusal) => AppError::bad_request_message(refusal.to_string()),
        None => err.into(),
    })
}

#[instrument(skip_all)]
async fn layouts(
    State(state): State<AppState>,
    call: Call<ReadSlideLayouts>,
) -> Result<HashMap<SlideId, String>, AppError> {
    Ok(state.slide_stage_layouts(call.at).await?)
}

#[instrument(skip_all)]
async fn group_colors(
    State(state): State<AppState>,
    _: Call<ReadGroupColors>,
) -> Result<HashMap<String, String>, AppError> {
    Ok(state.get_all_group_colors().await)
}
