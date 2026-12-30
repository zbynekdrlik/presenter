//! The playlists: songs of a service in their order, with separators. A
//! playlist is read with the names of its songs.

use std::collections::HashSet;

use presenter_core::missing;
use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{Playlist, PlaylistEntry, PlaylistEntryId, PlaylistId};
use presenter_kit::Refusal;
use presenter_persistence::Repository;

use crate::changes::{Changed, Changes};

const ENTRY_TWICE: &str = "Playlist má jednu položku dvakrát";

#[derive(Clone)]
pub struct Playlists {
    repository: Repository,
    changes: Changes,
}

fn no_playlist() -> Refusal {
    Refusal::not_there(missing::PLAYLIST)
}

impl Playlists {
    pub(crate) fn new(repository: Repository, changes: Changes) -> Self {
        Self {
            repository,
            changes,
        }
    }

    async fn named(&self, mut playlists: Vec<Playlist>) -> anyhow::Result<Vec<Playlist>> {
        let names = self
            .repository
            .fetch_presentation_names_for_playlists(&playlists)
            .await?;
        let entries = playlists.iter_mut().flat_map(|list| &mut list.entries);
        for entry in entries {
            if let PlaylistEntryKind::Presentation {
                presentation_id,
                presentation_name,
            } = &mut entry.kind
            {
                *presentation_name = names.get(presentation_id).cloned();
            }
        }
        Ok(playlists)
    }

    /// # Errors
    /// The database.
    pub async fn list(&self) -> anyhow::Result<Vec<Playlist>> {
        self.named(self.repository.list_playlists().await?).await
    }

    /// # Errors
    /// The database.
    pub async fn read(&self, id: PlaylistId) -> anyhow::Result<Option<Playlist>> {
        let found = self.repository.fetch_playlist_by_id(id).await?;
        Ok(self.named(found.into_iter().collect()).await?.pop())
    }

    /// # Errors
    /// The name is taken.
    pub async fn add(&self, name: &str, in_dashboard: bool) -> anyhow::Result<Playlist> {
        let (repository, name) = (self.repository.clone(), name.to_string());
        let store = async move { repository.create_playlist(&name, in_dashboard).await };
        self.changes.store(Changed::Content, store).await
    }

    /// `None` = as it is.
    ///
    /// # Errors
    /// It is not there, or the name is taken.
    pub async fn edit(
        &self,
        id: PlaylistId,
        name: Option<&str>,
        in_dashboard: Option<bool>,
    ) -> anyhow::Result<Playlist> {
        // The name first: when it is taken, nothing is changed.
        if let Some(name) = name {
            let (repository, name) = (self.repository.clone(), name.to_string());
            let store = async move { repository.rename_playlist(id, &name).await };
            self.changes.store(Changed::Content, store).await?;
        }
        if let Some(shown) = in_dashboard {
            self.repository.set_playlist_favorite(id, shown).await?;
        }
        Ok(self.read(id).await?.ok_or_else(no_playlist)?)
    }

