//! Application state management for the presenter server.
//!
//! # Lock Acquisition Policy
//!
//! This module uses several `RwLock` fields for shared state. To prevent deadlocks:
//!
//! 1. **Single lock acquisition**: Each operation acquires at most one lock at a time.
//!    Locks are released before acquiring another lock.
//!
//! 2. **Scoped guards**: Lock guards are always held within explicit scope blocks `{ ... }`
//!    and dropped before performing other async operations or acquiring other locks.
//!
//! 3. **Lock inventory**:
//!    - `bible_broadcast`: Current active Bible passage broadcast
//!    - `stage_layout`: Selected stage display layout code
//!      (`stage_text_mode` is an atomic, safe to read under it — #799)
//!    - `api_stage`: PUT /api/stage state. Documented multi-lock exception
//!      (#799): `republish_api_snapshot` holds it (read) across build +
//!      publish — order `api_stage` → group-color cache → `stage_layout`.
//!    - `ableset_cache`: Cached AbleSet library-to-playlist mapping
//!    - `group_color_cache`: Cached group name → hex color mapping
//!    - `stream`: StreamManager show-state cache (own lock; never held across a repository await)
//!
//! If future changes require holding multiple locks, establish and document a consistent
//! acquisition order (e.g., alphabetical by field name) to prevent deadlocks.

pub(crate) mod ableset;
#[cfg(test)]
mod ableset_integration_tests;
mod ableset_mismatch;
mod ai_tips;
mod api_stage;
mod background_tasks;
pub(crate) mod bible;
mod bible_labels;
mod bible_manager;
pub(crate) mod bible_show_log;
pub(crate) mod bible_shown;
pub(crate) mod bible_suggestions;
mod broadcasting;
mod cache_manager;
mod companion;
mod companion_manager;
mod integrations;
pub(crate) use integrations::VideoSourceStatusEntry;
pub(crate) mod interpreter_places;
pub(crate) mod interpreter_tips;
mod listen;
mod listen_transcription;
mod ndi_control;
mod ndi_park;
#[cfg(test)]
pub(crate) use ndi_control::{FakeNdiControl, NdiManagerHandle, StartOutcome, WhepOutcome};
mod osc;
mod presentation_lock;
mod presentations;
mod seed;
mod slide_stage_layout;
pub(crate) mod slides;
pub(crate) mod song_start;
#[cfg(test)]
mod song_start_lossy_tests;
#[cfg(test)]
mod song_start_operator_tests;
#[cfg(test)]
mod song_start_rig;
#[cfg(test)]
mod song_start_robust_tests;
#[cfg(test)]
mod song_start_tests;
pub(crate) mod stage;
mod stage_announce;
pub(crate) mod stage_display;
mod stage_state;
mod stage_text_mode;
// `pub` re-export below: `StartupMode` is consumed by the `main.rs` binary
// crate (gates the post-bind Android launch) and by `ServerConfig`, so a
// `pub fn startup_mode()` must return a `pub` type — see startup_mode.rs (#771).
pub mod startup_mode;
mod stream;
pub(crate) mod stream_assets;
pub(crate) mod stream_fonts;
pub(crate) mod stream_nameplates;
mod stream_playback;
mod stream_presets;
pub(crate) mod sync;
#[cfg(test)]
mod sync_integration_breaker_tests;
#[cfg(test)]
mod sync_integration_tests;
#[cfg(test)]
mod sync_race_tests;
#[cfg(test)]
mod tests;
mod timers;
pub(crate) mod video_source_status;

pub use startup_mode::StartupMode;

use crate::access::{AccessIdentity, ProgramKeys};
use crate::ai::service::AiService;
use crate::{
    ableset::AbleSetBridge,
    android_stage::AndroidStageRegistry,
    config::ServerConfig,
    live::{LiveEvent, LiveHub},
    osc::OscBridge,
    resolume::ResolumeRegistry,
    stage_connections::{StageConnections, StageHeartbeatConfig},
    turn::TurnService,
};
use chrono::Utc;
use presenter_core::{
    StageClientSnapshot, StageDisplayLayout, TimersOverview, DEFAULT_STAGE_LAYOUT_CODE,
};
use presenter_persistence::{DatabaseSettings, Repository};
use presenter_scripture::Scripture;
use presenter_sermons::Preparation;
use presenter_study::Study;
use std::sync::{atomic::AtomicBool, atomic::Ordering, Arc};
use tokio::sync::RwLock;
use tracing::instrument;

