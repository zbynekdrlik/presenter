use crate::{
    slide::{ResolvedSlide, Slide as DomainSlide},
    stage_text_mode::StageTextMode,
    PlaylistId, PresentationId, SlideId,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Default stage layout code used across the application.
pub const DEFAULT_STAGE_LAYOUT_CODE: &str = "worship-snv";

/// API-driven stage layout code. The `/api/stage` endpoint and its gate
/// in `presenter-server` reference this code.
pub const API_STAGE_LAYOUT_CODE: &str = "api";

/// Ambient API layout (#799): the same `/api/stage` snapshot as
/// [`API_STAGE_LAYOUT_CODE`], rendered as fullscreen NDI/CG video with a clean
/// lyric overlay only while text is present.
pub const API_AMBIENT_STAGE_LAYOUT_CODE: &str = "api-ambient";

/// True for every layout fed by the `/api/stage` snapshot (`api`,
/// `api-ambient`). The ONE predicate every "is this an API layout?" check
/// must use (snapshot publish gates, broadcast skip, snapshot routing).
pub fn is_api_stage_layout(code: &str) -> bool {
    code == API_STAGE_LAYOUT_CODE || code == API_AMBIENT_STAGE_LAYOUT_CODE
}

/// Built-in stage display layouts exposed by the Presenter server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageDisplayLayout {
    pub code: String,
    pub name: String,
    pub description: String,
}

/// Why a stage layout cannot be chosen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StageLayoutRefusal {
    #[error("'{0}' is not an operator-selectable layout; it is served only at /ui/camera")]
    CameraCrew(String),
    #[error("unknown stage layout: {0}")]
    UnknownCode(String),
}

/// Its clients show it themselves; it is never the layout of the displays.
const CAMERA_CREW: &str = "camera-crew";

impl StageDisplayLayout {
    /// Returns the canonical layouts expected by the stage display endpoints.
    pub fn built_in() -> Vec<Self> {
        vec![
            Self::new(
                DEFAULT_STAGE_LAYOUT_CODE,
                "WORSHIP SNV",
                "Lyrics current/next line with group labels",
            ),
            Self::new(
                "worship-pp",
                "WORSHIP PP",
                "Lyrics view plus presentation overview sidebar",
            ),
            Self::new(
                "timer",
                "TIMER",
                "Countdown emphasis for service start cues",
            ),
            Self::new(
                "preach",
                "PREACH",
                "Stopwatch view for preacher with overtime indicator",
            ),
            Self::new(
                "ndi-fullscreen",
                "NDI FULLSCREEN",
                "Full viewport NDI video stream",
            ),
            Self::new("bible", "BIBLE", "Full-screen Bible passage display"),
            Self::new(
                "fulltext",
                "FULL TEXT",
                "Current slide's stage text auto-scaled across the whole screen",
            ),
            Self::api(),
            Self::api_ambient(),
            Self::new(
                "camera-crew",
                "CAMERA CREW",
                "Group-focused director / camera-crew monitor",
            ),
        ]
    }

    /// The API-driven stage layout (`API_STAGE_LAYOUT_CODE`). Infallible
    /// accessor so callers don't search `built_in()` and risk panicking on a
    /// missing entry.
    pub fn api() -> Self {
        Self::new("api", "API", "External API-driven stage display")
    }

    /// The ambient API layout (`API_AMBIENT_STAGE_LAYOUT_CODE`, #799).
    pub fn api_ambient() -> Self {
        Self::new(
            API_AMBIENT_STAGE_LAYOUT_CODE,
            "API + CG VIDEO",
            "Fullscreen NDI video with API lyrics overlaid only while text is present",
        )
    }

    /// The layout an api snapshot must carry when `code` is selected:
    /// `Some` for an API layout ([`is_api_stage_layout`]), `None` otherwise.
    /// Infallible and synchronous, so it can run under the stage-layout lock.
    pub fn api_layout_for(code: &str) -> Option<Self> {
        match code {
            API_STAGE_LAYOUT_CODE => Some(Self::api()),
            API_AMBIENT_STAGE_LAYOUT_CODE => Some(Self::api_ambient()),
            _ => None,
        }
    }

    /// The single source of truth for which layouts the OPERATOR may select —
    /// the layout picker, `POST /stage/layout` validation, and per-slide
    /// stage-layout markers (#515) all share this set. `camera-crew` is
    /// internal-only (served at /ui/camera) and excluded.
    pub fn operator_selectable() -> Vec<Self> {
        Self::built_in()
            .into_iter()
            .filter(|layout| layout.code != "camera-crew")
            .collect()
    }

