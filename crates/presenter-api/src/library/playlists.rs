//! The playlists: songs of a service in their order, with separators.

use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{Playlist, PlaylistEntry, PlaylistEntryId, PlaylistId, PresentationId};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListPlaylists = Get "/playlists" () => Vec<Playlist>;
    AddPlaylist = Post "/playlists" (ask: NewPlaylist) => Playlist;
    ReadPlaylist = Get "/playlists/{id}" (at: PlaylistId) => Playlist;
    EditPlaylist = Patch "/playlists/{id}" (at: PlaylistId, ask: PlaylistEdit) => Playlist;
    DeletePlaylist = Delete "/playlists/{id}" (at: PlaylistId);
    /// All entries, in their order.
    WriteEntries = Put "/playlists/{id}/entries" (at: PlaylistId, ask: Entries) => Playlist;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPlaylist {
    pub name: String,
    #[serde(default)]
    pub show_in_dashboard: bool,
}

/// None = as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_in_dashboard: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entries {
    pub entries: Vec<Entry>,
}

/// An entry as it is written; one that is in the playlist already keeps its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Entry {
    Presentation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_id: Option<PlaylistEntryId>,
        presentation_id: PresentationId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        midi_note: Option<u8>,
    },
    Separator {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_id: Option<PlaylistEntryId>,
        name: String,
    },
}

impl Entry {
    /// None = it was not in the playlist until now.
    #[must_use]
    pub const fn id(&self) -> Option<PlaylistEntryId> {
        match self {
            Self::Presentation { entry_id, .. } | Self::Separator { entry_id, .. } => *entry_id,
        }
    }

    /// A song that was not in the playlist until now.
    #[must_use]
    pub const fn song(presentation_id: PresentationId) -> Self {
        Self::Presentation {
            entry_id: None,
            presentation_id,
            midi_note: None,
        }
    }

    #[must_use]
    pub const fn separator(name: String) -> Self {
        Self::Separator {
            entry_id: None,
            name,
        }
    }
}

impl From<&PlaylistEntry> for Entry {
    fn from(entry: &PlaylistEntry) -> Self {
        let entry_id = Some(entry.id);
        match &entry.kind {
            PlaylistEntryKind::Presentation {
                presentation_id,
                midi_binding,
                ..
            } => Self::Presentation {
                entry_id,
                presentation_id: *presentation_id,
                midi_note: midi_binding.map(|binding| binding.note()),
            },
            PlaylistEntryKind::Separator { name } => Self::Separator {
                entry_id,
                name: name.clone(),
            },
        }
    }
}
