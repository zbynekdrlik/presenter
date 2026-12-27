//! Bible broadcast / slide-output state owned by [`AppState`].
//!
//! Groups the Bible-related fields that were previously inline on `AppState`:
//!
//! - `broadcast`: current active Bible passage broadcast (legacy `/bible/active`)
//! - `slide_output`: single-source-of-truth Bible slide output
//! - `nlt`: the NLT API client serving the remote `eng-nlt` translation (#826)
//! - `study_audio`: the study page's read-aloud (#1051)
//!
//! Pure relocation: the two `Arc<RwLock<_>>` handles keep their exact types, so
//! the documented single-lock-at-a-time acquisition policy (see the `state`
//! module docs) is unchanged. `clear_bible_broadcast` still acquires `broadcast`
//! and `slide_output` in two separate scoped blocks (one lock held at a time),
//! exactly as before.
//!
//! #1009: `wall_order` is the one lock held ACROSS those two, the live events
//! and the Resolume hand-over, so a tap's check and its change are one step and
//! every output sees the changes in the same order. It is always taken FIRST:
//! nothing that holds another lock may wait for it.

use std::sync::Arc;
use std::time::Instant;

use super::bible_shown::ShownToday;
use crate::bible_remote::NltClient;
use crate::config::ServerConfig;
use crate::place_story::PlaceStories;
use crate::study_audio::StudyAudio;
use crate::talk_summary::TalkSummaries;
use presenter_core::bible::wall_order::WallOrder;
use presenter_core::listen::detect::suggestions::SuggestionList;
use presenter_core::{BibleBroadcast, BibleSlideOutput};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

/// Owns the Bible broadcast / slide-output state.
///
/// `Clone` shares the `Arc<RwLock<_>>` handles.
#[derive(Clone)]
pub(crate) struct BibleManager {
    /// Current active Bible passage broadcast (legacy `/bible/active`).
    pub(crate) broadcast: Arc<RwLock<Option<BibleBroadcast>>>,
    /// Single-source-of-truth Bible slide output.
    pub(crate) slide_output: Arc<RwLock<Option<BibleSlideOutput>>>,
    /// #1009: the order of the wall's changes, held while one is made.
    pub(crate) wall_order: Arc<Mutex<WallOrder>>,
    /// #1009: the start of the server's clock the order is kept in.
    started: Instant,
    /// #850 B2d: "Táto bohoslužba", the verses shown on the wall today.
    pub(crate) shown_today: Arc<RwLock<ShownToday>>,
    /// #852 C4: the verse suggestions heard from the mics (std mutex, never
    /// held across an `.await`).
    pub(crate) suggestions: Arc<std::sync::Mutex<SuggestionList>>,
    /// #826: the NLT API client (with its in-memory verse cache), shared by
    /// every clone — see `state/bible_source.rs`.
    pub(crate) nlt: Arc<NltClient>,
    /// #921: one `PUT /bible/preferences` read-apply-store at a time, so two
    /// quick saves (the settings' preferred lists, the console's auto-save)
    /// never overwrite each other's fields.
    pub(crate) preferences_write: Arc<Mutex<()>>,
    /// #1150: one change of a plain presentation's slides at a time
    /// (`state/bible_slides.rs`), so two made at once are both kept.
    pub(crate) slides_write: Arc<Mutex<()>>,
    /// The same for a sermon's slides (`state/sermons/slides.rs`). It may wait
    /// for a translation over the internet, plain presentations must not.
    pub(crate) sermon_slides_write: Arc<Mutex<()>>,
    /// #1051: the Bible read aloud in the study page (Soniox TTS + its durable cache).
    pub(crate) study_audio: Arc<StudyAudio>,
    /// #1080: the summaries of recorded talks (settings + one job at a time).
    pub(crate) talk: Arc<TalkSummaries>,
    /// #1089: the place stories of the study reader (settings + jobs).
    pub(crate) stories: Arc<PlaceStories>,
}

impl BibleManager {
    /// Build a fresh manager with empty broadcast/slide-output state.
    pub(crate) fn new(config: &ServerConfig) -> Self {
        Self {
            broadcast: Arc::new(RwLock::new(None)),
            slide_output: Arc::new(RwLock::new(None)),
            // The id is new for every start, so nothing sent to an earlier
            // one applies here, and a restart is no change of the wall.
            wall_order: Arc::new(Mutex::new(WallOrder::new(Uuid::new_v4().to_string()))),
            started: Instant::now(),
            shown_today: Arc::new(RwLock::new(ShownToday::default())),
            suggestions: Arc::new(std::sync::Mutex::new(SuggestionList::new())),
            nlt: Arc::new(NltClient::new(config.nlt.clone())),
            preferences_write: Arc::new(Mutex::new(())),
            slides_write: Arc::new(Mutex::new(())),
            sermon_slides_write: Arc::new(Mutex::new(())),
            study_audio: Arc::new(StudyAudio::new(config.study_audio.clone())),
            talk: Arc::new(TalkSummaries::new(config.talk.clone())),
            stories: Arc::new(PlaceStories::new(config.place_stories.clone())),
        }
    }

    /// The server's own clock (#1009): monotonic, so nobody can set it.
    pub(crate) fn uptime_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The suggestion list; a poisoned lock is taken as it is.
    pub(crate) fn suggestions_lock(&self) -> std::sync::MutexGuard<'_, SuggestionList> {
        self.suggestions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