    /// The layout somebody chose for the displays or for a slide (#515).
    ///
    /// # Errors
    /// Nobody can choose it.
    pub fn chosen(code: &str) -> Result<Self, StageLayoutRefusal> {
        let chosen = Self::built_in().into_iter().find(|one| one.code == code);
        let chosen = chosen.ok_or_else(|| StageLayoutRefusal::UnknownCode(code.to_string()))?;
        if chosen.code == CAMERA_CREW {
            return Err(StageLayoutRefusal::CameraCrew(chosen.code));
        }
        Ok(chosen)
    }

    fn new(code: &str, name: &str, description: &str) -> Self {
        Self {
            code: code.to_string(),
            name: name.to_string(),
            description: description.to_string(),
        }
    }
}

/// One upcoming distinct group name for camera-crew layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpcomingGroup {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagePlaylistEntry {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation_id: Option<PresentationId>,
    pub is_active: bool,
    pub entry_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageDisplaySlide {
    pub main: String,
    pub translation: String,
    pub stage: String,
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageDisplaySnapshot {
    pub layout: StageDisplayLayout,
    pub generated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation_id: Option<PresentationId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_song_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_slide_id: Option<SlideId>,
    pub current: Option<StageDisplaySlide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_slide_id: Option<SlideId>,
    pub next: Option<StageDisplaySlide>,
    pub timers: crate::timer::TimersOverview,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_position: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_slides: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<PlaylistId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_entries: Option<Vec<StagePlaylistEntry>>,
    /// Index of the active playlist entry (#496). Lets the worship-pp sidebar
    /// highlight/scroll the exact triggered OCCURRENCE when a set repeats a
    /// song. `None` for non-playlist snapshots; the sidebar then falls back to
    /// the first `is_active` entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_entry_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upcoming_groups: Vec<UpcomingGroup>,
    /// Which lyric text(s) an API layout shows (#799). Set only on api
    /// snapshots (`api` / `api-ambient`); `None` everywhere else, and absent
    /// from the JSON then, so non-api payloads are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_mode: Option<StageTextMode>,
    /// A song start waits for AbleSet (#1010): which song plays is not known,
    /// so the snapshot carries no song. Absent from the JSON otherwise. The
    /// operator's arrow keys do nothing meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub song_start_pending: bool,
}

impl From<&DomainSlide> for StageDisplaySlide {
    fn from(slide: &DomainSlide) -> Self {
        let content = &slide.content;
        Self {
            main: content.main.value().to_string(),
            translation: content.translation.value().to_string(),
            stage: content.stage.value().to_string(),
            group: content.group.as_ref().map(|g| g.name().to_string()),
            group_color: None,
        }
    }
}

impl From<&ResolvedSlide> for StageDisplaySlide {
    fn from(slide: &ResolvedSlide) -> Self {
        Self {
            main: slide.main.value().to_string(),
            translation: slide.translation.value().to_string(),
            stage: slide.stage.value().to_string(),
            group: slide
                .effective_group
                .as_ref()
                .map(|group| group.name().to_string()),
            group_color: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StageState {
    pub presentation_id: Option<PresentationId>,
    pub current_slide_id: Option<SlideId>,
    pub next_slide_id: Option<SlideId>,
    #[serde(default)]
    pub playlist_id: Option<PlaylistId>,
    /// Zero-based index of the triggered playlist entry. Disambiguates which
    /// occurrence is active when a set repeats a song (the same
    /// `presentation_id` appears in multiple entries). `None` for non-playlist
    /// triggers or legacy state written before #496.
    #[serde(default)]
    pub active_entry_index: Option<u32>,
}

impl StageState {
    pub fn new(
        presentation_id: Option<PresentationId>,
        current_slide_id: Option<SlideId>,
        next_slide_id: Option<SlideId>,
        playlist_id: Option<PlaylistId>,
    ) -> Self {
        Self {
            presentation_id,
            current_slide_id,
            next_slide_id,
            playlist_id,
            active_entry_index: None,
        }
    }

    /// Builder-style setter for the triggered playlist-entry index (#496).
    pub fn with_active_entry_index(mut self, index: Option<u32>) -> Self {
        self.active_entry_index = index;
        self
    }

    pub fn cleared() -> Self {
        Self::new(None, None, None, None)
    }
}

impl StageDisplaySnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        layout: StageDisplayLayout,
        generated_at: DateTime<Utc>,
        presentation_id: Option<PresentationId>,
        presentation_name: Option<String>,
        library_name: Option<String>,
        song_name: Option<String>,
        song_number: Option<String>,
        next_song_name: Option<String>,
        current_slide_id: Option<SlideId>,
        current: Option<StageDisplaySlide>,
        next_slide_id: Option<SlideId>,
        next: Option<StageDisplaySlide>,
        timers: crate::timer::TimersOverview,
        latency_ms: Option<f64>,
        current_position: Option<u32>,
        total_slides: Option<u32>,
        playlist_id: Option<PlaylistId>,
        playlist_name: Option<String>,
        playlist_entries: Option<Vec<StagePlaylistEntry>>,
        upcoming_groups: Vec<UpcomingGroup>,
    ) -> Self {
        Self {
            layout,
            generated_at,
            presentation_id,
            presentation_name,
            library_name,
            song_name,
            song_number,
            next_song_name,
            current_slide_id,
            current,
            next_slide_id,
            next,
            timers,
            latency_ms,
            current_position,
            total_slides,
            playlist_id,
            playlist_name,
            playlist_entries,
            active_entry_index: None,
            upcoming_groups,
            text_mode: None,
            song_start_pending: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_selectable_excludes_only_camera_crew() {
        let selectable = StageDisplayLayout::operator_selectable();
        assert_eq!(selectable.len(), StageDisplayLayout::built_in().len() - 1);
        assert!(!selectable.iter().any(|layout| layout.code == "camera-crew"));
        assert!(selectable.iter().any(|layout| layout.code == "fulltext"));
    }

    #[test]
    fn camera_crew_and_an_unknown_layout_cannot_be_chosen() {
        let chosen = |code| StageDisplayLayout::chosen(code).map(|layout| layout.code);
        assert_eq!(chosen("fulltext"), Ok("fulltext".to_string()));
        assert_eq!(chosen("api-ambient"), Ok("api-ambient".to_string()));
        assert_eq!(
            chosen("camera-crew").unwrap_err().to_string(),
            "'camera-crew' is not an operator-selectable layout; it is served only at /ui/camera"
        );
        assert_eq!(
            chosen("nope").unwrap_err().to_string(),
            "unknown stage layout: nope"
        );
    }

    #[test]
    fn built_in_layouts_cover_expected_variants() {
        let layouts = StageDisplayLayout::built_in();
        assert_eq!(layouts.len(), 10);
        let codes: Vec<_> = layouts.iter().map(|layout| layout.code.as_str()).collect();
        assert!(codes.contains(&DEFAULT_STAGE_LAYOUT_CODE));
        assert!(codes.contains(&"worship-pp"));
        assert!(codes.contains(&"timer"));
        assert!(codes.contains(&"preach"));
        assert!(codes.contains(&"ndi-fullscreen"));
        assert!(codes.contains(&"bible"));
        assert!(codes.contains(&"fulltext"));
        assert!(codes.contains(&"api"));
        assert!(codes.contains(&"api-ambient"));
        assert!(codes.contains(&"camera-crew"));
    }

    #[test]
    fn api_layout_predicate_covers_exactly_api_and_ambient() {
        assert!(is_api_stage_layout("api"));
        assert!(is_api_stage_layout("api-ambient"));
        for code in ["worship-snv", "ndi-fullscreen", "camera-crew", "", "API"] {
            assert!(
                !is_api_stage_layout(code),
                "{code} must not be an API layout"
            );
        }
    }

    #[test]
    fn api_layout_for_maps_each_api_code_to_its_own_layout() {
        assert_eq!(
            StageDisplayLayout::api_layout_for("api").map(|l| l.code),
            Some("api".to_string())
        );
        assert_eq!(
            StageDisplayLayout::api_layout_for("api-ambient").map(|l| l.code),
            Some("api-ambient".to_string())
        );
        assert!(StageDisplayLayout::api_layout_for("worship-snv").is_none());
    }
}

#[cfg(test)]
mod camera_crew_tests {
    use super::*;

    #[test]
    fn upcoming_group_round_trips_through_json() {
        let g = UpcomingGroup {
            name: "Verse 1".to_string(),
        };
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(json, r#"{"name":"Verse 1"}"#);
        let back: UpcomingGroup = serde_json::from_str(&json).unwrap();
        assert_eq!(back, g);
    }

    #[test]
    fn built_in_layouts_include_camera_crew() {
        let codes: Vec<String> = StageDisplayLayout::built_in()
            .into_iter()
            .map(|l| l.code)
            .collect();
        assert!(codes.iter().any(|c| c == "camera-crew"), "codes={codes:?}");
    }

    #[test]
    fn stage_display_snapshot_omits_empty_upcoming_groups_in_json() {
        let now = chrono::Utc::now();
        let layout = StageDisplayLayout::built_in().into_iter().next().unwrap();
        let snap = StageDisplaySnapshot::new(
            layout,
            now,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            crate::timer::TimersOverview::demo(now),
            None,
            None,
            None,
            None,
            None,
            None,
            Vec::new(), // upcoming_groups (NEW positional arg)
        );
        let json = serde_json::to_string(&snap).unwrap();
        assert!(
            !json.contains("upcomingGroups"),
            "empty upcoming_groups must not serialize: {json}"
        );
    }
}
