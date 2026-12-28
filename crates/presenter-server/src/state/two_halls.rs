//! Two servers with songs, each with its own database, for the tests of the
//! exchange between the halls.

use presenter_core::{Library, LibraryId, Presentation, PresentationId};
use presenter_kit::Peer;
use presenter_library::Pulled;

use super::AppState;
use crate::router::build_router;

/// The address at which the other hall reads `state`.
pub(super) async fn serve(state: AppState) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = build_router(state);
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{address}")
}

/// `here` takes what is newer in the `other` hall.
pub(super) async fn pull(here: &AppState, other: &str) -> Pulled {
    let other = Peer::at(other).expect("an address");
    here.songbook()
        .exchange
        .pull(&other)
        .await
        .expect("a round")
}

pub(super) async fn make_song(
    state: &AppState,
    library: &str,
    name: &str,
) -> (LibraryId, PresentationId) {
    let songbook = state.songbook();
    let library = songbook.libraries.add(library).await.unwrap().id;
    let song = songbook.songs.add(library, name, None).await.unwrap();
    (library, song.presentation.id)
}

pub(super) fn find_song(libraries: &[Library], name: &str) -> Option<Presentation> {
    let mut songs = libraries.iter().flat_map(|library| &library.presentations);
    songs.find(|song| song.name == name).cloned()
}
