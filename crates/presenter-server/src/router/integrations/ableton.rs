//! Ableton: the notes that switch the slides and the song AbleSet plays.

use axum::extract::State;
use axum::Router;
use presenter_api::devices::ableton::{
    FollowSong, OscStatusSnapshot, ReadAbleSet, ReadLastNote, ReadNotes, ReadSongPlayed,
    SetAbleSet, SetNotes,
};
use presenter_core::{
    AbleSetSettings, AbleSetSettingsValidationError, AbleSetStatusSnapshot, OscSettings,
    OscSettingsValidationError,
};
use presenter_persistence::SettingsAuditSource;
use tracing::instrument;

use crate::router::client::ClientIp;
use crate::router::contract::{Call, Serve};
use crate::router::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadNotes, notes)
        .serve(SetNotes, set_notes)
        .serve(ReadLastNote, last_note)
        .serve(ReadAbleSet, ableset)
        .serve(SetAbleSet, set_ableset)
        .serve(ReadSongPlayed, song_played)
        .serve(FollowSong, follow_song)
}

#[instrument(skip_all)]
async fn notes(State(state): State<AppState>, _: Call<ReadNotes>) -> Result<OscSettings, AppError> {
    Ok(state.osc_settings().await?)
}

#[instrument(skip_all)]
async fn set_notes(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<SetNotes>,
) -> Result<OscSettings, AppError> {
    state
        .update_osc_settings(ask, SettingsAuditSource::HttpSetter, &actor)
        .await
        .map_err(AppError::by_rule::<OscSettingsValidationError>)
}

#[instrument(skip_all)]
async fn last_note(
    State(state): State<AppState>,
    _: Call<ReadLastNote>,
) -> Result<OscStatusSnapshot, AppError> {
    Ok(state.osc_status_snapshot().await)
}

#[instrument(skip_all)]
async fn ableset(
    State(state): State<AppState>,
    _: Call<ReadAbleSet>,
) -> Result<AbleSetSettings, AppError> {
    Ok(state.ableset_settings().await?)
}

#[instrument(skip_all)]
async fn set_ableset(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<SetAbleSet>,
) -> Result<AbleSetSettings, AppError> {
    state
        .update_ableset_settings(ask, SettingsAuditSource::HttpSetter, &actor)
        .await
        .map_err(AppError::by_rule::<AbleSetSettingsValidationError>)
}

#[instrument(skip_all)]
async fn song_played(
    State(state): State<AppState>,
    _: Call<ReadSongPlayed>,
) -> Result<AbleSetStatusSnapshot, AppError> {
    Ok(state.ableset_status_snapshot().await)
}

#[instrument(skip_all)]
async fn follow_song(
    State(state): State<AppState>,
    Call { ask, .. }: Call<FollowSong>,
) -> Result<AbleSetStatusSnapshot, AppError> {
    Ok(state.set_ableset_follow(ask.enabled).await)
}