use bible_manager::BibleManager;
use cache_manager::CacheManager;
use companion::{Switch, COMPANION_ENABLED, COMPANION_PORT};
pub(crate) use companion_manager::CompanionConfig;
use companion_manager::CompanionManager;
use presentation_lock::PresentationLockRegistry;
#[cfg(test)]
pub(crate) use seed::seed_sample_library;

/// It tells the open pages of its changes by itself.
fn preparation(repository: &Repository, scripture: &Scripture, live_hub: &LiveHub) -> Preparation {
    let live_hub = live_hub.clone();
    let tell = Arc::new(move |event| live_hub.publish(event));
    Preparation::new(repository.clone(), scripture.clone(), tell)
}

#[derive(Clone)]
pub struct AppState {
    repository: Repository,
    live_hub: LiveHub,
    /// The Bible's text.
    scripture: Scripture,
    preparation: Preparation,
    /// What the study page reads, keeps and has written (#1142).
    study: Arc<Study>,
    /// Bible broadcast / slide-output state (see [`BibleManager`]).
    bible: BibleManager,
    /// Companion (Bitfocus) integration state (see [`CompanionManager`]).
    companion: CompanionManager,
    resolume_registry: ResolumeRegistry,
    android_stage_registry: AndroidStageRegistry,
    stage_connections: StageConnections,
    heartbeat_config: StageHeartbeatConfig,
    /// In-memory caches: group-color / ableset (see [`CacheManager`]).
    caches: CacheManager,
    stage_layout: Arc<RwLock<String>>,
    /// #799: API-layout text mode (original/translation/both), lock-free.
    stage_text_mode: stage_text_mode::StageTextModeCell,
    /// Serializes slide triggers (`update_stage_state`) so the stage-state
    /// write, the per-slide layout-marker switch (#515) and the resolution
    /// broadcast of one trigger can never interleave with another trigger's
    /// (concurrent sources: operator HTTP, tablet, Companion, OSC, AI tools).
    /// Everything else that changes the stage state or re-reads it to publish
    /// it takes the same lock (#1010); a holder publishes through
    /// `broadcast_stage_snapshots_locked` / `broadcast_stage_resolution`, never
    /// through `broadcast_stage_snapshots` (not re-entrant).
    stage_trigger_lock: Arc<tokio::sync::Mutex<()>>,
    /// Held from reading the timers until their change is written and announced,
    /// by a command and by the tick of every second (#1142).
    timers_turn: Arc<tokio::sync::Mutex<()>>,
    /// #1010: a song start that waits for AbleSet, and who drives the stage.
    song_start: song_start::SongStartGate,
    /// Serializes `activate_video_source` (#745 item a) so two concurrent
    /// activations cannot interleave their `stop_other_pipelines` reaps
    /// independently of the DB "last write wins" order — which would leave the
    /// NDI manager's single-active source out of step with the DB's `is_active`
    /// flag until the next reconnect cycle (the wrong source on stage). A NEW
    /// server-side lock, NEVER the NDI manager's `active` mutex, so it does not
    /// reintroduce the #741 status-poll stall (status readers never take it).
    /// `Arc<..>` because `AppState` is `Clone` — a per-clone `Mutex` would
    /// serialize nothing.
    activation_lock: Arc<tokio::sync::Mutex<()>>,
    osc_bridge: OscBridge,
    ableset_bridge: AbleSetBridge,
    broadcast_live: Arc<AtomicBool>,
    ai_config: Arc<crate::ai::config::AiConfig>,
    /// The AI chat's conversations, one per browser (#1076), each with its
    /// own #665 idle clear. `Arc` so every `AppState` clone shares them.
    ai_conversations: Arc<crate::ai::conversations::AiConversations>,
    ai: Arc<AiService>,
    ndi_manager: Option<ndi_control::NdiManagerHandle>,
    api_stage: Arc<RwLock<presenter_api::stage::Texts>>,
    pub local_public_ip: Arc<Option<String>>,
    /// Cloudflare Realtime TURN minting (#502). Disabled (no-op) when the
    /// `PRESENTER_TURN_KEY_*` env vars are unset — on-LAN WebRTC is unaffected.
    turn: TurnService,
    /// #915: who a request is (verified Access token / remembered device).
    access_identity: Arc<AccessIdentity>,
    transcript_readers: Arc<ProgramKeys>,
    /// #555 song-sync coordinator (nudge channel + status). Loop spawned only when
    /// PRESENTER_SYNC_PEER_URL is set.
    sync: sync::SyncCoordinator,
    /// #558 V2: per-presentation lock, held across the ENTIRE
    /// read-snapshot + write sequence by both every
    /// snapshot-replace slide-edit op and the sync-apply call site — so
    /// the two can never interleave on the same presentation.
    presentation_locks: PresentationLockRegistry,
    /// #655 F16: edge-triggered "AbleSet integration is disabled" WARN —
    /// set on the first disabled resolution attempt, cleared when settings
    /// are next saved with `enabled: true`, so the warning logs once per
    /// enabled->disabled transition instead of once per OSC event.
    ableset_disabled_warn_shown: Arc<AtomicBool>,
    stream: stream::StreamManager,
    /// #779: in-memory "which lower-third plate is on air" per output, plus the
    /// server-side auto-hide task. NOT persisted — a restart never pops a plate
    /// back on air. Its own lock; never held across a repository await.
    nameplates: stream_nameplates::NameplateManager,
    /// Directory holding content-addressed stream-graphics asset files (next to
    /// `presenter.db`; #708) — see `state::stream_assets::dir`.
    stream_assets_dir: std::path::PathBuf,
    /// #778: cached browser-loadability verdicts of stored fonts (by sha256),
    /// `Arc`-shared by every clone — see `stream_fonts::FontVerdictCache`.
    stream_font_verdicts: Arc<stream_fonts::FontVerdictCache>,
    /// #830: serialises the font-face re-derive passes (startup + per upload).
    stream_font_rederive_lock: Arc<tokio::sync::Mutex<()>>,
    /// #843: the playback element's Drive mirror (client, queue, sync state).
    playback: crate::playback::PlaybackSync,
    /// #852: šepkár tips — clock, rate limiter, last published list.
    interpreter_tips: interpreter_tips::InterpreterTipsState,
    /// #1042: the Bible places the guest named, for the interpreter.
    interpreter_places: interpreter_places::SharedPlaces,
    /// #852: the microphones and everything that reads them.
    listen: presenter_listen::ListenService,
    /// #771: how this process booted. In [`StartupMode::Validate`] the
    /// constructor + `from_config` skip every integration/background task and
    /// `/healthz` skips the live AI probe. Defaults to `Normal` for every
    /// test/in-memory constructor.
    startup_mode: StartupMode,
}

