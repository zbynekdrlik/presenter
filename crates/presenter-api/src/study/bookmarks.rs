//! The reader's bookmarks and their folders (#915, #952, #1110). Whose they are
//! is the login of the request; nobody = the shared list. `folder: None` = the
//! default folder, which is no folder of its own.

pub use presenter_core::bible::running_text::Side;
use serde::{Deserialize, Serialize};

/// What the default folder is called; no folder of the reader's own may take it.
pub const DEFAULT_FOLDER_NAME: &str = "Kde som skončil";

crate::endpoints! {
    /// A folder's bookmarks, the newest first.
    ListBookmarks = Get "/bible/study/bookmarks" (ask: InFolder) => Vec<Bookmark>;
    /// A new one on top, or at `index`.
    AddBookmark = Post "/bible/study/bookmarks" (ask: NewBookmark) => Bookmark;
    /// The reader's own text of the place; `None` = the Bible's again.
    RewriteBookmark = Put "/bible/study/bookmarks/text" (ask: OwnText);
    /// The nearest verse on a side joins the place and its stored text.
    ExtendBookmark = Post "/bible/study/bookmarks/extend" (ask: Extend) => Bookmark;
    /// Answers with those that were there and where they stood, for Späť.
    DeleteBookmarks = Post "/bible/study/bookmarks/delete" (ask: Bookmarks) => Vec<DeletedBookmark>;
    ListFolders = Get "/bible/study/bookmark-folders" () => Folders;
    /// A new folder at the end of the list.
    AddFolder = Post "/bible/study/bookmark-folders" (ask: FolderName) => Folder;
    RenameFolder = Put "/bible/study/bookmark-folders/{id}" (at: i64, ask: FolderName) => Folder;
    /// The folder and every bookmark in it; answers with the folder as it was.
    DeleteFolder = Post "/bible/study/bookmark-folders/delete" (ask: FolderId) => Folder;
    /// The reader's folders in their new order, all of them.
    OrderFolders = Put "/bible/study/bookmark-folders/order" (ask: FolderIds);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InFolder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<i64>,
}

/// The verses `verse` to `verse_end` (the same for one).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: i64,
    pub name: String,
    pub translation: String,
    pub book_code: String,
    /// The translation's own name of the book.
    pub book: String,
    pub chapter: u16,
    pub verse: u16,
    pub verse_end: u16,
    pub updated_at: String,
    /// The Bible's text of the place: the bookmark's translation, else the main
    /// one (`text_translation` says which); none in the answer of an add or a
    /// delete, or when neither has the place.
    pub text: Option<String>,
    pub text_translation: Option<String>,
    /// The nearest verses that translation has before and after the place.
    pub verse_before: Option<u16>,
    pub verse_after: Option<u16>,
    /// The text as the reader rewrote it; none = the Bible's.
    pub edited: Option<String>,
}

impl Bookmark {
    #[must_use]
    pub fn verses(&self) -> (u16, u16) {
        (self.verse, self.verse_end)
    }

    /// What the reader sees: their own text, else the Bible's.
    #[must_use]
    pub fn shown(&self) -> &str {
        let text = self.edited.as_deref().or(self.text.as_deref());
        text.unwrap_or_default()
    }
}

/// A place of a translation, with the reader's own text of it (Späť brings a
/// rewritten one back).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkPlace {
    pub translation: String,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    /// None = the one verse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBookmark {
    pub name: String,
    #[serde(flatten)]
    pub place: BookmarkPlace,
    /// Where it goes, counted from the top; none = the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnText {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<i64>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extend {
    pub id: i64,
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmarks {
    pub ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedBookmark {
    pub bookmark: Bookmark,
    /// Where it stood, counted from the top.
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folders {
    /// The bookmarks of the default folder.
    pub default_count: usize,
    /// The reader's own, in their order.
    pub folders: Vec<Folder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    /// How many bookmarks it holds, or held before it was deleted.
    pub count: usize,
}

/// The longest name of a folder, in letters (it is read on a phone).
pub const FOLDER_NAME_MAX: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderName {
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderId {
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderIds {
    pub ids: Vec<i64>,
}
