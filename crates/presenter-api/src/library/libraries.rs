//! The libraries, and the search over everything in them.

use chrono::{DateTime, Utc};
use presenter_core::{Library, LibraryId, LibrarySummary, SearchResult};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// With the names of their songs.
    ListLibraries = Get "/libraries/summary" (ask: Filter) => Vec<LibrarySummary>;
    /// With every slide of every song; for scripts, no page asks for so much.
    ReadLibraries = Get "/libraries" () => Vec<Library>;
    AddLibrary = Post "/libraries" (ask: Name) => Library;
    RenameLibrary = Patch "/libraries/{id}" (at: LibraryId, ask: Name);
    /// Into the trash, its songs with it.
    DeleteLibrary = Delete "/libraries/{id}" (at: LibraryId);
    ListTrashedLibraries = Get "/libraries/trash" () => Vec<TrashedLibrary>;
    /// With the songs its deletion took along.
    RestoreLibrary = Post "/libraries/{id}/restore" (at: LibraryId);
    ReadFavorites = Get "/libraries/favorites" () => Favorites;
    SetFavorite = Post "/libraries/{id}/favorite" (at: LibraryId, ask: Favorite);
    /// Libraries, songs and the texts of their slides; an empty query finds nothing.
    Search = Get "/search" (ask: SearchAsk) => Vec<SearchResult>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    /// A part of the name of a library or a song.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedLibrary {
    pub id: LibraryId,
    pub name: String,
    pub deleted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorites {
    pub ids: Vec<LibraryId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    pub favorite: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchAsk {
    #[serde(default, alias = "q")]
    pub query: String,
    /// 1 to 100; None = 25.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
