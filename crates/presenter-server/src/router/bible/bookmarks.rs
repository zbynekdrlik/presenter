//! The study page's bookmarks (#915, #951): `GET|POST /bible/study/bookmarks`
//! (the list newest first, each row with the Bible's `text` of its place and
//! the reader's own `edited` one), `PUT /bible/study/bookmarks/text` (that
//! text, #1110), `POST /bible/study/bookmarks/extend` (one more verse before or
//! after) and `POST /bible/study/bookmarks/delete`. JSON camelCase. The list is the
//! caller's: the reader's e-mail (`AccessEmail`: a verified Access login or a
//! remembered device), nobody = the shared list. An id of another list answers 404, never its row.
//!
//! #952: every one of them names a FOLDER — `?folder=<id>` on the list, a
//! `folder` field in a write's body; absent = the default folder "Kde som
//! skončil". A folder of another reader is 404. The folders themselves are
//! `bookmark_folders.rs`.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use presenter_core::bible::running_text::Side;
use serde::{Deserialize, Serialize};
use tracing::instrument;

use super::super::access_identity::AccessEmail;
use super::super::AppError;
use crate::state::study_bookmarks::{BookmarkRefusal, PlaceRequest, StudyBookmark};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .merge(super::bookmark_folders::routes())
        .route(
            "/bible/study/bookmarks",
            get(list_bookmarks).post(create_bookmark),
        )
        .route("/bible/study/bookmarks/text", put(set_text))
        .route("/bible/study/bookmarks/extend", post(extend_bookmark))
        .route("/bible/study/bookmarks/delete", post(delete_bookmarks))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BookmarkDto {
    id: i64,
    name: String,
    translation: String,
    book_code: String,
    /// The translation's own name of the book.
    book: String,
    chapter: u16,
    verse: u16,
    verse_end: u16,
    updated_at: String,
    /// The Bible's text of the place: the bookmark's translation, else the main
    /// one (`textTranslation` says which); `null` in the answer of an add or a
    /// delete, or when neither has the place.
    text: Option<String>,
    text_translation: Option<String>,
    /// The chapter's last verse in that translation.
    last_verse: Option<u16>,
    /// The text as the reader rewrote it; `null` = the Bible's.
    edited: Option<String>,
}

impl From<StudyBookmark> for BookmarkDto {
    fn from(bookmark: StudyBookmark) -> Self {
        Self {
            id: bookmark.id,
            name: bookmark.name,
            translation: bookmark.translation,
            book_code: bookmark.book_code,
            book: bookmark.book,
            chapter: bookmark.chapter,
            verse: bookmark.verse,
            verse_end: bookmark.verse_end,
            updated_at: bookmark.updated_at,
            text: bookmark.text,
            text_translation: bookmark.text_translation,
            last_verse: bookmark.last_verse,
            edited: bookmark.edited,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeletedDto {
    bookmark: BookmarkDto,
    /// Where it stood in the list (top-first): Späť puts it back there.
    index: usize,
}

/// A write's ids in a folder (`None` = the default folder).
#[derive(Debug, Deserialize)]
struct IdsBody {
    ids: Vec<i64>,
    #[serde(default)]
    folder: Option<i64>,
}

/// `?folder=<id>` of the list; none = the default folder.
#[derive(Debug, Deserialize)]
struct FolderQuery {
    #[serde(default)]
    folder: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceBody {
    translation: String,
    book_code: String,
    chapter: u16,
    verse: u16,
    #[serde(default)]
    verse_end: Option<u16>,
    #[serde(default)]
    edited: Option<String>,
}

impl From<PlaceBody> for PlaceRequest {
    fn from(body: PlaceBody) -> Self {
        Self {
            translation: body.translation,
            book_code: body.book_code,
            chapter: body.chapter,
            verse: body.verse,
            verse_end: body.verse_end,
            edited: body.edited,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBody {
    name: String,
    #[serde(flatten)]
    place: PlaceBody,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    folder: Option<i64>,
}

/// `text: null` = the Bible's text again.
#[derive(Debug, Deserialize)]
struct TextBody {
    id: i64,
    #[serde(default)]
    folder: Option<i64>,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SideBody {
    Before,
    After,
}

/// One more verse; `text` = the reader's text on the screen now, if rewritten.
#[derive(Debug, Deserialize)]
struct ExtendBody {
    id: i64,
    side: SideBody,
    #[serde(default)]
    folder: Option<i64>,
    #[serde(default)]
    text: Option<String>,
}

/// `BookmarkRefusal` → 422 with its Slovak message; everything else through the
/// central mapping (an unknown id is the repository's `NotFound` → 404).
pub(super) fn bookmark_error(err: anyhow::Error) -> AppError {
    tracing::warn!(
        target: "presenter::bible::bookmark",
        error = %err,
        "bookmark request refused"
    );
    match err.downcast_ref::<BookmarkRefusal>() {
        Some(refusal) => AppError::unprocessable(refusal.0.clone()),
        None => AppError::from(err),
    }
}

#[instrument(skip_all)]
async fn list_bookmarks(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Query(query): Query<FolderQuery>,
) -> Result<Json<Vec<BookmarkDto>>, AppError> {
    let list = state
        .list_study_bookmarks(owner.as_deref(), query.folder)
        .await
        .map_err(bookmark_error)?;
    Ok(Json(list.into_iter().map(BookmarkDto::from).collect()))
}

#[instrument(skip_all)]
async fn create_bookmark(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Json(body): Json<CreateBody>,
) -> Result<Json<BookmarkDto>, AppError> {
    let place = PlaceRequest::from(body.place);
    let made = state
        .create_study_bookmark(
            owner.as_deref(),
            body.folder,
            &body.name,
            &place,
            body.index,
        )
        .await
        .map_err(bookmark_error)?;
    Ok(Json(made.into()))
}

#[instrument(skip_all)]
async fn set_text(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Json(body): Json<TextBody>,
) -> Result<StatusCode, AppError> {
    state
        .set_study_bookmark_text(owner.as_deref(), body.folder, body.id, body.text.as_deref())
        .await
        .map_err(bookmark_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[instrument(skip_all)]
async fn extend_bookmark(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Json(body): Json<ExtendBody>,
) -> Result<Json<BookmarkDto>, AppError> {
    let side = match body.side {
        SideBody::Before => Side::Before,
        SideBody::After => Side::After,
    };
    let grown = state
        .extend_study_bookmark(
            owner.as_deref(),
            body.folder,
            body.id,
            side,
            body.text.as_deref(),
        )
        .await
        .map_err(bookmark_error)?;
    Ok(Json(grown.into()))
}

#[instrument(skip_all)]
async fn delete_bookmarks(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Json(body): Json<IdsBody>,
) -> Result<Json<Vec<DeletedDto>>, AppError> {
    let deleted = state
        .delete_study_bookmarks(owner.as_deref(), body.folder, &body.ids)
        .await
        .map_err(bookmark_error)?;
    Ok(Json(
        deleted
            .into_iter()
            .map(|(bookmark, index)| DeletedDto {
                bookmark: bookmark.into(),
                index,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests;
