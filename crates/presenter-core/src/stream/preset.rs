//! Composition presets (#1022): a preset is a whole set of scenes for every
//! output. Each scene is OWNED by one preset; a preset shows its own scenes and
//! scenes LINKED (shared) from the preset they were created from. Switching the
//! active preset changes every output at once; creating one activates nothing.

use serde::{Deserialize, Serialize};

/// The longest preset name, in characters (the scene-name cap).
pub const STREAM_PRESET_NAME_MAX: usize = 100;

/// One preset row, as listed by `GET /stream/api/presets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPresetSummary {
    pub id: i64,
    pub name: String,
    /// Exactly one preset is active per site: the one every output shows.
    pub is_active: bool,
    pub position: i32,
}

/// The preset a linked scene comes from (the scene's owner).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPresetRef {
    pub id: i64,
    pub name: String,
}

/// A preset name, trimmed: 1..=[`STREAM_PRESET_NAME_MAX`] characters.
pub fn preset_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > STREAM_PRESET_NAME_MAX {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_name_trims_and_bounds() {
        assert_eq!(preset_name("  SNV "), Some("SNV".to_string()));
        assert_eq!(preset_name("   "), None);
        assert_eq!(preset_name(&"á".repeat(100)), Some("á".repeat(100)));
        assert_eq!(preset_name(&"á".repeat(101)), None);
    }

    #[test]
    fn summary_serialises_camel_case() {
        let s = StreamPresetSummary {
            id: 3,
            name: "PP".into(),
            is_active: true,
            position: 1,
        };
        let json = serde_json::to_value(&s).unwrap_or_default();
        assert_eq!(json["isActive"], true);
        assert_eq!(json["name"], "PP");
    }
}