/// May the server start an NDI source by itself? Not without the NDI library,
/// and not without a hardware H264 encoder: a pipeline built without one errors
/// at once and the screens' watchdog retries until the host wedges, which took
/// production down on 2026-05-24 (#333 item 6).
pub(crate) fn should_auto_restore_ndi(manager_loaded: bool, encoder_available: bool) -> bool {
    manager_loaded && encoder_available
}

impl AppState {
    pub(crate) fn new(repository: Repository, config: &ServerConfig) -> anyhow::Result<Self> {
        let android_stage_registry = AndroidStageRegistry::new(&config.android_stage);
        let stage_connections = StageConnections::new();
        // #990: the Android keep-alive reads which displays' pages connect.
        android_stage_registry.attach_stage_connections(stage_connections.clone());
        let default_layout = StageDisplayLayout::built_in()
            .into_iter()
            .map(|layout| layout.code)
            .find(|code| code == DEFAULT_STAGE_LAYOUT_CODE)
            .unwrap_or_else(|| DEFAULT_STAGE_LAYOUT_CODE.to_string());
        let ndi_manager = presenter_ndi::NdiManager::try_new()
            .map(Arc::new)
            .map(ndi_control::NdiManagerHandle::Real);
        if ndi_manager.is_some() {
            tracing::info!("NDI SDK loaded successfully");
        } else {
            // Custom target (#688), not the implicit `presenter_server::state`
            // module path: this line fires on EVERY `AppState::in_memory()`
            // boot (30x in a 30-case ai_eval run — no NDI SDK on a headless
            // eval box, always expected there). Giving it its own narrow
            // target lets ai_eval's own log filter (`bin/ai_eval/logging.rs`)
            // demote exactly this one line without risking a module-wide
            // directive silently swallowing some OTHER, unrelated warning
            // added later anywhere else in this large, shared `state` module.
            // Purely additive metadata — level, message and default behavior
            // for every other consumer (production, existing tests) are
            // unchanged; nothing today filters on this target explicitly.
            tracing::warn!(
                target: "presenter_server::state::ndi_probe",
                "NDI SDK not found — NDI features disabled"
            );
        }
        let provider = config.ai.provider.clone();
        let ai = Arc::new(AiService::new(repository.clone(), provider));
        let scripture = Scripture::new(repository.clone(), config.nlt.clone());
        let study = Study::new(
            config.study.clone(),
            repository.clone(),
            scripture.clone(),
            ai.clone(),
        );
        let live_hub = LiveHub::new();
        let preparation = preparation(&repository, &scripture, &live_hub);
        let state = Self {
            repository,
            live_hub,
            scripture,
            preparation,
            study: Arc::new(study),
            bible: BibleManager::new(),
            companion: CompanionManager::new(&config.companion),
            resolume_registry: ResolumeRegistry::new()?,
            android_stage_registry,
            stage_connections,
            heartbeat_config: config.heartbeat,
            caches: CacheManager::new(),
            stage_layout: Arc::new(RwLock::new(default_layout)),
            stage_text_mode: stage_text_mode::StageTextModeCell::new(),
            stage_trigger_lock: Arc::new(tokio::sync::Mutex::new(())),
            timers_turn: Arc::new(tokio::sync::Mutex::new(())),
            song_start: song_start::SongStartGate::default(),
            activation_lock: Arc::new(tokio::sync::Mutex::new(())),
            osc_bridge: OscBridge::new(&config.osc),
            ableset_bridge: AbleSetBridge::new(),
            broadcast_live: Arc::new(AtomicBool::new(false)),
            ai_config: Arc::new(config.ai.clone()),
            ai_conversations: Arc::default(),
            ai,
            ndi_manager,
            api_stage: Arc::new(RwLock::default()),
            local_public_ip: Arc::new(config.local_public_ip.clone()),
            turn: TurnService::new(config.turn.clone()),
            access_identity: Arc::new(AccessIdentity::unconfigured()),
            transcript_readers: Arc::new(config.transcript_readers.clone()),
            sync: sync::SyncCoordinator::new(),
            presentation_locks: PresentationLockRegistry::new(),
            ableset_disabled_warn_shown: Arc::new(AtomicBool::new(false)),
            stream: stream::StreamManager::new(),
            nameplates: stream_nameplates::NameplateManager::new(),
            stream_assets_dir: config.stream_assets_dir.clone(),
            stream_font_verdicts: Arc::new(stream_fonts::FontVerdictCache::default()),
            stream_font_rederive_lock: Arc::new(tokio::sync::Mutex::new(())),
            playback: crate::playback::PlaybackSync::new(&config.playback),
            interpreter_tips: interpreter_tips::InterpreterTipsState::new(),
            interpreter_places: interpreter_places::SharedPlaces::default(),
            listen: presenter_listen::ListenService::new(&config.listen),
            startup_mode: config.startup_mode,
        };
        // #771: heartbeat broadcasting is a background task — skip it in the
        // validate probe boot, which starts nothing beyond the DB + /healthz.
        if config.startup_mode.starts_integrations() {
            state.spawn_heartbeat_tasks();
        }
        Ok(state)
    }

