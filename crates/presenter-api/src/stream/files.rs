//! What an element draws from a file: uploaded pictures and fonts, and what
//! Playback plays, from a Google Drive folder the server keeps a copy of (#843) or
//! uploaded (#1202).

use presenter_core::stream::{StreamAsset, StreamFont};
use presenter_core::{PlaybackPart, PlaybackPlaylist};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::OneFile;

crate::endpoints! {
    ListAssets = Get "/stream/api/assets" () => Vec<StreamAsset>;
    AddAsset = Post "/stream/assets" (ask: OneFile) => StreamAsset;
    /// Refused while an element draws it.
    DeleteAsset = Delete "/stream/assets/{id}" (at: i64);
    ListFonts = Get "/stream/api/fonts" () => Vec<StreamFont>;
    AddFont = Post "/stream/fonts" (ask: OneFile) => StreamFont;
    /// Refused while a text is written in it.
    DeleteFont = Delete "/stream/fonts/{id}" (at: i64);
    ReadPlayback = Get "/stream/api/playback" (ask: Folder) => PlaybackPlaylist;
    /// 202: the folder is read again in the background.
    RefreshPlayback = Post "/stream/api/playback/refresh" (ask: AnyFolder);
    /// Those of the named files that are there, in the order of their names.
    ReadUploaded = Get "/stream/api/playback/uploaded" (ask: Uploaded) => PlaybackPlaylist;
    /// A file for Playback will come. The page says what its pieces will name, so
    /// asking again when the answer was lost begins no other upload.
    BeginUpload = Put "/stream/api/playback/uploads/{id}" (at: Uuid, ask: NewUpload);
    /// The piece that begins at this byte. A film may be larger than one request
    /// through the tunnel. The same piece again changes nothing: a page that did
    /// not hear the answer simply sends it once more.
    SendPiece = Post "/stream/api/playback/uploads/{id}/{from}" (at: (Uuid, u64), ask: OneFile) => Arrived;
    /// It will not be finished.
    StopUpload = Delete "/stream/api/playback/uploads/{id}" (at: Uuid);
}

/// The most one piece of an upload has.
pub const PIECE_BYTES: u64 = 4 * 1024 * 1024;

/// The link of a Google Drive folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub url: String,
}

/// Uploaded files by their ids, which have only letters and digits: `<id>.<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uploaded {
    ids: String,
}

impl Uploaded {
    #[must_use]
    pub fn of(ids: &[String]) -> Self {
        Self { ids: ids.join(".") }
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.ids.split('.').filter(|id| !id.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewUpload {
    /// As it is called where it comes from.
    pub name: String,
    /// In bytes.
    pub size: u64,
    pub part: PlaybackPart,
}

/// How far an upload is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Arrived {
    /// From here on the next piece.
    pub bytes: u64,
    /// The file, once all of it is here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
}

/// None = only the folders the elements name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnyFolder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}