    /// # Errors
    /// The database.
    pub async fn delete(&self, id: PlaylistId) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        let store = async move { repository.delete_playlist(id).await };
        self.changes.store(Changed::Content, store).await
    }

    /// All its entries, in their order.
    ///
    /// # Errors
    /// The playlist or a song is not there, or an entry is there twice.
    pub async fn write(
        &self,
        id: PlaylistId,
        entries: &[PlaylistEntry],
    ) -> anyhow::Result<Playlist> {
        // #652: twice the same id would end as a failure of the database.
        let mut ids = HashSet::new();
        if !entries.iter().all(|entry| ids.insert(entry.id)) {
            return Err(Refusal::unfit(ENTRY_TWICE).into());
        }
        let (repository, entries) = (self.repository.clone(), entries.to_vec());
        let store = async move { repository.replace_playlist_entries(id, &entries).await };
        self.changes.store(Changed::Content, store).await?;
        Ok(self.read(id).await?.ok_or_else(no_playlist)?)
    }

    /// A new installation starts with one playlist to try.
    ///
    /// # Errors
    /// The database.
    pub async fn ensure_one(&self) -> anyhow::Result<()> {
        if !self.repository.list_playlists().await?.is_empty() {
            return Ok(());
        }
        let libraries = self.repository.list_library_summaries(None).await?;
        let songs = libraries.into_iter().next().map(|one| one.presentations);
        let songs = songs.unwrap_or_default().into_iter().take(5);
        let entries: Vec<PlaylistEntry> = songs
            .map(|song| PlaylistEntry {
                id: PlaylistEntryId::new(),
                kind: PlaylistEntryKind::Presentation {
                    presentation_id: song.id,
                    presentation_name: None,
                },
            })
            .collect();
        if entries.is_empty() {
            return Ok(());
        }
        let playlist = self.add("Ableton Demo", true).await?;
        self.write(playlist.id, &entries).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use presenter_core::PresentationId;

    use super::*;
    use crate::fixture::Site;

    fn entry(song: PresentationId) -> PlaylistEntry {
        PlaylistEntry {
            id: PlaylistEntryId::new(),
            kind: PlaylistEntryKind::Presentation {
                presentation_id: song,
                presentation_name: Some("a name from the page".to_string()),
            },
        }
    }

    fn names(playlist: &Playlist) -> Vec<Option<&str>> {
        let names = playlist.entries.iter().map(|entry| match &entry.kind {
            PlaylistEntryKind::Presentation {
                presentation_name, ..
            } => presentation_name.as_deref(),
            PlaylistEntryKind::Separator { name } => Some(name.as_str()),
        });
        names.collect()
    }

    #[tokio::test]
    async fn a_playlist_has_the_names_its_songs_have_now() {
        let site = Site::empty().await;
        let playlists = &site.songbook.playlists;
        let (one, two) = (
            site.song("One", &[]).await.id,
            site.song("Two", &[]).await.id,
        );
        let id = playlists.add("Sunday", false).await.unwrap().id;
        let separator = PlaylistEntry {
            id: PlaylistEntryId::new(),
            kind: PlaylistEntryKind::Separator {
                name: "Sermon".to_string(),
            },
        };
        let entries = [entry(two), separator, entry(one), entry(two)];
        let written = playlists.write(id, &entries).await.unwrap();
        let expected = [Some("Two"), Some("Sermon"), Some("One"), Some("Two")];
        assert_eq!(names(&written), expected);

        site.songbook.songs.rename(two, "2").await.unwrap();
        let read = playlists.read(id).await.unwrap().unwrap();
        assert_eq!(
            names(&read),
            [Some("2"), Some("Sermon"), Some("One"), Some("2")]
        );
        assert_eq!(playlists.list().await.unwrap(), [read]);
    }

    #[tokio::test]
    async fn an_entry_that_is_there_twice_is_refused() {
        let site = Site::empty().await;
        let playlists = &site.songbook.playlists;
        let song = entry(site.song("One", &[]).await.id);
        let id = playlists.add("Sunday", false).await.unwrap().id;
        let twice = playlists.write(id, &[song.clone(), song]).await;
        let refusal = twice.unwrap_err().downcast::<Refusal>().unwrap();
        assert_eq!(refusal, Refusal::unfit(ENTRY_TWICE));
        let playlist = playlists.read(id).await.unwrap().unwrap();
        assert!(playlist.entries.is_empty());
    }

    #[tokio::test]
    async fn a_name_that_is_taken_changes_nothing() {
        let site = Site::empty().await;
        let playlists = &site.songbook.playlists;
        playlists.add("Sunday", false).await.unwrap();
        let id = playlists.add("Friday", false).await.unwrap().id;
        let taken = playlists.edit(id, Some("Sunday"), Some(true)).await;
        assert!(taken.is_err());
        let friday = playlists.read(id).await.unwrap().unwrap();
        assert_eq!(
            (friday.name.as_str(), friday.show_in_dashboard),
            ("Friday", false)
        );

        let edited = playlists.edit(id, Some("Saturday"), Some(true)).await;
        let edited = edited.unwrap();
        assert_eq!(
            (edited.name.as_str(), edited.show_in_dashboard),
            ("Saturday", true)
        );
        let nowhere = playlists.edit(PlaylistId::new(), None, None).await;
        assert_eq!(nowhere.unwrap_err().to_string(), missing::PLAYLIST);
    }

    #[tokio::test]
    async fn only_an_installation_without_a_playlist_gets_one() {
        let site = Site::empty().await;
        let playlists = &site.songbook.playlists;
        playlists.ensure_one().await.unwrap();
        assert!(playlists.list().await.unwrap().is_empty(), "no songs yet");
        for number in 1..=6 {
            site.song(&number.to_string(), &[]).await;
        }
        for _ in 0..2 {
            playlists.ensure_one().await.unwrap();
        }
        let list = playlists.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Ableton Demo");
        let five = ["1", "2", "3", "4", "5"].map(Some);
        assert_eq!(names(&list[0]), five);
    }
}
