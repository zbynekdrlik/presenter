//! The sermons (#851). The reads come first; a write names the revision its
//! page has seen and answers the whole sermon. [`sermon_error`] is the ONE
//! place a sermon handler turns an error into a response.

use axum::extract::State;
use axum::Router;
use presenter_api::bible::sermons::{
    AddItem, AddSermon, DeleteItem, DeleteSermon, EditItem, EditSermon, ExtendItem, Identity,
    ListSermons, OrderItems, ReadIdentity, ReadSermon, ReadTodaysSermons, RemakeSlides, Sermon,
    SermonItem, SermonRow, SermonSlide, Sermons, WriteItem,
};
use tracing::instrument;

use super::super::access_identity::AccessEmail;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::sermons::{
    local_today, ItemRange, SermonDetail, SermonItemView, SermonOrigin, SermonPatch, SermonRefusal,
    SermonSlideView,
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
        .serve(AddItem, add_item)
        .serve(OrderItems, order_items)
        .serve(EditItem, edit_item)
        .serve(DeleteItem, delete_item)
        .serve(WriteItem, write_item)
        .serve(ExtendItem, extend_item)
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

fn item(order: usize, view: SermonItemView) -> SermonItem {
    let stored = view.record;
    SermonItem {
        id: stored.id,
        order,
        translation: stored.translation_code,
        book_code: stored.book_code,
        book_number: stored.book_number,
        book: stored.book_name,
        chapter: stored.chapter,
        verse_start: stored.verse_start,
        verse_end: stored.verse_end,
        source: stored.source,
        edited: stored.edited,
        verse_before: view.verse_before,
        verse_after: view.verse_after,
        label: view.label,
        rendered_text: view.rendered_text,
        source_changed: view.source_changed,
        slide_ids: view.slide_ids,
    }
}

fn slide(view: SermonSlideView) -> SermonSlide {
    SermonSlide {
        id: view.slide.id,
        item_id: view.item_id,
        main_text: view.slide.main.value().to_string(),
        main_reference: view.slide.main_reference,
        secondary_text: view.slide.secondary.value().to_string(),
        secondary_reference: view.slide.secondary_reference,
    }
}

fn whole(detail: SermonDetail) -> Sermon {
    let stored = detail.sermon;
    let items = detail.items.into_iter().enumerate();
    Sermon {
        id: stored.id,
        title: stored.title,
        service_date: stored.service_date,
        author_email: stored.author_email,
        default_translation: stored.default_translation_code,
        secondary_translation: stored.secondary_translation_code,
        revision: stored.revision,
        items: items.map(|(order, one)| item(order, one)).collect(),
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
        item_count: row.item_count,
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
async fn add_item(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<AddItem>,
) -> Result<Sermon, AppError> {
    let passage = ask.passage;
    let range = ItemRange {
        translation: passage.translation,
        book_code: passage.book_code,
        chapter: passage.chapter,
        verse_start: passage.verse_start,
        verse_end: passage.verse_end,
    };
    let (revision, text) = (ask.expected_revision, passage.text.as_deref());
    let longer = state
        .add_sermon_item(at, revision, ask.position, &range, text, &origin)
        .await;
    answer(longer)
}

#[instrument(skip_all)]
async fn order_items(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<OrderItems>,
) -> Result<Sermon, AppError> {
    let ordered = state
        .reorder_sermon_items(at, ask.expected_revision, &ask.item_ids, &origin)
        .await;
    answer(ordered)
}

#[instrument(skip_all)]
async fn edit_item(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<EditItem>,
) -> Result<Sermon, AppError> {
    let (sermon, item) = at;
    let revision = ask.expected_revision;
    let edited = if ask.refresh_source {
        state
            .refresh_sermon_item_source(sermon, item, revision, &origin)
            .await
    } else {
        let translation = ask.translation.ok_or_else(|| {
            AppError::bad_request_message("translation or refreshSource is required")
        })?;
        state
            .change_sermon_item_translation(sermon, item, revision, &translation, &origin)
            .await
    };
    answer(edited)
}

#[instrument(skip_all)]
async fn delete_item(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<DeleteItem>,
) -> Result<Sermon, AppError> {
    let (sermon, item) = at;
    let shorter = state
        .delete_sermon_item(sermon, item, ask.expected_revision, &origin)
        .await;
    answer(shorter)
}

#[instrument(skip_all)]
async fn write_item(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<WriteItem>,
) -> Result<Sermon, AppError> {
    let (sermon, item) = at;
    let (revision, text) = (ask.expected_revision, ask.text.as_deref());
    let written = state
        .set_sermon_item_text(sermon, item, revision, text, &origin)
        .await;
    answer(written)
}

#[instrument(skip_all)]
async fn extend_item(
    State(state): State<AppState>,
    origin: SermonOrigin,
    Call { at, ask }: Call<ExtendItem>,
) -> Result<Sermon, AppError> {
    let (sermon, item) = at;
    let longer = state
        .extend_sermon_item(sermon, item, ask.expected_revision, ask.side, &origin)
        .await;
    answer(longer)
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
