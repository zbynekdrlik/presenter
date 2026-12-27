//! One song: made, read, renamed, copied, thrown away and brought back.

use chrono::{DateTime, Utc};
use presenter_core::{LibraryId, LibrarySummary, Presentation, PresentationId};
use serde::{Deserialize, Serialize};

use super::libraries::Name;
use crate::OneFile;

crate::endpoints! {
    ReadSong = Get "/presentations/{id}" (at: PresentationId) => Song;
    /// Without slides it starts with an empty one.
    AddSong = Post "/libraries/{id}/presentations" (at: LibraryId, ask: NewSong) => AddedSong;
    /// A song file of ProPresenter 7.
    ImportSong = Post "/libraries/{id}/presentations/import" (at: LibraryId, ask: OneFile) => AddedSong;
    RenameSong = Patch "/presentations/{id}" (at: PresentationId, ask: Name);
    /// A copy with its own slides in another library (#570); the answer is the copy.
    CopySong = Post "/presentations/{id}/copy" (at: PresentationId, ask: CopyTo) => Song;
    /// Into the trash.
    DeleteSong = Delete "/presentations/{id}" (at: PresentationId);
    ListTrashedSongs = Get "/presentations/trash" () => Vec<TrashedSong>;
    RestoreSong = Post "/presentations/{id}/restore" (at: PresentationId);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub library_id: LibraryId,
    pub library_name: String,
    pub presentation: Presentation,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSong {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slides: Option<Vec<NewSlide>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSlide {
    pub main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The song and its library as it is with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedSong {
    pub library_id: LibraryId,
    pub presentation: Presentation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_summary: Option<LibrarySummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyTo {
    pub target_library_id: LibraryId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedSong {
    pub id: PresentationId,
    /// The same song on every site (#555).
    pub sync_id: String,
    pub name: String,
    pub library_name: String,
    pub deleted_at: DateTime<Utc>,
}