    // Background task spawning (heartbeats, trash pruning, timer ticking,
    // WAL checkpointing, NDI auto-reconnect) is in background_tasks.rs.

    #[instrument(skip_all)]
    pub async fn from_config(config: &ServerConfig) -> anyhow::Result<Self> {
        let startup_mode = config.startup_mode;
        let db_url = &config.shared.database_url;
        let repo = Repository::connect(&DatabaseSettings::new(db_url)).await?;
        let mut state = Self::new(repo, config)?;
        state
            .companion
            .restore(&state.repository, &config.companion)
            .await?;

        state.access_identity = AccessIdentity::for_site(&config.access, startup_mode); // #915

        // Pre-load group color cache from database
        let group_colors = state
            .repository
            .load_all_group_colors()
            .await
            .unwrap_or_default();
        *state.caches.group_color.write().await = group_colors;

        state.restore_operator_choices().await;

        state.ensure_demo_playlist().await?;

        // #771: the single seam that gates every integration + background task.
        // In validate (schema-probe) mode migrations ran, the DB is open, and
        // `/healthz` serves above — but nothing that binds a fixed port, builds
        // the NDI pipeline, polls, or reaches the network starts. See the field
        // doc + `main`'s post-bind Android-launch gate.
        if !startup_mode.starts_integrations() {
            tracing::info!("startup mode: validate — integrations skipped");
            return Ok(state);
        }

        state.sync_resolume_hosts().await?;
        // #423: android stage displays are launched from `main` AFTER bind, not here (raced the listener) — see start_android_stage_displays.

        // Restore the active NDI video source from the database on startup
        // (encoder-gated, #333 item 6). Extracted to keep from_config under the
        // function-length cap.
        state.restore_active_ndi_source().await;

        // Auto-detect public IP for LAN/WAN classification via Cloudflare Tunnel.
        // Only runs if PRESENTER_LOCAL_PUBLIC_IP is not set (the env var is an
        // optional override, not a requirement). Mirrors the reaperiem pattern.
        if state.local_public_ip.is_none() {
            match detect_public_ip().await {
                Some(ip) => {
                    tracing::info!(ip = %ip, "auto-detected public IP for LAN/WAN detection");
                    state.local_public_ip = Arc::new(Some(ip));
                }
                None => {
                    tracing::warn!(
                        "could not auto-detect public IP; LAN/WAN detection will use private IP fallback"
                    );
                }
            }
        }

        state.apply_osc_settings(config.osc.listen_port).await?;
        state.load_stage_driver().await; // #1010: before AbleSet's first song
        state.apply_ableset_settings().await?;

        // Settle the stage for AbleSet's new song whenever it changes (#1010).
        state.spawn_ableset_rebroadcast(&state.ableset_bridge);
        // Refresh the AbleSet mismatch report whenever AbleSet's tracked
        // setlist changes, not only on boot/ack (#655 F2).
        state.spawn_ableset_setlist_change_refresh(&state.ableset_bridge);

        state
            .configure_companion_service(state.companion_enabled(), state.companion_port())
            .await?;
        state.backfill_orphaned_playlist_entries_on_boot().await;
        state.spawn_background_tasks();
        state.maybe_spawn_sync(config.shared.sync_peer_url.clone());
        Ok(state)
    }

