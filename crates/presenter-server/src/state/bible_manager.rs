//! Bible broadcast / slide-output state owned by [`AppState`].
//!
//! Groups the Bible-related fields that were previously inline on `AppState`:
//!
//! - `broadcast`: current active Bible passage broadcast (legacy `/bible/active`)
//! - `slide_output`: single-source-of-truth Bible slide output
//! - `nlt`: the NLT API client serving the remote `eng-nlt` translation (#826)
//! - `ingestion_override` (test-only): swaps the ingestion service in tests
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

pub(crate) mod wall_order;

use std::sync::Arc;

use self::wall_order::WallOrder;
use super::bible_shown::ShownToday;
use crate::bible_remote::NltClient;
use presenter_core::listen::detect::suggestions::SuggestionList;
use presenter_core::{BibleBroadcast, BibleSlideOutput};
use tokio::sync::{Mutex, RwLock};

/// Owns the Bible broadcast / slide-output state.
///
/// `Clone` shares the `Arc<RwLock<_>>` handles (and, in tests, the override
/// `Arc`), matching the previous inline semantics on `AppState`.
#[derive(Clone)]
pub(crate) struct BibleManager {
    /// Current active Bible passage broadcast (legacy `/bible/active`).
    pub(crate) broadcast: Arc<RwLock<Option<BibleBroadcast>>>,
    /// Single-source-of-truth Bible slide output.
    pub(crate) slide_output: Arc<RwLock<Option<BibleSlideOutput>>>,
    /// #1009: the order of the wall's changes, held while one is made.
    pub(crate) wall_order: Arc<Mutex<WallOrder>>,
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
    /// Test-only ingestion override (swaps the real ingestion service).
    #[cfg(test)]
    pub(crate) ingestion_override: Option<Arc<dyn super::seed::TestBibleIngestion + Send + Sync>>,
}

/// Higher than every revision handed out before a restart.
fn first_revision() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(1)
}

impl BibleManager {
    /// Build a fresh manager with empty broadcast/slide-output state.
    /// Mirrors the previous inline initialisation in
    /// `AppState::new_with_heartbeat`.
    pub(crate) fn new() -> Self {
        Self {
            broadcast: Arc::new(RwLock::new(None)),
            slide_output: Arc::new(RwLock::new(None)),
            wall_order: Arc::new(Mutex::new(WallOrder::starting_at(first_revision()))),
            shown_today: Arc::new(RwLock::new(ShownToday::default())),
            suggestions: Arc::new(std::sync::Mutex::new(SuggestionList::new())),
            nlt: Arc::new(NltClient::from_env()),
            preferences_write: Arc::new(Mutex::new(())),
            #[cfg(test)]
            ingestion_override: None,
        }
    }

    /// The suggestion list; a poisoned lock is taken as it is.
    pub(crate) fn suggestions_lock(&self) -> std::sync::MutexGuard<'_, SuggestionList> {
        self.suggestions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
