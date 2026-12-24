//! The study page's bookmarks (#915, #951): the server keeps the list, so the
//! phone and the PC show the same one; it answers newest first, each row with
//! the Bible's text of its place and the reader's own one (#1110). A refusal carries the server's Slovak sentence
//! (`ApiError::Refused`).
//!
//! #952: the bookmarks sit in FOLDERS. Every bookmark call names one (`None` =
//! the default folder "Kde som skončil", sent as no `folder` at all); the
//! reader's own folders are `/bible/study/bookmark-folders`.

use serde::{Deserialize, Serialize};

use super::{
    finish_json_refusal, finish_no_content_refusal, get_json_detail, post_json_refusal,
    put_json_refusal, start_keepalive, ApiError,
};

const PATH: &str = "/bible/study/bookmarks";
/// A write that never answers turns into a failure instead of holding the
/// queue, as a sermon's.
const WRITE_TIMEOUT_MS: u32 = 15_000;
const FOLDERS: &str = "/bible/study/bookmark-folders";

/// One stored bookmark: the verses `verse` to `verse_end` (the same for one).
/// `book` = the translation's own name of the book; `text` = the Bible's text of
/// the place, from `text_translation`; `edited` = the reader's own text of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: i64,
    pub name: String,
    pub translation: String,
    pub book_code: String,
    pub book: String,
    pub chapter: u16,
    pub verse: u16,
    pub verse_end: u16,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub text_translation: Option<String>,
    /// The nearest verses before and after the place: it grows by them.
    #[serde(default)]
    pub verse_before: Option<u16>,
    #[serde(default)]
    pub verse_after: Option<u16>,
    #[serde(default)]
    pub edited: Option<String>,
}

impl Bookmark {
    pub fn verses(&self) -> (u16, u16) {
        (self.verse, self.verse_end)
    }

    /// What the reader sees: their own text, else the Bible's.
    pub fn shown(&self) -> &str {
        self.edited
            .as_deref()
            .or(self.text.as_deref())
            .unwrap_or_default()
    }
}

/// One of the reader's own folders; `count` = its bookmarks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    pub count: usize,
}

/// The reader's folders, and how many bookmarks the default one holds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderList {
    pub default_count: usize,
    pub folders: Vec<Folder>,
}

/// A place of a translation, as a write names it, with the reader's own text
/// of it (Späť brings a rewritten one back).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkPlace {
    pub translation: String,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    pub verse_end: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edited: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateBody<'a> {
    name: &'a str,
    #[serde(flatten)]
    place: &'a BookmarkPlace,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<i64>,
}

#[derive(Serialize)]
struct Ids {
    ids: [i64; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<i64>,
}

#[derive(Serialize)]
struct TextBody<'a> {
    id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<i64>,
    text: Option<&'a str>,
}

#[derive(Serialize)]
struct ExtendBody {
    id: i64,
    side: Side,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<i64>,
}

#[derive(Serialize)]
struct Name<'a> {
    name: &'a str,
}

#[derive(Serialize)]
struct Id {
    id: i64,
}

/// A deleted bookmark and where it stood (top-first), for Späť.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Deleted {
    pub bookmark: Bookmark,
    pub index: usize,
}

/// The list's path: `?folder=<id>` for one of the reader's folders.
pub fn list_path(folder: Option<i64>) -> String {
    match folder {
        Some(id) => format!("{PATH}?folder={id}"),
        None => PATH.to_string(),
    }
}

pub async fn list(folder: Option<i64>) -> Result<Vec<Bookmark>, ApiError> {
    get_json_detail(&list_path(folder)).await
}

/// A new bookmark on top of the folder's list, or at `index` (top-first).
pub async fn create(
    folder: Option<i64>,
    name: &str,
    place: &BookmarkPlace,
    index: Option<usize>,
) -> Result<Bookmark, ApiError> {
    let body = CreateBody {
        name,
        place,
        index,
        folder,
    };
    finish_json_refusal(start_keepalive("POST", PATH, &body, WRITE_TIMEOUT_MS)).await
}

/// The reader's own text of a place; `None` = the Bible's again. Handed to the
/// browser before this returns, and finished after the page closed too.
pub fn start_text(
    folder: Option<i64>,
    id: i64,
    text: Option<&str>,
) -> Result<js_sys::Promise, ApiError> {
    let body = TextBody { id, folder, text };
    start_keepalive("PUT", &format!("{PATH}/text"), &body, WRITE_TIMEOUT_MS)
}

/// The answer of [`start_text`].
pub async fn text_stored(started: Result<js_sys::Promise, ApiError>) -> Result<(), ApiError> {
    finish_no_content_refusal(started).await
}

/// Which side of a place gets one more verse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Before,
    After,
}

/// The nearest verse on a side joins the place and its stored text.
pub async fn extend(folder: Option<i64>, id: i64, side: Side) -> Result<Bookmark, ApiError> {
    let path = format!("{PATH}/extend");
    let body = ExtendBody { id, side, folder };
    finish_json_refusal(start_keepalive("POST", &path, &body, WRITE_TIMEOUT_MS)).await
}

/// One bookmark gone; answered with its old index. `None` = it was not there.
pub async fn delete(folder: Option<i64>, id: i64) -> Result<Option<Deleted>, ApiError> {
    let body = Ids { ids: [id], folder };
    let path = format!("{PATH}/delete");
    let gone: Vec<Deleted> =
        finish_json_refusal(start_keepalive("POST", &path, &body, WRITE_TIMEOUT_MS)).await?;
    Ok(gone.into_iter().next())
}

/// The reader's own folders, in their order.
pub async fn folders() -> Result<FolderList, ApiError> {
    get_json_detail(FOLDERS).await
}

/// A new folder at the end of the list.
pub async fn create_folder(name: &str) -> Result<Folder, ApiError> {
    post_json_refusal(FOLDERS, &Name { name }).await
}

pub async fn rename_folder(id: i64, name: &str) -> Result<Folder, ApiError> {
    put_json_refusal(&format!("{FOLDERS}/{id}"), &Name { name }).await
}

/// The folder and every bookmark in it; answered with the folder as it was.
pub async fn delete_folder(id: i64) -> Result<Folder, ApiError> {
    post_json_refusal(&format!("{FOLDERS}/delete"), &Id { id }).await
}
