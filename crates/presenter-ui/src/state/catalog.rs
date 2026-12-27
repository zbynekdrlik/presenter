//! What Piesne lists on the left: the libraries, the playlists, and which one
//! of them is open. The songs listed under them, their number and the title are
//! read from these, never kept next to them.

use std::collections::HashSet;

use leptos::prelude::*;
use presenter_api::library::libraries::{Filter, ListLibraries, ReadFavorites};
use presenter_api::library::playlists::{
    Entries, Entry, ListPlaylists, ReadPlaylist, WriteEntries,
};
use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{LibraryId, LibrarySummary, Playlist, PlaylistEntry, PlaylistId};

use super::session;
use crate::api::call::call;
use crate::api::ApiError;

const LIBRARY_KEY: &str = "activeLibraryId";
const PLAYLIST_KEY: &str = "activePlaylistId";

/// What the list of songs shows: a library or a playlist, never both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    Library(LibraryId),
    Playlist(PlaylistId),
}

impl Opened {
    pub const fn library(self) -> Option<LibraryId> {
        match self {
            Self::Library(id) => Some(id),
            Self::Playlist(_) => None,
        }
    }

    pub const fn playlist(self) -> Option<PlaylistId> {
        match self {
            Self::Playlist(id) => Some(id),
            Self::Library(_) => None,
        }
    }
}

/// [`Opened`] with its content.
#[derive(Debug, Clone, PartialEq)]
pub enum Listed {
    Library(LibrarySummary),
    Playlist(Playlist),
}

#[derive(Clone, Copy)]
pub struct Catalog {
    pub libraries: ReadSignal<Vec<LibrarySummary>>,
    set_libraries: WriteSignal<Vec<LibrarySummary>>,
    /// The libraries have been read at least once ("Načítavam…" until then).
    pub libraries_read: ReadSignal<bool>,
    set_libraries_read: WriteSignal<bool>,
    /// The libraries with a star.
    pub favorites: ReadSignal<HashSet<LibraryId>>,
    set_favorites: WriteSignal<HashSet<LibraryId>>,
    pub playlists: ReadSignal<Vec<Playlist>>,
    set_playlists: WriteSignal<Vec<Playlist>>,
    pub opened: ReadSignal<Option<Opened>>,
    set_opened: WriteSignal<Option<Opened>>,
    /// The content of what is open; `None` = nothing is, or it is not read yet.
    pub listed: Memo<Option<Listed>>,
}

impl Catalog {
    /// With what this tab had open before it was loaded again.
    pub fn of_the_tab() -> Self {
        let kept = |key| session::get(key);
        let playlist = kept(PLAYLIST_KEY).and_then(|id| id.parse().ok());
        let library = kept(LIBRARY_KEY).and_then(|id| id.parse().ok());
        let opened = playlist
            .map(Opened::Playlist)
            .or(library.map(Opened::Library));

        let (libraries, set_libraries) = signal(Vec::new());
        let (libraries_read, set_libraries_read) = signal(false);
        let (favorites, set_favorites) = signal(HashSet::new());
        let (playlists, set_playlists) = signal(Vec::new());
        let (opened, set_opened) = signal(opened);
        let listed = Memo::new(move |_| match opened.get()? {
            Opened::Library(id) => libraries.with(|libraries: &Vec<LibrarySummary>| {
                let library = libraries.iter().find(|library| library.id == id)?;
                Some(Listed::Library(library.clone()))
            }),
            Opened::Playlist(id) => playlists.with(|playlists: &Vec<Playlist>| {
                let playlist = playlists.iter().find(|playlist| playlist.id == id)?;
                Some(Listed::Playlist(playlist.clone()))
            }),
        });
        Self {
            libraries,
            set_libraries,
            libraries_read,
            set_libraries_read,
            favorites,
            set_favorites,
            playlists,
            set_playlists,
            opened,
            set_opened,
            listed,
        }
    }

    pub fn open(self, what: Opened) {
        match what {
            Opened::Library(id) => {
                session::set(LIBRARY_KEY, &id.to_string());
                session::remove(PLAYLIST_KEY);
            }
            Opened::Playlist(id) => {
                session::set(PLAYLIST_KEY, &id.to_string());
                session::remove(LIBRARY_KEY);
            }
        }
        self.set_opened.set(Some(what));
    }

