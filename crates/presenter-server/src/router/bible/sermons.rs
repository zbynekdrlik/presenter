//! The sermons (#851). The reads come first; a write names the revision its
//! page has seen and answers the whole sermon. [`sermon_error`] is the ONE
//! place a sermon handler turns an error into a response.

use axum::extract::State;
use axum::Router;
use presenter_api::bible::sermons::{
    AddPassage, AddSermon, ChangePlace, DeleteSermon, EditSermon, Identity, ListSermons,
    ReadIdentity, ReadSermon, ReadTodaysSermons, RemakeSlides, Sermon, SermonPlace, SermonRow,
    SermonSlide, Sermons, WriteSermon,
};
use tracing::instrument;

use super::super::access_identity::AccessEmail;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::sermons::{
    local_today, SermonDetail, SermonOrigin, SermonPatch, SermonPlaceView, SermonRefusal,
    SermonSlideView, VerseRange,
};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListSermons, list)
        .serve(AddSermon, add)
        .serve(ReadTodaysSermons, todays)
        .serve(ReadSermon, read)
        .serve(EditSermon, edit)
        .serve(DeleteSermon, delete)
        .serve(WriteSermon, write)
        .serve(AddPassage, add_passage)
        .serve(ChangePlace, change_place)
        .serve(RemakeSlides, remake_slides)
        .serve(ReadIdentity, identity)
}

/// A refused sermon request (spec §12, logged at WARN): `SermonRefusal` → 422
/// with its Slovak message, everything else through the central mapping.
pub(crate) fn sermon_error(err: anyhow::Error) -> AppError {
    tracing::warn!(
        target: "presenter::bible::sermon",
        error = %err,
        "sermon request refused"
    );
    match err.downcast_ref::<SermonRefusal>() {
        Some(refusal) => AppError::unprocessable(refusal.0.clone()),
        None => AppError::from(err),
    }
}

fn place(view: SermonPlaceView) -> SermonPlace {
    let (verse_start, verse_end) = view.place.verses;
    SermonPlace {
        label: view.label,
        translation: view.translation,
        book_code: view.place.book_code.to_string(),
        chapter: view.place.chapter,
        verse_start,
        verse_end,
        verse_before: view.verse_before,
        verse_after: view.verse_after,
        bible_text: view.bible_text,
    }
}

fn slide(view: SermonSlideView) -> SermonSlide {
    SermonSlide {
        id: view.slide.id,
        place: view.place,
        main_text: view.slide.main.value().to_string(),
        main_reference: view.slide.main_reference,
        secondary_text: view.slide.secondary.value().to_string(),
        secondary_reference: view.slide.secondary_reference,
    }
}

fn whole(detail: SermonDetail) -> Sermon {
    let stored = detail.sermon;
    Sermon {
        id: stored.id,
        title: stored.title,
        service_date: stored.service_date,
        author_email: stored.author_email,
        default_translation: stored.default_translation_code,
        secondary_translation: stored.secondary_translation_code,
        revision: stored.revision,
        text: stored.text,
        places: detail.places.into_iter().map(place).collect(),
        slides: detail.slides.into_iter().map(slide).collect(),
        warnings: detail.warnings,
        secondary_missing: detail.secondary_missing,
    }
}

/// What a write answers.
fn answer(written: anyhow::Result<SermonDetail>) -> Result<Sermon, AppError> {
    written.map(whole).map_err(sermon_error)
}

#[instrument(skip_all)]
async fn list(State(state): State<AppState>, _: Call<ListSermons>) -> Result<Sermons, AppError> {
    let list = state.list_sermons(local_today()).await;
    let list = list.map_err(sermon_error)?;
    let rows = list.sermons.into_iter().map(|row| SermonRow {
        id: row.id,
        title: row.title,
        service_date: row.service_date,
        author_email: row.author_email,
        place_count: row.place_count,
        slide_count: row.slide_count,
        updated_at: row.updated_at,
        revision: row.revision,
    });
    Ok(Sermons {
        today: list.today,
        default_service_date: list.default_service_date,
        sermons: rows.collect(),
    })
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { ask, .. }: Call<AddSermon>,
) -> Result<Sermon, AppError> {
    answer(state.create_sermon(ask, local_today(), &origin).await)
}

#[instrument(skip_all)]
async fn todays(
    State(state): State<AppState>,
    _: Call<ReadTodaysSermons>,
) -> Result<Vec<Sermon>, AppError> {
    let sermons = state.sermons_on(local_today()).await;
    let sermons = sermons.map_err(sermon_error)?;
    Ok(sermons.into_iter().map(whole).collect())
}

#[instrument(skip_all)]
async fn read(State(state): State<AppState>, call: Call<ReadSermon>) -> Result<Sermon, AppError> {
    let sermon = state.sermon_detail(call.at).await.map_err(sermon_error)?;
    let sermon = sermon.ok_or_else(|| AppError::not_found("sermon not found"))?;
    Ok(whole(sermon))
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<EditSermon>,
) -> Result<Sermon, AppError> {
    let patch = SermonPatch {
        title: ask.title,
        service_date: ask.service_date,
        secondary_translation: ask.secondary_translation,
    };
    let revision = ask.expected_revision;
    answer(state.update_sermon(at, revision, patch, &origin).await)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    origin: SermonOrigin,
    call: Call<DeleteSermon>,
) -> Result<(), AppError> {
    let deleted = state.delete_sermon(call.at, &origin).await;
    deleted.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn write(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<WriteSermon>,
) -> Result<Sermon, AppError> {
    let written = state
        .write_sermon_text(at, ask.expected_revision, &ask.text, &origin)
        .await;
    answer(written)
}

#[instrument(skip_all)]
async fn add_passage(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<AddPassage>,
) -> Result<Sermon, AppError> {
    let passage = ask.passage;
    let range = VerseRange {
        translation: passage.translation,
        book_code: passage.book_code,
        chapter: passage.chapter,
        verse_start: passage.verse_start,
        verse_end: passage.verse_end,
    };
    let (revision, text) = (ask.expected_revision, passage.text.as_deref());
    let longer = state
        .add_sermon_passage(at, revision, &range, text, &origin)
        .await;
    answer(longer)
}

#[instrument(skip_all)]
async fn change_place(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<ChangePlace>,
) -> Result<Sermon, AppError> {
    let (sermon, place) = at;
    let changed = state
        .change_sermon_place(sermon, place, ask.expected_revision, &ask.change, &origin)
        .await;
    answer(changed)
}

#[instrument(skip_all)]
async fn remake_slides(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<RemakeSlides>,
) -> Result<Sermon, AppError> {
    let revision = ask.expected_revision;
    answer(state.regenerate_sermon(at, revision, &origin).await)
}

#[instrument(skip_all)]
async fn identity(
    AccessEmail(email): AccessEmail,
    _: Call<ReadIdentity>,
) -> Result<Identity, AppError> {
    Ok(Identity { email })
}

#[cfg(test)]
mod tests;
