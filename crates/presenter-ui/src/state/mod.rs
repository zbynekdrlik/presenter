pub mod arrow_step;
pub mod bible;
pub mod bible_console;
pub mod bible_console_pick;
pub mod bible_console_prepared;
pub mod bible_console_search;
pub mod bible_console_shown;
pub mod bible_console_step;
pub mod bible_console_suggested;
pub mod bible_console_tips;
pub mod bible_grid;
pub mod bible_translations;
pub mod catalog;
pub mod global_keys;
pub mod guest;
pub mod interpreter;
pub mod interpreter_places;
pub mod interpreter_strip;
pub mod interpreter_view;
pub mod interpreter_words;
pub mod keyboard_inset;
pub mod operator;
pub mod phone_shell;
pub mod playlist_edit;
pub mod reading_plan;
pub mod sermon_edit;
pub mod sermon_list;
pub mod server_clock;
pub mod session;
pub mod show_slide;
pub mod slide_columns;
pub mod song_load;
pub mod stage;
pub mod study;
pub mod study_audio;
pub mod study_bookmarks;
pub mod study_compare;
pub mod study_field;
pub mod study_history;
pub mod study_measures;
pub mod study_people;
pub mod study_place_story;
pub mod study_places;
pub mod study_range;
pub mod study_recent;
pub mod study_search;
pub mod study_sheet;
pub mod study_text_size;
pub mod study_video;
pub mod study_word;
pub mod tablet;
#[cfg(test)]
pub mod test_ids;
pub mod ui_usage;
pub mod view_nav;
pub mod wall_tap;

use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_core::{
    BibleBroadcast, BibleSlideOutput, PlaylistId, Presentation, PresentationId, SearchResult,
    StageClientSnapshot, StageDisplayLayout, StageDisplaySnapshot, StageTextMode, TimersOverview,
};

use crate::api::settings::AbleSetStatusSnapshot;

/// Load stage monitor baseline from persistent storage.
fn load_baseline_from_storage() -> Option<(usize, usize)> {
    let connected = session::get_persistent("stageMonitorBaselineConnected")
        .and_then(|s| s.parse::<usize>().ok())?;
    let issues = session::get_persistent("stageMonitorBaselineIssues")
        .and_then(|s| s.parse::<usize>().ok())?;
    Some((connected, issues))
}

/// Save stage monitor baseline to persistent storage.
pub fn save_baseline_to_storage(connected: usize, issues: usize) {
    session::set_persistent("stageMonitorBaselineConnected", &connected.to_string());
    session::set_persistent("stageMonitorBaselineIssues", &issues.to_string());
}

/// An AbleSet Follow open in flight (#853): the stage's song being fetched.
/// The selection moves only when the song arrives, so this records the open
/// until then (`components/stage_follow.rs`).
#[derive(Clone, Debug)]
pub struct FollowPending {
    /// Unique per open: a newer open replaces it, a stale one clears it; only
    /// an answer carrying the current token may be applied.
    pub token: u64,
    pub presentation_id: PresentationId,
    /// The selected song when the open started; the operator picking another
    /// song meanwhile cancels it. A failed load that moves the selection
    /// re-points it (`song_load::give_up_now`), since that move is no pick.
    pub selected_at_start: Option<PresentationId>,
    /// The Follow ON click: may open in Edit mode too (Follow must still be
    /// on when the song arrives).
    pub forced: bool,
    /// The stage's playlist occurrence (#496), applied with the song.
    pub entry_index: Option<u32>,
    /// `Date.now()` when the song was last requested; an open still waiting
    /// long after (a hung or very slow request) is requested again by the
    /// next stage change, under the same token.
    pub started_ms: f64,
    /// Bumped each time the song is requested again: only a failure of the
    /// latest request ends the open (an older one may fail while the newer
    /// one is still on its way).
    pub request: u32,
    /// The library or playlist open when this started: a pick by the operator
    /// since then keeps Follow's library step out. Follow's own library step
    /// moves it along, so it never counts as a pick.
    pub opened_at_start: Option<catalog::Opened>,
}

/// Whether `id` is still the selected song. A late fetch for a song the
/// operator or Follow has since replaced must not be shown (#853).
pub fn is_still_selected(selected: RwSignal<Option<PresentationId>>, id: PresentationId) -> bool {
    selected.get_untracked() == Some(id)
}

