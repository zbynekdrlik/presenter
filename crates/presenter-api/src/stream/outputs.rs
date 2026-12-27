//! An output is one address for OBS (`/stream/{slug}`) and what is on air there.

use presenter_core::{StreamOutputDef, StreamOutputSummary, StreamShowState};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListOutputs = Get "/stream/api/outputs" () => Vec<StreamOutputSummary>;
    AddOutput = Post "/stream/api/outputs" (ask: NewOutput) => StreamOutputSummary;
    EditOutput = Patch "/stream/api/outputs/{slug}" (at: String, ask: OutputEdit) => StreamOutputSummary;
    DeleteOutput = Delete "/stream/api/outputs/{slug}" (at: String);
    /// With all its scenes and what of them is on air.
    ReadOutput = Get "/stream/api/outputs/{slug}/def" (at: String, ask: InPreset) => StreamOutputDef;
    ShowScene = Put "/stream/api/outputs/{slug}/active-scene" (at: String, ask: BaseScene) => StreamShowState;
    ShowOverlay = Put "/stream/api/outputs/{slug}/overlays/{scene_id}" (at: (String, i64), ask: Overlay) => StreamShowState;
    /// Everything off.
    ClearOutput = Post "/stream/api/outputs/{slug}/clear" (at: String) => StreamShowState;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewOutput {
    pub slug: String,
    pub name: String,
}

/// None = as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_transition_ms: Option<u32>,
    /// How base scenes change; `Some(None)` = as the output does.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::sent"
    )]
    pub base_transition_ms: Option<Option<u32>>,
    /// The same for overlays.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::sent"
    )]
    pub overlay_transition_ms: Option<Option<u32>>,
}

/// None = the preset on air.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InPreset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<i64>,
}

/// None = no base scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaseScene {
    #[serde(default)]
    pub scene_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlay {
    pub active: bool,
}
