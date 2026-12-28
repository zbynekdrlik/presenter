//! One song: made, read, renamed, copied, thrown away and brought back.

use std::sync::Arc;

use presenter_api::library::songs::{AddedSong, Song, TrashedSong};
use presenter_core::{LibraryId, Presentation, PresentationId, Slide, Tell};
use presenter_persistence::Repository;

use crate::names::Names;
use crate::slides_changed;

#[derive(Clone)]
pub struct Songs {
    repository: Repository,
    names: Names,
    tell: Tell,
}

fn song((library_id, library_name, presentation): (LibraryId, String, Presentation)) -> Song {
    Song {
        library_id,
        library_name,
        presentation,
    }
}

impl Songs {
    pub(crate) fn new(repository: Repository, names: Names, tell: Tell) -> Self {
        Self {
            repository,
            names,
            tell,
        }
    }

    /// `None`: it is not there, or in the bin.
    ///
    /// # Errors
    /// The database.
    pub async fn read(&self, id: PresentationId) -> anyhow::Result<Option<Song>> {
        let found = self.repository.fetch_presentation_detail(id).await?;
        Ok(found.map(song))
    }

    /// The song that is here the longest.
    ///
    /// # Errors
    /// The database.
    pub async fn oldest(&self) -> anyhow::Result<Option<Song>> {
        let found = self.repository.fetch_first_presentation_detail().await?;
        Ok(found.map(song))
    }

    /// Without slides it starts with an empty one.
    ///
    /// # Errors
    /// The library is not there, or the name is taken in it.
    pub async fn add(
        &self,
        library: LibraryId,
        name: &str,
        slides: Option<Vec<Slide>>,
    ) -> anyhow::Result<AddedSong> {
        let (repository, name) = (self.repository.clone(), name.to_string());
        let tell = Arc::clone(&self.tell);
        let store = async move {
            let slides = slides.as_deref();
            let made = repository.create_presentation(library, &name, slides);
            let made = made.await?;
            tell(slides_changed(made.2.id));
            Ok(made)
        };
        let (library_id, _, presentation) = self.names.change(store).await?;
        let libraries = self.repository.list_library_summaries(None).await?;
        let library_summary = libraries.into_iter().find(|one| one.id == library_id);
        Ok(AddedSong {
            library_id,
            presentation,
            library_summary,
        })
    }

    /// With its own slides (#570); the answer is the copy.
    ///
    /// # Errors
    /// The song or the library is not there.
    pub async fn copy(&self, id: PresentationId, to: LibraryId) -> anyhow::Result<Song> {
        let repository = self.repository.clone();
        let tell = Arc::clone(&self.tell);
        let store = async move {
            let made = repository.copy_presentation_to_library(id, to).await?;
            tell(slides_changed(made.2.id));
            Ok(made)
        };
        Ok(song(self.names.change(store).await?))
    }

    /// # Errors
    /// It is not there, or the name is taken in its library.
    pub async fn rename(&self, id: PresentationId, name: &str) -> anyhow::Result<()> {
        let (repository, name) = (self.repository.clone(), name.to_string());
        let store = async move { repository.rename_presentation(id, &name).await };
        self.names.change(store).await
    }

    /// Into the bin.
    ///
    /// # Errors
    /// It is not there.
    pub async fn delete(&self, id: PresentationId) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        let store = async move { repository.delete_presentation(id).await };
        self.names.change(store).await
    }

    /// # Errors
    /// The database.
    pub async fn in_the_bin(&self) -> anyhow::Result<Vec<TrashedSong>> {
        let songs = self.repository.list_trashed_presentations().await?;
        let songs = songs.into_iter().map(|song| TrashedSong {
            id: song.id,
            sync_id: song.sync_id,
            name: song.name,
            library_name: song.library_name,
            deleted_at: song.deleted_at,
        });
        Ok(songs.collect())
    }

    /// # Errors
    /// It is not in the bin, or its library is.
    pub async fn restore(&self, id: PresentationId) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        let store = async move { repository.restore_presentation(id).await };
        self.names.change(store).await
    }
}

#[cfg(test)]
mod tests {
    use crate::fixture::{words, Site};

    #[tokio::test]
    async fn a_copy_is_a_song_of_its_own() {
        let site = Site::empty().await;
        let songs = &site.songbook.songs;
        let song = site.song("Song", &["A", "B"]).await;
        let to = site.songbook.libraries.add("Others").await.unwrap().id;
        assert_eq!(site.told(), [song.id.to_string()]);
        let copy = songs.copy(song.id, to).await.unwrap();
        assert_eq!(site.told(), [copy.presentation.id.to_string()]);
        assert_eq!(
            (copy.library_id, copy.library_name.as_str()),
            (to, "Others")
        );
        assert_ne!(copy.presentation.id, song.id);
        assert_eq!(words(&copy.presentation.slides), ["A", "B"]);

        songs.delete(song.id).await.unwrap();
        let read = songs.read(copy.presentation.id).await.unwrap().unwrap();
        assert_eq!(read, copy);
    }

    #[tokio::test]
    async fn a_new_song_comes_with_its_library() {
        let site = Site::empty().await;
        let first = site.song("First", &["A"]).await;
        let library = site.songbook.libraries.list(None).await.unwrap()[0].id;
        let added = site.songbook.songs.add(library, "Second", None).await;
        let added = added.unwrap();
        assert_eq!(words(&added.presentation.slides), [""]);
        let names: Vec<String> = added
            .library_summary
            .unwrap()
            .presentations
            .into_iter()
            .map(|song| song.name)
            .collect();
        assert_eq!(names, ["First", "Second"]);
        let oldest = site.songbook.songs.oldest().await.unwrap().unwrap();
        assert_eq!(oldest.presentation.id, first.id);
    }

    #[tokio::test]
    async fn a_song_in_the_bin_is_not_there_until_it_comes_back() {
        let site = Site::empty().await;
        let songs = &site.songbook.songs;
        let song = site.song("Song", &["A"]).await;
        songs.delete(song.id).await.unwrap();
        assert!(songs.read(song.id).await.unwrap().is_none());
        assert!(songs.oldest().await.unwrap().is_none());
        let bin = songs.in_the_bin().await.unwrap();
        assert_eq!(
            (bin.len(), bin[0].id, bin[0].name.as_str()),
            (1, song.id, "Song")
        );

        songs.restore(song.id).await.unwrap();
        assert!(songs.in_the_bin().await.unwrap().is_empty());
        let back = songs.read(song.id).await.unwrap().unwrap();
        assert_eq!(back.presentation, song);
    }
}