    /// One-time startup backfill (#658): sweep `playlist_entry` rows a
    /// GENUINE incoming tombstone left dangling before the #649 fix landed
    /// (the old code only cleaned a FORCED tombstone's entries, and the
    /// stale tombstone re-arriving today is `SkippedNotNewer` under the
    /// strict LWW gate, so it can never re-trigger the cleanup on its own).
    /// Never blocks boot — logs and continues on failure, matching the
    /// periodic trash-prune tasks in `background_tasks.rs`. Extracted from
    /// `from_config` to keep that constructor under the function-length cap.
    async fn backfill_orphaned_playlist_entries_on_boot(&self) {
        match self.repository.backfill_orphaned_playlist_entries().await {
            Ok(n) if n > 0 => tracing::info!(
                deleted = n,
                "backfilled playlist entries orphaned by the pre-#649 tombstone bug"
            ),
            Ok(_) => {}
            Err(err) => tracing::warn!(?err, "playlist-entry backfill sweep failed"),
        }
    }

    /// What the operator chose stays chosen after a restart: the layout of the
    /// TVs (#384: every deploy used to put them back to worship-snv, which
    /// blanked the video) and the text mode of the API layouts (#799). Reads
    /// only, so a second start writes nothing.
    async fn restore_operator_choices(&self) {
        let layout = self.load_persisted_stage_layout().await;
        *self.stage_layout.write().await = layout;
        self.restore_stage_text_mode().await;
    }

    /// The one question both automatic starts of an NDI source ask (at startup
    /// and every 30 s): are the library and a hardware encoder there now?
    fn ndi_ready_to_restore(&self) -> bool {
        let manager_loaded = self.ndi_manager().is_some();
        // `init` is idempotent. main.rs has called it before; a test may not
        // have, and the encoder lookup panics without it.
        let encoder_available = manager_loaded
            && presenter_ndi::init().is_ok()
            && presenter_ndi::hw_h264_encoder().is_some();
        should_auto_restore_ndi(manager_loaded, encoder_available)
    }

