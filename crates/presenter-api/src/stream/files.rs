//! What an element draws from a file: uploaded pictures and fonts, and the
//! films of a Google Drive folder the server keeps a copy of (#843).

use presenter_core::stream::{StreamAsset, StreamFont};
use presenter_core::PlaybackPlaylist;
use serde::{Deserialize, Serialize};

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
}

/// The link of a Google Drive folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub url: String,
}

/// None = only the folders the elements name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnyFolder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}
