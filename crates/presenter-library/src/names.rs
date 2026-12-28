//! When the names of the songs changed.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use presenter_kit::to_the_end;

/// A number that rises with every song or library that comes, goes, moves or is
/// renamed, whoever did it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Names(Arc<AtomicU64>);

impl Names {
    pub(crate) fn version(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    /// After the change is stored, never before it.
    pub(crate) fn changed(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }

    /// Store a change of the names. It is done to its end and counted also when
    /// the page that asked for it has left meanwhile: otherwise the change could
    /// be stored and a note from AbleSet would still find the old song.
    pub(crate) async fn change<T: Send + 'static>(
        &self,
        store: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let names = self.clone();
        to_the_end(async move {
            let stored = store.await?;
            names.changed();
            Ok(stored)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::future::ready;

    use super::*;
    use crate::fixture::{texts, Site};
    use crate::Edit;

    #[tokio::test]
    async fn every_change_of_the_names_is_another_number() {
        let site = Site::empty().await;
        let book = &site.songbook;
        let mut last = book.names_version();
        let mut another = |what: &str| {
            let now = book.names_version();
            assert!(now > last, "{what}");
            last = now;
        };
        let library = book.libraries.add("Songs").await.unwrap().id;
        another("a new library");
        let song = book.songs.add(library, "001 Song", None).await.unwrap();
        let song = song.presentation.id;
        another("a new song");
        book.songs.rename(song, "002 Song").await.unwrap();
        another("a renamed song");
        let other = book.libraries.add("Others").await.unwrap().id;
        another("a second library");
        book.songs.copy(song, other).await.unwrap();
        another("a copy");
        book.songs.delete(song).await.unwrap();
        another("a deleted song");
        book.songs.restore(song).await.unwrap();
        another("a restored song");
        book.libraries.rename(library, "Our songs").await.unwrap();
        another("a renamed library");
        book.libraries.delete(library).await.unwrap();
        another("a deleted library");
        book.libraries.restore(library).await.unwrap();
        another("a restored library");

        let refused = book.songs.rename(song, "").await.is_err()
            || book.libraries.rename(library, "Others").await.is_err();
        assert!(refused);
        let write = Edit::Add {
            at: None,
            texts: texts("words"),
        };
        site.edited(song, write).await.unwrap();
        book.libraries.set_favorite(library, true).await.unwrap();
        assert_eq!(book.names_version(), last, "no name changed");
    }

    /// A page that leaves while it waits must not leave a new name that
    /// AbleSet's table does not know.
    #[tokio::test]
    async fn a_change_is_counted_also_when_nobody_waits_for_it() {
        let names = Names::default();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let store = async move { Ok(wait.await?) };
        tokio::select! {
            biased;
            _ = names.change(store) => panic!("it was not told to go"),
            () = ready(()) => {}
        }
        go.send(()).unwrap();
        while names.version() == 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(names.version(), 1);
    }
}
