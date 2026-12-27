//! A preset is a set of scenes that all outputs show at once (#1022). A new one
//! links the scenes of another; `ForkScene` makes a linked scene its own copy.

use presenter_core::{StreamPresetSummary, StreamSceneDef};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListPresets = Get "/stream/api/presets" () => Vec<StreamPresetSummary>;
    AddPreset = Post "/stream/api/presets" (ask: NewPreset) => StreamPresetSummary;
    RenamePreset = Patch "/stream/api/presets/{id}" (at: i64, ask: PresetName) => StreamPresetSummary;
    DeletePreset = Delete "/stream/api/presets/{id}" (at: i64);
    /// It is on air on every output from now.
    SwitchPreset = Post "/stream/api/presets/{id}/switch" (at: i64) => StreamPresetSummary;
    ForkScene = Post "/stream/api/presets/{id}/scenes/{scene_id}/fork" (at: (i64, i64)) => StreamSceneDef;
    /// Drops the own copy, links the original again.
    ReshareScene = Post "/stream/api/presets/{id}/scenes/{scene_id}/reshare" (at: (i64, i64));
    UnlinkScene = Delete "/stream/api/presets/{id}/scenes/{scene_id}" (at: (i64, i64));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPreset {
    pub name: String,
    /// Whose scenes it links; None = it starts empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_preset_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetName {
    pub name: String,
}
