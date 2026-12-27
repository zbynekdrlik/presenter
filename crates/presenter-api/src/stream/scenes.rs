//! The scenes of an output and the elements drawn in them.

use presenter_core::{SceneKind, StreamElementDef, StreamElementProps, StreamSceneDef};
use serde::{Deserialize, Serialize};

use super::Order;

crate::endpoints! {
    AddScene = Post "/stream/api/outputs/{slug}/scenes" (at: String, ask: NewScene) => StreamSceneDef;
    OrderScenes = Put "/stream/api/outputs/{slug}/scenes/order" (at: String, ask: SceneOrder);
    EditScene = Patch "/stream/api/scenes/{id}" (at: i64, ask: SceneEdit) => StreamSceneDef;
    DeleteScene = Delete "/stream/api/scenes/{id}" (at: i64);
    AddElement = Post "/stream/api/scenes/{scene_id}/elements" (at: i64, ask: StreamElementProps) => StreamElementDef;
    /// From the back to the front.
    OrderElements = Put "/stream/api/scenes/{scene_id}/elements/order" (at: i64, ask: Order);
    EditElement = Patch "/stream/api/elements/{id}" (at: i64, ask: StreamElementProps) => StreamElementDef;
    DeleteElement = Delete "/stream/api/elements/{id}" (at: i64);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewScene {
    pub name: String,
    pub kind: SceneKind,
    /// None = into the preset on air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<i64>,
}

/// None = as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SceneEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `Some(None)` = as the output does.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::sent"
    )]
    pub transition_ms: Option<Option<u32>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneOrder {
    /// All scenes of the output.
    pub ids: Vec<i64>,
    /// None = in the preset on air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<i64>,
}
