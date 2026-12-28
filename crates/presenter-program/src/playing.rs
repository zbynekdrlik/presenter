//! What AbleSet plays, as its reader tells it.

use std::sync::Arc;
use std::time::Duration;

use crate::song::Song;

/// A song AbleSet names for at least this long is the one that plays. Named
/// for less, it may be a moment's wrong song in the middle of another.
pub const STEADY: Duration = Duration::from_millis(1500);

/// AbleSet's active song, and where Presenter has its songs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NowPlaying {
    /// AbleSet's id of it; `None` = nothing is active, or nobody asks AbleSet.
    pub song_id: Option<String>,
    /// `None` also for a song whose name has no number.
    pub song: Option<PlayedSong>,
    /// The library with AbleSet's songs.
    pub library: String,
    /// How many digits their numbers have.
    pub digits: u8,
}

/// A song as AbleSet names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayedSong {
    pub name: String,
    pub number: String,
    /// The one after it in the setlist, without those that are skipped.
    pub next_name: Option<String>,
}

/// [`NowPlaying`] with the song Presenter has for it.
#[derive(Debug, Default)]
pub(crate) struct Reading {
    pub(crate) now: NowPlaying,
    /// `None` = Presenter does not have it.
    pub(crate) ours: Option<Arc<Song>>,
    /// The songbook's number from before it was looked up.
    pub(crate) version: u64,
}
