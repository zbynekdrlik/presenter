//! The stage: what is on it, how its displays show it and who is connected.

use presenter_core::{
    PlaylistId, PresentationId, SlideId, StageClientSnapshot, StageDisplayLayout,
    StageDisplaySnapshot, StageTextMode,
};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ReadLayouts = Get "/stage-displays" () => Vec<StageDisplayLayout>;
    /// The layout the displays show now.
    ReadLayout = Get "/stage/layout" () => Selected;
    SelectLayout = Post "/stage/layout" (ask: Code) => Selected;
    /// The displays that are on, and what each of them told of itself.
    ReadConnections = Get "/stage/connections" () => Vec<StageClientSnapshot>;
    ReadSnapshot = Get "/stage/snapshot" (ask: InLayout) => StageDisplaySnapshot;
    ShowSlide = Post "/stage/state" (ask: SlideOnStage);
    /// The texts of another program (SongPlayer), shown in the layouts `api`.
    ShowTexts = Put "/api/stage" (ask: Texts);
    ClearStage = Post "/stage/clear" ();
    /// Whether the service is being broadcast: the displays light their "live".
    ReadBroadcastLive = Get "/stage/broadcast-live" () => BroadcastLive;
    SetBroadcastLive = Patch "/stage/broadcast-live" (ask: BroadcastLive);
    /// Which text of a song the stage of another program shows (#799).
    ReadTextMode = Get "/stage/text-mode" () => TextMode;
    SetTextMode = Put "/stage/text-mode" (ask: TextMode) => TextMode;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Selected {
    pub code: String,
    pub layout: StageDisplayLayout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    pub code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InLayout {
    /// None = the one the displays show now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
}

impl InLayout {
    #[must_use]
    pub fn of(code: &str) -> Self {
        let layout = Some(code.to_string());
        Self { layout }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideOnStage {
    pub presentation_id: PresentationId,
    pub current_slide_id: SlideId,
    /// None = the one after it in the song.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_slide_id: Option<SlideId>,
    /// The song goes on with the playlist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<PlaylistId>,
    /// Which entry of the playlist it is: a song may be in it twice (#496).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_index: Option<u32>,
}

/// Everything that is left out is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Texts {
    pub current_text: String,
    pub next_text: String,
    pub current_translation: String,
    pub next_translation: String,
    pub current_group: String,
    pub next_group: String,
    pub current_song: String,
    pub next_song: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroadcastLive {
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextMode {
    pub mode: StageTextMode,
}