    pub fn is_open(self, what: Opened) -> bool {
        self.opened.get() == Some(what)
    }

    /// The playlist that is open, for a request about its songs.
    pub fn playlist_id(self) -> Option<PlaylistId> {
        self.opened.get_untracked().and_then(Opened::playlist)
    }

    /// The library that is open, for a request about its songs.
    pub fn library_id(self) -> Option<LibraryId> {
        self.opened.get_untracked().and_then(Opened::library)
    }

    /// The name of what is open; empty until it is read.
    pub fn title(self) -> String {
        self.listed.with(|listed| match listed {
            Some(Listed::Library(library)) => library.name.clone(),
            Some(Listed::Playlist(playlist)) => playlist.name.clone(),
            None => String::new(),
        })
    }

    /// The songs of what is open; the separators of a playlist are none.
    pub fn number_of_songs(self) -> usize {
        self.listed.with(|listed| match listed {
            Some(Listed::Library(library)) => library.presentations.len(),
            Some(Listed::Playlist(playlist)) => songs_in(playlist),
            None => 0,
        })
    }

    pub async fn read_libraries(self) -> Result<(), ApiError> {
        let opened = self.opened.get_untracked();
        let libraries = call(ListLibraries, (), Filter::default()).await?;
        let known = |id| libraries.iter().any(|library| library.id == id);
        if opened
            .and_then(Opened::library)
            .is_some_and(|id| !known(id))
        {
            self.close(opened);
        }
        set_if_new(self.libraries, self.set_libraries, libraries);
        self.set_libraries_read.set(true);
        Ok(())
    }

    pub async fn read_favorites(self) -> Result<(), ApiError> {
        let favorites = call(ReadFavorites, (), ()).await?;
        let favorites = favorites.ids.into_iter().collect();
        set_if_new(self.favorites, self.set_favorites, favorites);
        Ok(())
    }

    pub async fn read_playlists(self) -> Result<(), ApiError> {
        let opened = self.opened.get_untracked();
        let playlists = call(ListPlaylists, (), ()).await?;
        let known = |id| playlists.iter().any(|playlist| playlist.id == id);
        if opened
            .and_then(Opened::playlist)
            .is_some_and(|id| !known(id))
        {
            self.close(opened);
        }
        set_if_new(self.playlists, self.set_playlists, playlists);
        Ok(())
    }

    /// The lists again after a change made here. The change is done also when a
    /// list cannot be read now; the next connection of the page reads them all.
    pub async fn read_again(self) {
        let _ = self.read_libraries().await;
        let _ = self.read_favorites().await;
        let _ = self.read_playlists().await;
    }

    /// Deleted, here or on another page (#561). What the operator opened while
    /// the list was on its way stays open.
    fn close(self, gone: Option<Opened>) {
        if self.opened.get_untracked() == gone {
            session::remove(LIBRARY_KEY);
            session::remove(PLAYLIST_KEY);
            self.set_opened.set(None);
        }
    }

    /// Change the entries of a playlist. They are read again first: somebody
    /// else may have changed the playlist since this page read it.
    pub async fn change_entries(
        self,
        id: PlaylistId,
        change: impl FnOnce(&mut Vec<Entry>),
    ) -> Result<(), ApiError> {
        let playlist = call(ReadPlaylist, id, ()).await?;
        let mut entries: Vec<Entry> = playlist.entries.iter().map(Entry::from).collect();
        change(&mut entries);
        let written = call(WriteEntries, id, Entries { entries }).await?;
        self.set_playlists.update(|playlists| {
            if let Some(playlist) = playlists.iter_mut().find(|playlist| playlist.id == id) {
                *playlist = written;
            }
        });
        Ok(())
    }
}

pub fn songs_in(playlist: &Playlist) -> usize {
    let is_song =
        |entry: &&PlaylistEntry| matches!(entry.kind, PlaylistEntryKind::Presentation { .. });
    playlist.entries.iter().filter(is_song).count()
}

/// The lists are read again and again; one that is the same redraws nothing.
fn set_if_new<T: PartialEq + Send + Sync + 'static>(
    now: ReadSignal<T>,
    set: WriteSignal<T>,
    read: T,
) {
    if now.with_untracked(|now| *now != read) {
        set.set(read);
    }
}