/// What the parts of the operator's page share. It holds signals only, so it is
/// `Copy`: a handler takes the whole of it.
#[derive(Clone, Copy)]
pub struct AppContext {
    pub view: RwSignal<String>,
    pub mode: RwSignal<String>,
    /// The libraries, the playlists and the one that is open.
    pub catalog: catalog::Catalog,
    pub selected_presentation: RwSignal<Option<Presentation>>,
    pub selected_presentation_id: RwSignal<Option<PresentationId>>,
    /// #496: index of the playlist entry the operator selected/triggered, so a
    /// repeated song's correct OCCURRENCE is sent to the server. `None` when the
    /// selection came from a library (no playlist position).
    pub selected_entry_index: RwSignal<Option<u32>>,
    /// The playlist occurrence of the song actually SHOWN (#496, #853): what
    /// a click that cannot be shown restores, even when another click is
    /// still loading.
    pub shown_entry_index: StoredValue<Option<u32>>,
    /// The song → may start from an empty stage (#1010).
    pub song_to_start: StoredValue<arrow_step::SongToStart>,
    /// The AbleSet Follow open in flight, if any (#853).
    pub follow_pending: StoredValue<Option<FollowPending>>,
    /// The last stage snapshot Follow acts on: every frame except a
    /// songplayer push to an API layout (a frame with no song, #799), which
    /// would otherwise hide the stage song from the catch-up paths.
    pub follow_stage: StoredValue<Option<StageDisplaySnapshot>>,
    /// The song a Follow open just showed: its slide list lands on the stage
    /// slide, every other newly shown song opens at the top (#271, #853).
    pub follow_landing: StoredValue<Option<PresentationId>>,
    pub stage_snapshot: RwSignal<Option<StageDisplaySnapshot>>,
    pub stage_layout_code: RwSignal<String>,
    pub stage_layouts: RwSignal<Vec<StageDisplayLayout>>,
    /// #799: which lyric text(s) the API stage layouts show.
    pub stage_text_mode: RwSignal<StageTextMode>,
    pub timers: RwSignal<Option<TimersOverview>>,
    pub broadcast_live: RwSignal<bool>,
    pub stage_connections: RwSignal<Vec<StageClientSnapshot>>,
    pub stage_monitor_baseline: RwSignal<Option<(usize, usize)>>,
    pub toast_message: RwSignal<Option<String>>,
    pub toast_variant: RwSignal<String>,
    pub search_results: RwSignal<Vec<SearchResult>>,
    pub search_loading: RwSignal<bool>,
    pub ws_connected: RwSignal<bool>,
    /// #850 §6.1: the operator renders as a phone (`state::phone_shell`).
    pub phone_shell: RwSignal<bool>,
    pub ableset_status: RwSignal<Option<AbleSetStatusSnapshot>>,
    /// Active bible broadcast passage
    pub active_bible_broadcast: RwSignal<Option<BibleBroadcast>>,
    /// #850 B2a: the slide on the wall right now (`BibleSlide` events, the
    /// console's own shows, `GET /bible/active-slide`); the on-air strip.
    pub active_bible_slide: RwSignal<Option<BibleSlideOutput>>,
    /// Bumped when a BibleSlidesChanged event arrives, so Bible page can re-fetch
    pub bible_presentations_version: RwSignal<u64>,
    /// #852 C4: the verse suggestions heard from the mics (`BibleSuggestions`
    /// events, `GET /bible/suggestions` on every connect), newest first.
    pub bible_suggestions:
        RwSignal<Vec<presenter_core::listen::detect::suggestions::SuggestionDto>>,
    /// #1043: who needs the transcript (`TranscriptionDemand` events,
    /// `GET /bible/suggestions/tips` on every connect); this browser's AI-tips
    /// switch = its operator id in `tips_operators`.
    pub transcription_demand: RwSignal<presenter_core::listen::ai_tips::TranscriptionDemand>,
}

impl AppContext {
    pub fn new() -> Self {
        let view = session::get("view").unwrap_or_else(|| "worship".to_string());
        let mode = session::get("mode").unwrap_or_else(|| "live".to_string());

        Self {
            view: RwSignal::new(view),
            mode: RwSignal::new(mode),
            catalog: catalog::Catalog::of_the_tab(),
            selected_presentation: RwSignal::new(None),
            selected_presentation_id: RwSignal::new(song_load::of_the_tab()),
            selected_entry_index: RwSignal::new(None),
            shown_entry_index: StoredValue::new(None),
            song_to_start: StoredValue::new(arrow_step::SongToStart::default()),
            follow_pending: StoredValue::new(None),
            follow_stage: StoredValue::new(None),
            follow_landing: StoredValue::new(None),
            stage_snapshot: RwSignal::new(None),
            stage_layout_code: RwSignal::new(String::new()),
            stage_layouts: RwSignal::new(Vec::new()),
            stage_text_mode: RwSignal::new(StageTextMode::default()),
            timers: RwSignal::new(None),
            broadcast_live: RwSignal::new(false),
            stage_connections: RwSignal::new(Vec::new()),
            stage_monitor_baseline: RwSignal::new(load_baseline_from_storage()),
            toast_message: RwSignal::new(None),
            toast_variant: RwSignal::new("info".to_string()),
            search_results: RwSignal::new(Vec::new()),
            search_loading: RwSignal::new(false),
            ws_connected: RwSignal::new(false),
            phone_shell: RwSignal::new(false),
            ableset_status: RwSignal::new(None),
            active_bible_broadcast: RwSignal::new(None),
            active_bible_slide: RwSignal::new(None),
            bible_presentations_version: RwSignal::new(0),
            bible_suggestions: RwSignal::new(Vec::new()),
            transcription_demand: RwSignal::new(Default::default()),
        }
    }

    pub fn show_toast(&self, msg: &str, variant: &str) {
        show_toast_on(self.toast_message, self.toast_variant, msg, variant);
    }

    /// Change the entries of a playlist; the operator is told when it failed.
    pub fn change_playlist(
        self,
        playlist: PlaylistId,
        change: impl FnOnce(&mut Vec<Entry>) + 'static,
    ) {
        leptos::task::spawn_local(async move {
            if let Err(err) = self.catalog.change_entries(playlist, change).await {
                self.show_toast(&format!("Playlist sa nezmenil: {err}"), "error");
            }
        });
    }
}

/// [`AppContext::show_toast`] for code that holds only the two toast signals.
pub fn show_toast_on(
    toast: RwSignal<Option<String>>,
    toast_variant: RwSignal<String>,
    msg: &str,
    variant: &str,
) {
    toast_variant.set(variant.to_string());
    toast.set(Some(msg.to_string()));
}

impl Default for AppContext {
    fn default() -> Self {
        Self::new()
    }
}