    /// Restore the active NDI video source on startup, gated on BOTH the NDI
    /// manager being available AND a hardware H264 encoder being registered
    /// (#333 item 6: without the encoder gate a stale GStreamer registry would
    /// re-trigger the 2026-05-24 wedge the moment auto-restore ran). On
    /// encoder-missing hosts the saved source is NOT re-activated and a
    /// structured warning is logged. Extracted from `from_config` to keep that
    /// constructor under the function-length cap.
    async fn restore_active_ndi_source(&self) {
        if self.ndi_ready_to_restore() {
            match self.repository.get_active_video_source().await {
                Ok(Some(source)) => {
                    let ndi_name = source.ndi_name.clone();
                    if let Err(err) = self
                        .activate_video_source(
                            source.id,
                            presenter_persistence::SettingsAuditSource::StartupDefault,
                            "system",
                        )
                        .await
                    {
                        tracing::warn!(
                            ?err,
                            ndi_name = %ndi_name,
                            "NDI source restore deferred — will connect when source appears"
                        );
                    } else {
                        tracing::info!(ndi_name = %ndi_name, "NDI source restored on startup");
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(?err, "failed to query active video source on startup");
                }
            }
        } else if self.ndi_manager().is_some() {
            tracing::warn!(
                "NDI auto-restore skipped: no hardware H264 encoder registered. \
                 Saved active source will NOT be re-activated on startup. \
                 Operator must investigate (likely stale GStreamer registry or \
                 missing VAAPI/NVENC packages) and explicitly re-activate via UI. \
                 See #333 item 6."
            );
        }
    }

    /// Debounce window for the setlist-changed-triggered cache refresh (#655
    /// F2) — coalesces a burst of AbleSet setlist-changed signals (e.g.
    /// several reorders/edits in quick succession) into at most one
    /// mismatch-cache rebuild per window, instead of one rebuild per signal.
    const ABLESET_SETLIST_REFRESH_DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(2);

    /// Spawn the background task that refreshes the AbleSet mismatch cache
    /// whenever AbleSet's tracked SETLIST changes (#655 F2) — song list
    /// loaded, reordered, or a song's skip flag flipped. Without this, the
    /// #601 mismatch report only recomputes on boot, a Presenter-side edit,
    /// or an ack/unack: a setlist loaded at 09:30 (AbleSet was off/empty at
    /// boot) would otherwise stay frozen at whatever the boot-time report
    /// said, indefinitely. Extracted from `from_config` to keep that
    /// constructor under the repo's per-function line cap, mirroring
    /// `spawn_ableset_rebroadcast`.
    fn spawn_ableset_setlist_change_refresh(&self, ableset_bridge: &AbleSetBridge) {
        let mut rx = ableset_bridge.subscribe_setlist_changes();
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(()) => {
                        // Debounce/coalesce: wait out the window, then drain
                        // any further signals that arrived during it, so a
                        // burst of setlist edits triggers exactly one rebuild.
                        tokio::time::sleep(Self::ABLESET_SETLIST_REFRESH_DEBOUNCE).await;
                        while rx.try_recv().is_ok() {}
                        let settings = app.ableset_bridge.status_snapshot().await;
                        if let Err(err) = app.refresh_ableset_cache(&settings).await {
                            tracing::warn!(
                                ?err,
                                "failed to refresh AbleSet cache after a setlist change"
                            );
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    // OSC settings application is in osc.rs (Self::apply_osc_settings)

    async fn apply_ableset_settings(&self) -> anyhow::Result<()> {
        let ableset_settings = self.repository.get_ableset_settings().await?;
        match self.ableset_bridge.apply_settings(ableset_settings).await {
            Ok(()) => {
                let snapshot = self.ableset_bridge.status_snapshot().await;
                if let Err(err) = self.refresh_ableset_cache(&snapshot).await {
                    tracing::warn!(?err, "failed to seed AbleSet cache");
                }
            }
            Err(err) => tracing::warn!(?err, "failed to initialise AbleSet tracker"),
        }
        Ok(())
    }

    /// A new state on an in-memory database, for the tests and for `ai_eval`,
    /// which makes one for every case.
    #[cfg(any(test, feature = "ai-eval"))]
    #[instrument(skip_all)]
    pub async fn in_memory_with(config: &ServerConfig) -> anyhow::Result<Self> {
        let state = Self::new(Repository::connect_in_memory().await?, config)?;
        state.ensure_demo_playlist().await?;
        state.sync_android_stage_displays().await?;
        state.apply_osc_settings(config.osc.listen_port).await?;
        state.apply_ableset_settings().await?;
        Ok(state)
    }

    #[cfg(test)]
    pub(crate) async fn in_memory() -> anyhow::Result<Self> {
        Self::in_memory_with(&ServerConfig::for_tests("sqlite::memory:")).await
    }

    /// With the four microphones on the test device.
    #[cfg(test)]
    pub(crate) async fn in_memory_with_mics() -> anyhow::Result<Self> {
        Self::in_memory_with(&ServerConfig::for_tests("sqlite::memory:").with_mics()).await
    }

    // OSC methods are in osc.rs
    // AbleSet methods are in ableset.rs
    // Resolume and Android stage methods are in integrations.rs

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    /// The Bible's text: the translations, their verses, the search.
    pub fn scripture(&self) -> &Scripture {
        &self.scripture
    }

    /// What is prepared for the wall: passages, sermons, presentations.
    pub fn preparation(&self) -> &Preparation {
        &self.preparation
    }

    pub fn study(&self) -> &Study {
        &self.study
    }

    /// The study with these settings, over what this state has now.
    #[cfg(test)]
    pub(crate) fn set_test_study(&mut self, config: presenter_study::StudyConfig) {
        let (repository, scripture) = (self.repository.clone(), self.scripture.clone());
        let study = Study::new(config, repository, scripture, self.ai.clone());
        self.study = Arc::new(study);
    }

    /// The NLT at a mock API.
    #[cfg(test)]
    pub(crate) fn set_test_nlt(&mut self, config: presenter_scripture::NltConfig) {
        self.scripture = Scripture::new(self.repository.clone(), config);
        self.preparation = preparation(&self.repository, &self.scripture, &self.live_hub);
    }

    pub fn live_hub(&self) -> LiveHub {
        self.live_hub.clone()
    }

    /// #771: how this process booted (`pub`: read by `main.rs` + `/healthz`).
    pub fn startup_mode(&self) -> StartupMode {
        self.startup_mode
    }

    /// #771: whether the Companion websocket server is currently listening —
    /// the validate-mode test asserts it stays `false` even with Companion
    /// enabled in the DB. Test-only (its sole caller is the regression test),
    /// so `#[cfg(test)]` keeps it out of the non-test build's `dead_code` gate.
    #[cfg(test)]
    pub(crate) async fn companion_server_running(&self) -> bool {
        self.companion.server.is_running().await
    }

    pub fn ai_config(&self) -> &crate::ai::config::AiConfig {
        &self.ai_config
    }

    #[cfg(test)]
    pub(crate) fn set_test_ai_config(&mut self, config: crate::ai::config::AiConfig) {
        let provider = config.provider.clone();
        self.ai = Arc::new(AiService::new(self.repository.clone(), provider));
        self.ai_config = Arc::new(config);
    }

    /// The AI chat's per-browser conversations (#1076).
    pub(crate) fn ai_conversations(&self) -> &crate::ai::conversations::AiConversations {
        &self.ai_conversations
    }

    pub(crate) fn ai_service(&self) -> &AiService {
        &self.ai
    }

    /// Cloudflare Realtime TURN service (#502): mints browser ICE servers for
    /// `GET /ndi/ice-servers` and the `webrtcbin` relay `turn://` URI.
    pub(crate) fn turn(&self) -> &TurnService {
        &self.turn
    }

    /// #915: the reader of a request (router `access_identity` middleware).
    pub(crate) fn access_identity(&self) -> &AccessIdentity {
        &self.access_identity
    }

    pub(crate) fn transcript_readers(&self) -> &ProgramKeys {
        &self.transcript_readers
    }

    #[cfg(test)]
    pub(crate) fn set_transcript_readers(&mut self, readers: ProgramKeys) {
        self.transcript_readers = Arc::new(readers);
    }

    /// Test-only: a site whose Access app is the test one (`access::test_support`).
    #[cfg(test)]
    pub(crate) fn set_access_identity(&mut self, identity: AccessIdentity) {
        self.access_identity = Arc::new(identity);
    }

    pub(crate) fn ndi_manager(&self) -> Option<&ndi_control::NdiManagerHandle> {
        self.ndi_manager.as_ref()
    }

    /// Test-only: replace the NDI manager handle with a recording fake.
    ///
    /// Used by the #406 activation-wiring tests to inject a libndi-free
    /// [`ndi_control::FakeNdiControl`] so the hardware-gated reap branch in
    /// [`Self::activate_video_source`] is reachable on CI hosts without libndi.
    #[cfg(test)]
    pub(crate) fn set_ndi_handle(&mut self, handle: ndi_control::NdiManagerHandle) {
        self.ndi_manager = Some(handle);
    }

    /// Test-only: make this state SDK-less on purpose.
    ///
    /// `AppState::new` calls `NdiManager::try_new()`, so whether an in-memory state has
    /// an NDI handle depends on whether the HOST has libndi — dev2 does, the GitHub
    /// runners do not. A test about the blind-server path must not be at the mercy of
    /// that (#546).
    #[cfg(test)]
    pub(crate) fn clear_ndi_handle(&mut self) {
        self.ndi_manager = None;
    }

    pub fn stage_connections_handle(&self) -> StageConnections {
        self.stage_connections.clone()
    }

    pub async fn stage_connections_snapshot(&self) -> Vec<StageClientSnapshot> {
        self.stage_connections.snapshot().await
    }

    // Companion methods
    pub fn companion_token(&self) -> Option<&str> {
        self.companion.token.as_deref()
    }

    pub fn companion_enabled(&self) -> bool {
        self.companion.enabled.load(Ordering::SeqCst)
    }

    pub fn companion_port(&self) -> u16 {
        self.companion.port.load(Ordering::SeqCst)
    }

    // Broadcast live state
    pub fn broadcast_live(&self) -> bool {
        self.broadcast_live.load(Ordering::SeqCst)
    }

    pub fn set_broadcast_live(&self, enabled: bool) {
        let previous = self.broadcast_live.swap(enabled, Ordering::SeqCst);
        if previous != enabled {
            self.live_hub.publish(LiveEvent::BroadcastLive { enabled });
        }
    }

    pub async fn configure_companion_service(
        &self,
        enabled: bool,
        port: u16,
    ) -> anyhow::Result<()> {
        self.companion
            .server
            .reconfigure(self.clone(), enabled, port)
            .await
    }

    pub async fn set_companion_settings(&self, enabled: bool, port: u16) -> anyhow::Result<()> {
        if port == 0 {
            return Err(anyhow::anyhow!(
                "companion port must be between 1 and 65535"
            ));
        }
        let previous_enabled = self.companion_enabled();
        let previous_port = self.companion_port();

        self.configure_companion_service(enabled, port).await?;

        if let Err(err) = self.repository.store_setting(&COMPANION_PORT, &port).await {
            if let Err(rollback_err) = self
                .configure_companion_service(previous_enabled, previous_port)
                .await
            {
                tracing::error!(
                    ?rollback_err,
                    "failed to rollback companion service after port setting error"
                );
            }
            return Err(err);
        }

        if let Err(err) = self
            .repository
            .store_setting(&COMPANION_ENABLED, &Switch(enabled))
            .await
        {
            if let Err(rollback_err) = self
                .repository
                .store_setting(&COMPANION_PORT, &previous_port)
                .await
            {
                tracing::error!(
                    ?rollback_err,
                    "failed to rollback port setting after enabled setting error"
                );
            }
            if let Err(rollback_err) = self
                .configure_companion_service(previous_enabled, previous_port)
                .await
            {
                tracing::error!(
                    ?rollback_err,
                    "failed to rollback companion service after enabled setting error"
                );
            }
            return Err(err);
        }

        self.companion.enabled.store(enabled, Ordering::SeqCst);
        self.companion.port.store(port, Ordering::SeqCst);
        Ok(())
    }

    // Group-color and API-stage methods are in api_stage.rs

    pub async fn timers_overview(&self) -> anyhow::Result<TimersOverview> {
        let now = Utc::now();
        let state = self.load_or_init_timers(now).await?;
        Ok(state.overview(now))
    }

    // Stage-state mutation (update_stage_state / clear_stage) and slide-edit
    // reconciliation (reindex_slides / reconcile_stage_state_after_edit) are in
    // stage_state.rs
    // Stage display methods are in stage_display.rs
    // Slide editing methods are in slides.rs
    // Timer methods are in timers.rs
    // Broadcasting methods are in broadcasting.rs
}

/// Auto-detect the server's public IP by querying external services.
/// Tries multiple providers for reliability. Returns `None` if all fail
/// (e.g., no internet on startup — LAN/WAN detection falls back to the
/// private-range heuristic in that case).
async fn detect_public_ip() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .ok()?;
    let services = [
        "https://api.ipify.org",
        "https://ifconfig.me/ip",
        "https://icanhazip.com",
    ];
    for url in services {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(ip) = resp.text().await {
                    let ip = ip.trim().to_string();
                    if !ip.is_empty() && ip.len() < 46 {
                        return Some(ip);
                    }
                }
            }
            _ => continue,
        }
    }
    None
}
