//! One song: made, read, renamed, copied, thrown away and brought back.

use axum::extract::State;
use axum::Router;
use presenter_api::library::songs::{
    AddSong, AddedSong, CopySong, DeleteSong, ImportSong, ListTrashedSongs, NewSlide, ReadSong,
    RenameSong, RestoreSong, Song, TrashedSong,
};
use presenter_core::{LibraryId, Presentation, Slide, SlideContent, SlideGroup, SlideText};
use tracing::instrument;

use super::super::contract::{Call, Reply, Serve, Upload};
use super::super::AppError;
use super::name;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadSong, read)
        .serve(AddSong, add)
        .serve(ImportSong, import)
        .serve(RenameSong, rename)
        .serve(CopySong, copy)
        .serve(DeleteSong, delete)
        .serve(ListTrashedSongs, list_trashed)
        .serve(RestoreSong, restore)
}

fn song((library_id, library_name, presentation): (LibraryId, String, Presentation)) -> Song {
    Song {
        library_id,
        library_name,
        presentation,
    }
}

fn slide(order: usize, sent: &NewSlide) -> Result<Slide, AppError> {
    let text = |sent: &str| SlideText::new(sent).map_err(AppError::bad_request);
    let content = SlideContent::new(
        text(&sent.main)?,
        text(sent.translation.as_deref().unwrap_or_default())?,
        text(sent.stage.as_deref().unwrap_or_default())?,
        sent.group
            .as_deref()
            .filter(|group| !group.is_empty())
            .map(SlideGroup::new),
    );
    let order = u32::try_from(order).map_err(AppError::bad_request)?;
    Ok(Slide::new(order, content))
}

#[instrument(skip_all)]
async fn read(State(state): State<AppState>, call: Call<ReadSong>) -> Result<Song, AppError> {
    let found = state.presentation_detail(call.at).await?;
    let missing = || AppError::not_found(format!("presentation {} not found", call.at));
    found.map(song).ok_or_else(missing)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { at, ask }: Call<AddSong>,
) -> Result<AddedSong, AppError> {
    let name = name(&ask.name)?;
    let slides = ask.slides.filter(|slides| !slides.is_empty());
    let slides = slides.map(|sent| {
        let slides = sent.iter().enumerate();
        slides.map(|(order, one)| slide(order, one)).collect()
    });
    let slides: Option<Vec<Slide>> = slides.transpose()?;
    added(&state, at, name, slides.as_deref()).await
}

#[instrument(skip_all)]
async fn import(
    State(state): State<AppState>,
    Upload { at, bytes, .. }: Upload<ImportSong>,
) -> Result<AddedSong, AppError> {
    let file = presenter_importer::load_presentation_from_bytes(&bytes);
    let file = file.map_err(AppError::bad_request)?;
    let name = file.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request_message(
            "imported presentation has no name",
        ));
    }
    added(&state, at, name, Some(&file.slides)).await
}

async fn added(
    state: &AppState,
    library: LibraryId,
    name: &str,
    slides: Option<&[Slide]>,
) -> Result<AddedSong, AppError> {
    let (library_id, _, presentation, library_summary) =
        state.create_presentation(library, name, slides).await?;
    Ok(AddedSong {
        library_id,
        presentation,
        library_summary,
    })
}

#[instrument(skip_all)]
async fn rename(State(state): State<AppState>, call: Call<RenameSong>) -> Result<(), AppError> {
    let name = name(&call.ask.name)?;
    Ok(state.rename_presentation(call.at, name).await?)
}

#[instrument(skip_all)]
async fn copy(
    State(state): State<AppState>,
    Call { at, ask }: Call<CopySong>,
) -> Result<Reply<Song>, AppError> {
    let copy = state.copy_presentation(at, ask.target_library_id).await?;
    Ok(Reply::created(song(copy)))
}

#[instrument(skip_all)]
async fn delete(State(state): State<AppState>, call: Call<DeleteSong>) -> Result<(), AppError> {
    Ok(state.delete_presentation(call.at).await?)
}

#[instrument(skip_all)]
async fn list_trashed(
    State(state): State<AppState>,
    _: Call<ListTrashedSongs>,
) -> Result<Vec<TrashedSong>, AppError> {
    let rows = state.repository().list_trashed_presentations().await?;
    let rows = rows.into_iter().map(|row| TrashedSong {
        id: row.id,
        sync_id: row.sync_id,
        name: row.name,
        library_name: row.library_name,
        deleted_at: row.deleted_at,
    });
    Ok(rows.collect())
}

#[instrument(skip_all)]
async fn restore(State(state): State<AppState>, call: Call<RestoreSong>) -> Result<(), AppError> {
    Ok(state.restore_presentation(call.at).await?)
}
