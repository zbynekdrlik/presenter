//! One song: made, read, renamed, copied, thrown away and brought back.

use axum::extract::State;
use axum::Router;
use presenter_api::library::songs::{
    AddSong, AddedSong, CopySong, DeleteSong, ImportSong, ListTrashedSongs, NewSlide, ReadSong,
    RenameSong, RestoreSong, Song, TrashedSong,
};
use presenter_core::missing;
use presenter_core::{Slide, SlideContent, SlideGroup, SlideText};
use tracing::instrument;

use super::super::app_error::{typed_name, AppError};
use super::super::contract::{Call, Reply, Serve, Upload};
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

fn slide(order: usize, sent: &NewSlide) -> Result<Slide, AppError> {
    let text =
        |sent: &str| SlideText::new(sent).map_err(|err| AppError::bad_request(err.to_string()));
    let content = SlideContent::new(
        text(&sent.main)?,
        text(sent.translation.as_deref().unwrap_or_default())?,
        text(sent.stage.as_deref().unwrap_or_default())?,
        sent.group
            .as_deref()
            .filter(|group| !group.is_empty())
            .map(SlideGroup::new),
    );
    let order = u32::try_from(order).map_err(|err| AppError::fault(&err.into()))?;
    Ok(Slide::new(order, content))
}

#[instrument(skip_all)]
async fn read(State(state): State<AppState>, call: Call<ReadSong>) -> Result<Song, AppError> {
    let found = state.songbook().songs.read(call.at).await?;
    found.ok_or_else(|| AppError::not_found(missing::SONG))
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { at, ask }: Call<AddSong>,
) -> Result<AddedSong, AppError> {
    let name = typed_name(&ask.name)?;
    let slides = ask.slides.filter(|slides| !slides.is_empty());
    let slides = slides.map(|sent| {
        let slides = sent.iter().enumerate();
        slides.map(|(order, one)| slide(order, one)).collect()
    });
    let slides: Option<Vec<Slide>> = slides.transpose()?;
    Ok(state.songbook().songs.add(at, name, slides).await?)
}

#[instrument(skip_all)]
async fn import(
    State(state): State<AppState>,
    Upload { at, bytes, .. }: Upload<ImportSong>,
) -> Result<AddedSong, AppError> {
    let file = presenter_importer::load_presentation_from_bytes(&bytes);
    let file = file.map_err(|err| {
        AppError::bad_request("Súbor sa nedá prečítať ako pieseň z ProPresentera")
            .because(format!("{err:#}"))
    })?;
    let name = file.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Pieseň v súbore nemá názov"));
    }
    let slides = Some(file.slides);
    Ok(state.songbook().songs.add(at, name, slides).await?)
}

#[instrument(skip_all)]
async fn rename(State(state): State<AppState>, call: Call<RenameSong>) -> Result<(), AppError> {
    let name = typed_name(&call.ask.name)?;
    Ok(state.songbook().songs.rename(call.at, name).await?)
}

#[instrument(skip_all)]
async fn copy(
    State(state): State<AppState>,
    Call { at, ask }: Call<CopySong>,
) -> Result<Reply<Song>, AppError> {
    let songs = &state.songbook().songs;
    let copy = songs.copy(at, ask.target_library_id).await?;
    Ok(Reply::created(copy))
}

#[instrument(skip_all)]
async fn delete(State(state): State<AppState>, call: Call<DeleteSong>) -> Result<(), AppError> {
    Ok(state.songbook().songs.delete(call.at).await?)
}

#[instrument(skip_all)]
async fn list_trashed(
    State(state): State<AppState>,
    _: Call<ListTrashedSongs>,
) -> Result<Vec<TrashedSong>, AppError> {
    Ok(state.songbook().songs.in_the_bin().await?)
}

#[instrument(skip_all)]
async fn restore(State(state): State<AppState>, call: Call<RestoreSong>) -> Result<(), AppError> {
    Ok(state.songbook().songs.restore(call.at).await?)
}
