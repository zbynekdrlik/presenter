//! The nameplates of an output: the list, and the one that is on.

use serde::{Deserialize, Serialize};

/// A lower-third **nameplate** (#779) — one of the short texts in the plate
/// list, one of which is on air at a time. A `Person` plate is a persisted row
/// (`primary` = name, `secondary` = role, e.g. "pastor"); the `Song` plate is
/// VIRTUAL (id-less, always available) — its texts are resolved server-side from
/// the live stage snapshot (current song title + library) at show time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameplateKind {
    Person,
    Song,
}

impl NameplateKind {
    /// The stored `stream_nameplates.kind` column value.
    pub fn as_str(&self) -> &'static str {
        match self {
            NameplateKind::Person => "person",
            NameplateKind::Song => "song",
        }
    }

    /// Parse a stored `stream_nameplates.kind` value; `None` for a corrupt row.
    pub fn from_db(value: &str) -> Option<NameplateKind> {
        match value {
            "person" => Some(NameplateKind::Person),
            "song" => Some(NameplateKind::Song),
            _ => None,
        }
    }
}

/// One lower-third **nameplate** (#779) in an output's plate list. A `Person`
/// plate is a `stream_nameplates` row (`primary_text` = name, `secondary_text` =
/// role); the virtual `Song` plate is never a row and never appears here — it is
/// offered separately by the editor / Companion. Ordered by `sort_order`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Nameplate {
    pub id: i64,
    pub kind: NameplateKind,
    pub primary_text: String,
    pub secondary_text: String,
    pub sort_order: i32,
}

/// Where an on-air plate's text comes from — a persisted `Person` row (by id) or
/// the virtual `Song` plate (resolved from the live stage snapshot at show time).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameplateSource {
    Person,
    Song,
}

/// The runtime "which plate is on air" snapshot for one output (#779). Held
/// in-memory (NOT persisted — a restart must never pop a plate back on air) and
/// broadcast as the payload of [`crate::live::LiveEvent::StreamNameplate`]'s
/// `active` field. `primary`/`secondary` are RESOLVED at show time (a person row,
/// or the current song title + library). `seq` is a monotonic generation so a
/// newer show cancels an older auto-hide and the output keys its enter/leave
/// layers without colliding on a re-show of the same plate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveNameplate {
    pub source: NameplateSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nameplate_id: Option<i64>,
    pub primary: String,
    pub secondary: String,
    pub seq: u64,
}
