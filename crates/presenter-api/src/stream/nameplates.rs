//! The names of guests at the bottom of the picture (#779), and the one on air.

use presenter_core::{ActiveNameplate, Nameplate, NameplateSource};
use serde::{Deserialize, Serialize};

use super::Order;

crate::endpoints! {
    ListNameplates = Get "/stream/api/outputs/{slug}/nameplates" (at: String) => Vec<Nameplate>;
    AddNameplate = Post "/stream/api/outputs/{slug}/nameplates" (at: String, ask: PlateText) => Nameplate;
    OrderNameplates = Put "/stream/api/outputs/{slug}/nameplates/order" (at: String, ask: Order);
    EditNameplate = Patch "/stream/api/nameplates/{id}" (at: i64, ask: PlateText) => Nameplate;
    DeleteNameplate = Delete "/stream/api/nameplates/{id}" (at: i64);
    ReadShown = Get "/stream/api/outputs/{slug}/nameplates/active" (at: String) => Option<ActiveNameplate>;
    Show = Put "/stream/api/outputs/{slug}/nameplates/active" (at: String, ask: Shown) => Option<ActiveNameplate>;
    /// What the editor draws while nothing is on air.
    ReadSample = Get "/stream/api/outputs/{slug}/nameplates/sample" (at: String) => Option<ActiveNameplate>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlateText {
    pub primary_text: String,
    #[serde(default)]
    pub secondary_text: String,
}

/// No source = nothing on air.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    #[serde(default)]
    pub source: Option<NameplateSource>,
    /// Which person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
}

impl Shown {
    pub const NOTHING: Self = Self {
        source: None,
        id: None,
    };
    /// The song on the stage.
    pub const SONG: Self = Self {
        source: Some(NameplateSource::Song),
        id: None,
    };

    #[must_use]
    pub const fn person(id: i64) -> Self {
        Self {
            source: Some(NameplateSource::Person),
            id: Some(id),
        }
    }
}
