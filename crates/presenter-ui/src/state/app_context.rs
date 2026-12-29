//! What the parts of the operator's page share: [`AppContext`] and what belongs to it.

use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_core::{
    AbleSetStatusSnapshot, BiblePresentationId, PlaylistId, Presentation, PresentationId,
    SearchResult, StageDisplayLayout,
};

use super::{arrow_step, catalog, on_now, saves, session, slide_saves, song_load};
use crate::utils::moment::Moment;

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
    /// The song, the verse, the timers and the rest that is on.
    pub on_now: on_now::OnNow,
    /// The libraries, the playlists and the one that is open.
    pub catalog: catalog::Catalog,
    pub selected_presentation: RwSignal<Option<Presentation>>,
    /// The texts of slides the server does not have yet, of any song.
    pub slide_saves: slide_saves::Unsent,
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
    /// The song a Follow open just showed: its slide list lands on the stage
    /// slide, every other newly shown song opens at the top (#271, #853).
    pub follow_landing: StoredValue<Option<PresentationId>>,
    /// On a phone the open song lies over the lists (`state::phone_over`).
    pub song_open: RwSignal<bool>,
    /// The song that is to lie there once it is loaded.
    pub song_asked_for: StoredValue<Option<PresentationId>>,
    /// The same of Biblia: the open prepared presentation lies over its lists,
    /// its name while Pripravené shows it, the one a tap asked for and the one
    /// whose slides are on the page.
    pub prepared_open: RwSignal<bool>,
    pub prepared_name: RwSignal<Option<String>>,
    pub prepared_asked_for: StoredValue<Option<BiblePresentationId>>,
    pub prepared_shown: RwSignal<Option<BiblePresentationId>>,
    /// Taps fall on nothing for a moment (`state::tap_shield`).
    pub tap_shield: Moment,
    pub stage_layouts: RwSignal<Vec<StageDisplayLayout>>,
    pub stage_monitor_baseline: RwSignal<Option<(usize, usize)>>,
    pub toast_message: RwSignal<Option<String>>,
    pub toast_variant: RwSignal<String>,
    pub search_results: RwSignal<Vec<SearchResult>>,
    pub search_loading: RwSignal<bool>,
    pub ws_connected: RwSignal<bool>,
    /// #850 §6.1: the operator renders as a phone (`state::phone_shell`).
    pub phone_shell: RwSignal<bool>,
    pub ableset_status: RwSignal<Option<AbleSetStatusSnapshot>>,
    /// Bumped when the prepared Bible slides may have changed: the lists of
    /// them are read again.
    pub bible_presentations_version: RwSignal<u64>,
    /// The same for the list of nameplates.
    pub nameplates_version: RwSignal<u64>,
}

impl AppContext {
    pub fn new() -> Self {
        let view = session::get("view").unwrap_or_else(|| "worship".to_string());
        let mode = session::get("mode").unwrap_or_else(|| "live".to_string());

        Self {
            view: RwSignal::new(view),
            mode: RwSignal::new(mode),
            on_now: on_now::OnNow::new(),
            catalog: catalog::Catalog::of_the_tab(),
            selected_presentation: RwSignal::new(None),
            slide_saves: StoredValue::new(saves::Saves::default()),
            selected_presentation_id: RwSignal::new(song_load::of_the_tab()),
            selected_entry_index: RwSignal::new(None),
            shown_entry_index: StoredValue::new(None),
            song_to_start: StoredValue::new(arrow_step::SongToStart::default()),
            follow_pending: StoredValue::new(None),
            follow_landing: StoredValue::new(None),
            song_open: RwSignal::new(false),
            prepared_open: RwSignal::new(false),
            prepared_name: RwSignal::new(None),
            prepared_asked_for: StoredValue::new(None),
            prepared_shown: RwSignal::new(None),
            song_asked_for: StoredValue::new(None),
            tap_shield: Moment::new(),
            stage_layouts: RwSignal::new(Vec::new()),
            stage_monitor_baseline: RwSignal::new(load_baseline_from_storage()),
            toast_message: RwSignal::new(None),
            toast_variant: RwSignal::new("info".to_string()),
            search_results: RwSignal::new(Vec::new()),
            search_loading: RwSignal::new(false),
            ws_connected: RwSignal::new(false),
            phone_shell: RwSignal::new(false),
            ableset_status: RwSignal::new(None),
            bible_presentations_version: RwSignal::new(0),
            nameplates_version: RwSignal::new(0),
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
