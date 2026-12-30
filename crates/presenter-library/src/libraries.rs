//! The libraries, and the search over everything in them.

use presenter_api::library::libraries::TrashedLibrary;
use presenter_core::{Library, LibraryId, LibrarySummary, SearchResult};
use presenter_persistence::Repository;

use crate::changes::{Changed, Changes};

const HITS: u32 = 25;
const MOST_HITS: u32 = 100;

#[derive(Clone)]
pub struct Libraries {
    repository: Repository,
    changes: Changes,
}

impl Libraries {
    pub(crate) fn new(repository: Repository, changes: Changes) -> Self {
        Self {
            repository,
            changes,
        }
    }

    /// With the names of their songs; `part` = only those with it in their name.
    ///
    /// # Errors
    /// The database.
    pub async fn list(&self, part: Option<&str>) -> anyhow::Result<Vec<LibrarySummary>> {
        self.repository.list_library_summaries(part).await
    }

    /// With every slide of every song.
    ///
    /// # Errors
    /// The database.
    pub async fn read_all(&self) -> anyhow::Result<Vec<Library>> {
        self.repository.fetch_libraries().await
    }

    /// # Errors
    /// The name is taken.
    pub async fn add(&self, name: &str) -> anyhow::Result<Library> {
        let (repository, name) = (self.repository.clone(), name.to_string());
        let store = async move { repository.create_library(&name).await };
        self.changes.store(Changed::Names, store).await
    }

    /// # Errors
    /// It is not there, or the name is taken.
    pub async fn rename(&self, library: LibraryId, name: &str) -> anyhow::Result<()> {
        let (repository, name) = (self.repository.clone(), name.to_string());
        let store = async move { repository.rename_library(library, &name).await };
        self.changes.store(Changed::Names, store).await
    }

    /// Into the bin, its songs with it.
    ///
    /// # Errors
    /// It is not there.
    pub async fn delete(&self, library: LibraryId) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        let store = async move { repository.delete_library(library).await };
        self.changes.store(Changed::Names, store).await
    }

    /// # Errors
    /// The database.
    pub async fn in_the_bin(&self) -> anyhow::Result<Vec<TrashedLibrary>> {
        let libraries = self.repository.list_trashed_libraries().await?;
        let libraries = libraries.into_iter().map(|library| TrashedLibrary {
            id: library.id,
            name: library.name,
            deleted_at: library.deleted_at,
        });
        Ok(libraries.collect())
    }

    /// With the songs its deletion took along (#644).
    ///
    /// # Errors
    /// It is not in the bin, or the name is taken meanwhile.
    pub async fn restore(&self, library: LibraryId) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        let store = async move { repository.restore_library(library).await };
        self.changes.store(Changed::Names, store).await
    }

    /// # Errors
    /// The database.
    pub async fn favorites(&self) -> anyhow::Result<Vec<LibraryId>> {
        self.repository.list_library_favorites().await
    }

    /// # Errors
    /// It is not there.
    pub async fn set_favorite(&self, library: LibraryId, favorite: bool) -> anyhow::Result<()> {
        self.repository
            .set_library_favorite(library, favorite)
            .await
    }

    /// Libraries, songs and the texts of their slides; an empty query finds
    /// nothing. `most` is between 1 and 100, `None` = 25.
    ///
    /// # Errors
    /// The database.
    pub async fn search(
        &self,
        query: &str,
        most: Option<u32>,
    ) -> anyhow::Result<Vec<SearchResult>> {
        let most = most.unwrap_or(HITS).clamp(1, MOST_HITS);
        self.repository
            .search_presenter(query, u64::from(most))
            .await
    }
}

#[cfg(test)]
mod tests {
    use presenter_core::LibraryId;
    use presenter_persistence::RepositoryError;

    use crate::fixture::Site;

    /// What the page is told, never a failure of the database.
    fn refusal(err: &anyhow::Error) -> &RepositoryError {
        err.downcast_ref()
            .unwrap_or_else(|| panic!("no refusal: {err}"))
    }

    #[tokio::test]
    async fn two_libraries_never_share_a_name() {
        let libraries = Site::empty().await.songbook.libraries;
        libraries.add("Songs").await.unwrap();
        let other = libraries.add("Others").await.unwrap().id;
        let added = libraries.add("Songs").await.unwrap_err();
        let renamed = libraries.rename(other, "Songs").await.unwrap_err();
        for refused in [added, renamed] {
            assert!(
                matches!(refusal(&refused), RepositoryError::Conflict(_)),
                "{refused}"
            );
        }
        let names = libraries.list(None).await.unwrap().into_iter();
        let mut names: Vec<_> = names.map(|library| library.name).collect();
        names.sort();
        assert_eq!(names, ["Others", "Songs"]);
    }

    /// A song put into the bin's library would be in no list, and gone with it.
    #[tokio::test]
    async fn a_library_that_is_not_there_takes_no_song_and_no_mark() {
        let site = Site::empty().await;
        let (libraries, songs) = (&site.songbook.libraries, &site.songbook.songs);
        let song = site.song("Song", &["A"]).await.id;
        let in_the_bin = libraries.add("Old").await.unwrap().id;
        libraries.delete(in_the_bin).await.unwrap();
        for library in [LibraryId::new(), in_the_bin] {
            let added = songs.add(library, "New", None).await.unwrap_err();
            assert!(matches!(refusal(&added), RepositoryError::NotFound(_)));
            let marked = libraries.set_favorite(library, true).await.unwrap_err();
            assert!(matches!(refusal(&marked), RepositoryError::NotFound(_)));
            let copied = songs.copy(song, library).await.unwrap_err();
            assert!(matches!(
                refusal(&copied),
                RepositoryError::TargetNotFound(_)
            ));
        }
        assert!(libraries.favorites().await.unwrap().is_empty());
    }
}
