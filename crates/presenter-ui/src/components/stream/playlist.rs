//! What a Playback element plays, and the list of it as the server has it now: the
//! files of a Google Drive folder (#843), or uploaded ones (#1202).

use presenter_api::stream::files::{Folder, ReadPlayback, ReadUploaded, Uploaded};
use presenter_core::{parse_drive_folder_url, PlaybackFiles, PlaybackPlaylist, PlaybackSource};

use crate::api::call::call;
use crate::api::ApiError;

#[derive(Debug, Clone, PartialEq)]
pub enum Playlist {
    Folder {
        id: String,
        link: Folder,
    },
    /// By their ids, in the order they play.
    Uploaded(Vec<String>),
}

impl Playlist {
    /// `None` when there is nothing to ask for. The server would refuse a link that
    /// names no folder, and the page of the stream would log a failed request.
    pub fn of(files: &PlaybackFiles) -> Option<Self> {
        match files.source {
            PlaybackSource::Drive => {
                let folder = parse_drive_folder_url(&files.source_url).ok()?;
                let url = files.source_url.clone();
                Some(Self::Folder {
                    id: folder.id,
                    link: Folder { url },
                })
            }
            PlaybackSource::Uploaded if files.uploaded.is_empty() => None,
            PlaybackSource::Uploaded => Some(Self::Uploaded(files.uploaded.clone())),
        }
    }

    /// One folder has many links.
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Folder { id, .. }, Self::Folder { id: other, .. }) => id == other,
            _ => self == other,
        }
    }

    pub async fn read(&self) -> Result<PlaybackPlaylist, ApiError> {
        match self {
            Self::Folder { link, .. } => call(ReadPlayback, (), link.clone()).await,
            Self::Uploaded(ids) => call(ReadUploaded, (), Uploaded::of(ids)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://drive.google.com/drive/folders/1AbCdEfGhIjKlMnOpQrStUvWxYz_-012";

    fn files(source: PlaybackSource, source_url: &str, uploaded: &[&str]) -> PlaybackFiles {
        PlaybackFiles {
            source,
            source_url: source_url.to_string(),
            uploaded: uploaded.iter().map(|id| id.to_string()).collect(),
        }
    }

    #[test]
    fn only_what_is_chosen_is_played() {
        use PlaybackSource::{Drive, Uploaded};
        let both = Playlist::of(&files(Uploaded, LINK, &["a", "b", "a"]));
        let list = ["a", "b", "a"].map(str::to_string).to_vec();
        assert_eq!(both, Some(Playlist::Uploaded(list)));
        let drive = Playlist::of(&files(Drive, LINK, &["a"])).expect("a folder");
        assert!(matches!(&drive, Playlist::Folder { link, .. } if link.url == LINK));
        let again = files(Drive, &format!("{LINK}?usp=sharing"), &[]);
        assert!(drive.is_same(&Playlist::of(&again).expect("the same folder")));

        for nothing in [
            files(Drive, "", &["a"]),
            files(Drive, "https://example.com/x", &[]),
            files(Uploaded, LINK, &[]),
        ] {
            assert_eq!(Playlist::of(&nothing), None, "{nothing:?}");
        }
    }
}
