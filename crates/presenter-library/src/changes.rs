//! What changed in the songbook, for whoever keeps something made of it.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use presenter_kit::to_the_end;
use tokio::sync::watch;

/// What a change touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Changed {
    /// A song or a library came, went, moved or got another name.
    Names,
    /// The slides of a song or a playlist.
    Content,
}

/// A number that rises with every stored change, whoever made it, and one that
/// rises with those of the names only: the songs by their number are read again
/// for a new name and not for a corrected word.
#[derive(Debug, Clone)]
pub(crate) struct Changes {
    names: Arc<AtomicU64>,
    all: Arc<watch::Sender<u64>>,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            names: Arc::default(),
            all: Arc::new(watch::channel(0).0),
        }
    }
}

impl Changes {
    pub(crate) fn names_version(&self) -> u64 {
        self.names.load(Ordering::Acquire)
    }

    pub(crate) fn follow(&self) -> watch::Receiver<u64> {
        self.all.subscribe()
    }

    /// After the change is stored, never before it.
    pub(crate) fn tell(&self, what: Changed) {
        if what == Changed::Names {
            self.names.fetch_add(1, Ordering::AcqRel);
        }
        self.all.send_modify(|number| *number += 1);
    }

    /// Store a change. It is done to its end and told also when the page that
    /// asked for it has left meanwhile: otherwise it could be stored, and the
    /// stage or a note from AbleSet would still have the song as it was.
    pub(crate) async fn store<T: Send + 'static>(
        &self,
        what: Changed,
        store: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let changes = self.clone();
        to_the_end(async move {
            let stored = store.await?;
            changes.tell(what);
            Ok(stored)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::future::ready;

    use presenter_core::PlaylistId;

    use super::*;
    use crate::fixture::{texts, Site};
    use crate::Edit;

    #[tokio::test]
    async fn every_change_is_another_number() {
        let site = Site::empty().await;
        let book = &site.songbook;
        let mut last = (book.changes.names_version(), *book.changes().borrow());
        let mut another = |what: &str, of_names: bool| {
            let now = (book.changes.names_version(), *book.changes().borrow());
            assert_eq!(now.0 > last.0, of_names, "{what}");
            assert!(now.1 > last.1, "{what}");
            last = now;
        };
        let library = book.libraries.add("Songs").await.unwrap().id;
        another("a new library", true);
        let song = book.songs.add(library, "001 Song", None).await.unwrap();
        let song = song.presentation.id;
        another("a new song", true);
        book.songs.rename(song, "002 Song").await.unwrap();
        another("a renamed song", true);
        let other = book.libraries.add("Others").await.unwrap().id;
        another("a second library", true);
        book.songs.copy(song, other).await.unwrap();
        another("a copy", true);
        book.songs.delete(song).await.unwrap();
        another("a deleted song", true);
        book.songs.restore(song).await.unwrap();
        another("a restored song", true);
        book.libraries.rename(library, "Our songs").await.unwrap();
        another("a renamed library", true);
        book.libraries.delete(library).await.unwrap();
        another("a deleted library", true);
        book.libraries.restore(library).await.unwrap();
        another("a restored library", true);

        let write = Edit::Add {
            at: None,
            texts: texts("words"),
        };
        site.edited(song, write).await.unwrap();
        another("an edited song", false);
        let playlist = book.playlists.add("Sunday", false).await.unwrap().id;
        another("a new playlist", false);
        book.playlists.write(playlist, &[]).await.unwrap();
        another("a written playlist", false);
        let renamed = book.playlists.edit(playlist, Some("Friday"), None).await;
        renamed.unwrap();
        another("a renamed playlist", false);
        book.playlists.delete(playlist).await.unwrap();
        another("a deleted playlist", false);

        let refused = [
            book.songs.rename(song, "").await.is_err(),
            book.libraries.rename(library, "Others").await.is_err(),
            book.playlists.write(PlaylistId::new(), &[]).await.is_err(),
            site.edited(song, Edit::Order(Vec::new())).await.is_err(),
        ];
        assert_eq!(refused, [true; 4]);
        book.libraries.set_favorite(library, true).await.unwrap();
        let now = (book.changes.names_version(), *book.changes().borrow());
        assert_eq!(now, last, "nothing changed");
    }

    /// A page that leaves while it waits must not leave a change that nobody
    /// was told of.
    #[tokio::test]
    async fn a_change_is_told_also_when_nobody_waits_for_it() {
        let changes = Changes::default();
        let mut heard = changes.follow();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let store = async move { Ok(wait.await?) };
        tokio::select! {
            biased;
            _ = changes.store(Changed::Names, store) => panic!("it was not told to go"),
            () = ready(()) => {}
        }
        go.send(()).unwrap();
        heard.changed().await.unwrap();
        assert_eq!((changes.names_version(), *heard.borrow()), (1, 1));
    }
}
