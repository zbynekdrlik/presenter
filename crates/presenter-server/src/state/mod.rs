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
//!    - `presentation_cache`: Cached presentation data for stage display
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
pub(crate) mod ableset_ack;
#[cfg(test)]
mod ableset_integration_tests;
mod ableset_mismatch;
mod api_stage;
pub(crate) use api_stage::ApiStageState;
mod background_tasks;
pub(crate) mod bible;
mod bible_archive;
mod bible_labels;
mod bible_lookup;
mod bible_manager;
pub(crate) mod bible_show_log;
pub(crate) mod bible_shown;
pub(crate) mod bible_source;
pub(crate) mod bible_suggestions;
mod broadcasting;
mod cache_manager;
mod companion;
mod companion_manager;
mod integrations;
pub(crate) mod interpreter_tips;
mod listen;
mod listen_transcription;
mod ndi_control;
mod ndi_park;
#[cfg(test)]
pub(crate) use ndi_control::{FakeNdiControl, NdiManagerHandle, WhepOutcome};
mod osc;
mod presentation_lock;
mod presentations;
mod seed;
pub(crate) mod sermons;
mod slide_stage_layout;
#[cfg(test)]
mod song_start_tests;
// `pub` (not `pub(crate)`): the #680 `ai_eval` Layer-1 scorer reuses the REAL
// `compose_bible_items_into_slides`/`BibleItem`/`ComposedBibleSlide` (all
// pure, no `AppState`/DB) from a separate crate root — see `slides.rs`'s own
// re-export comment.
pub mod slides;
pub(crate) mod stage;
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
pub(crate) mod study_bookmark_folders;
pub(crate) mod study_bookmarks;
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

// Same cfg as `AppState::in_memory` below (the only user of `OscConfig`
// here) — widened for #680's `ai-eval` feature the same way.
use crate::access::AccessIdentity;
#[cfg(any(test, feature = "ai-eval"))]
use crate::config::OscConfig;
use crate::{
    ableset::AbleSetBridge,
    ai::ChatMessage,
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
use std::sync::{atomic::AtomicBool, atomic::Ordering, Arc};
use std::time::SystemTime;
use tokio::sync::RwLock;
use tracing::instrument;

use bible_manager::BibleManager;
use cache_manager::CacheManager;
use companion::{
    parse_bool_flag, COMPANION_FEATURE_KEY, COMPANION_PORT_KEY, DEFAULT_COMPANION_PORT,
};
use companion_manager::CompanionManager;
use presentation_lock::PresentationLockRegistry;
#[cfg(test)]
pub(crate) use seed::seed_sample_library;
#[cfg(test)]
pub use seed::TestBibleIngestion;

#[derive(Clone)]
pub struct AppState {
    repository: Repository,
    live_hub: LiveHub,
    /// Bible broadcast / slide-output state (see [`BibleManager`]).
    bible: BibleManager,
    /// Companion (Bitfocus) integration state (see [`CompanionManager`]).
    companion: CompanionManager,
    resolume_registry: ResolumeRegistry,
    android_stage_registry: AndroidStageRegistry,
    stage_connections: StageConnections,
    heartbeat_config: StageHeartbeatConfig,
    /// In-memory caches: presentation / group-color / ableset (see [`CacheManager`]).
    caches: CacheManager,
    stage_layout: Arc<RwLock<String>>,
    /// #799: API-layout text mode (original/translation/both), lock-free.
    stage_text_mode: stage_text_mode::StageTextModeCell,
    /// Serializes slide triggers (`update_stage_state`) so the stage-state
    /// write, the per-slide layout-marker switch (#515) and the resolution
    /// broadcast of one trigger can never interleave with another trigger's
    /// (concurrent sources: operator HTTP, tablet, Companion, OSC, AI tools).
    /// Only `update_stage_state` locks it — no nesting, no deadlock.
    stage_trigger_lock: Arc<tokio::sync::Mutex<()>>,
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
    ai_conversation: Arc<RwLock<Vec<ChatMessage>>>,
    /// Last time the shared AI conversation was touched by a `chat()` call
    /// (#665) — drives idle auto-clear so it doesn't grow unbounded between
    /// services. `None` until the first call.
    ai_last_activity: Arc<RwLock<Option<SystemTime>>>,
    /// #760: per-`AppState` stale-while-revalidate cache of the `/healthz` AI
    /// verdict, so tab fan-out on the readiness probe never turns into a live
    /// `/models` request storm. `Arc` so every `AppState` clone shares ONE
    /// cache (a per-clone cache would defeat the purpose).
    ai_health_cache: Arc<crate::ai::health_cache::AiHealthCache>,
    /// #764: health of the most recent REAL AI completion call. A metered
    /// backend serves `/models` 200 even with an exhausted budget / revoked
    /// key while completions 403, so `list_models` alone reported a false
    /// `connected:true`. `run_agent` records each completion's outcome here
    /// and `evaluate_ai_status` folds a recent failure into the verdict.
    /// `Arc` so every `AppState` clone shares ONE record.
    ai_call_health: Arc<crate::ai::last_error::AiCallHealth>,
    ndi_manager: Option<ndi_control::NdiManagerHandle>,
    api_stage: Arc<RwLock<ApiStageState>>,
    pub local_public_ip: Arc<Option<String>>,
    /// Cloudflare Realtime TURN minting (#502). Disabled (no-op) when the
    /// `PRESENTER_TURN_KEY_*` env vars are unset — on-LAN WebRTC is unaffected.
    turn: TurnService,
    /// #915: who a request is (verified Access token / remembered device).
    access_identity: Arc<AccessIdentity>,
    /// #555 song-sync coordinator (nudge channel + status). Loop spawned only when
    /// PRESENTER_SYNC_PEER_URL is set.
    sync: sync::SyncCoordinator,
    /// #558 V2: per-presentation lock, held across the ENTIRE
    /// read-snapshot + write + cache-refresh sequence by both every
    /// snapshot-replace slide-edit op and the sync-apply call site — so
    /// the two can never interleave on the same presentation.
    presentation_locks: PresentationLockRegistry,
    /// #655 F9a: serializes AbleSet mismatch-acknowledgement mutations
    /// (load->mutate->save, and the F9b prune) so two concurrent
    /// ack/unack/prune calls can never lose one's update to the other.
    ableset_ack_lock: Arc<tokio::sync::Mutex<()>>,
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
    /// `presenter.db`; #708). Resolved once at construction from
    /// `PRESENTER_STREAM_ASSETS_DIR` / `PRESENTER_DB_URL` / cwd — see
    /// `state::stream_assets::resolve_dir`.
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
    /// #852 C1a: the VBAN microphones (`listen.mics`) + `/listen/status`.
    listen: crate::listen::ListenService,
    /// #771: how this process booted. In [`StartupMode::Validate`] the
    /// constructor + `from_config` skip every integration/background task and
    /// `/healthz` skips the live AI probe. Defaults to `Normal` for every
    /// test/in-memory constructor.
    startup_mode: StartupMode,
}

/// Gate predicate for the startup NDI auto-restore branch.
///
/// Auto-restore must be skipped when either the NDI manager failed to load
/// (SDK missing) OR no hardware H264 encoder is registered. The latter
/// directly prevents the 2026-05-24 prod incident from recurring: even
/// with the registry rescan from item 1, encoder availability still has
/// to be confirmed before re-activating a source — otherwise the
/// supervisor would build a pipeline that immediately errors and the
/// browser Watchdog (PR #332) would retry-loop until the host wedges.
pub(crate) fn should_auto_restore_ndi(manager_loaded: bool, encoder_available: bool) -> bool {
    manager_loaded && encoder_available
}

/// Resolve the Companion feature-enabled flag and listen port from config
/// overrides + persisted app settings, persisting any new/changed values
/// back to the DB. Extracted from `from_config` (#655 F2's subscriber wiring
/// pushed it over the function-length cap) to keep the constructor under
/// the cap. Pure motion: takes the two `Copy` override fields rather than
/// `&CompanionConfig` because `from_config` already partially moves
/// `config.companion.token` out before this point.
async fn resolve_companion_settings(
    repo: &Repository,
    enabled_override: Option<bool>,
    port_override: Option<u16>,
) -> anyhow::Result<(bool, u16)> {
    let stored_companion = repo
        .get_app_setting(COMPANION_FEATURE_KEY)
        .await?
        .and_then(|value| parse_bool_flag(&value))
        .unwrap_or(false);

    let companion_enabled = enabled_override.unwrap_or(stored_companion);

    if let Some(value) = enabled_override {
        repo.set_app_setting(COMPANION_FEATURE_KEY, if value { "1" } else { "0" })
            .await?;
    }

    let raw_port = repo.get_app_setting(COMPANION_PORT_KEY).await?;
    let mut persist_port = false;
    let stored_port = raw_port
        .as_deref()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port >= 1);
    let mut companion_port = stored_port.unwrap_or(DEFAULT_COMPANION_PORT);
    if stored_port.is_none() {
        persist_port = true;
    }

    if let Some(port_override) = port_override {
        companion_port = port_override;
        persist_port = true;
    }

    if persist_port {
        repo.set_app_setting(COMPANION_PORT_KEY, &companion_port.to_string())
            .await?;
    }

    Ok((companion_enabled, companion_port))
}

impl AppState {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(
        repository: Repository,
        companion_token: Option<String>,
        companion_enabled: bool,
        companion_port: u16,
        resolume_registry: ResolumeRegistry,
        android_stage_registry: AndroidStageRegistry,
        osc_bridge: OscBridge,
        ableset_bridge: AbleSetBridge,
    ) -> Self {
        let heartbeat_config = StageHeartbeatConfig::default_values();
        Self::new_with_heartbeat(
            repository,
            companion_token,
            companion_enabled,
            companion_port,
            resolume_registry,
            android_stage_registry,
            osc_bridge,
            ableset_bridge,
            heartbeat_config,
            Arc::new(None),
            StartupMode::Normal,
        )
    }

    pub fn new_with_heartbeat(
        repository: Repository,
        companion_token: Option<String>,
        companion_enabled: bool,
        companion_port: u16,
        resolume_registry: ResolumeRegistry,
        android_stage_registry: AndroidStageRegistry,
        osc_bridge: OscBridge,
        ableset_bridge: AbleSetBridge,
        heartbeat_config: StageHeartbeatConfig,
        local_public_ip: Arc<Option<String>>,
        startup_mode: StartupMode,
    ) -> Self {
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
        let state = Self {
            repository,
            live_hub: LiveHub::new(),
            bible: BibleManager::new(),
            companion: CompanionManager::new(companion_token, companion_enabled, companion_port),
            resolume_registry,
            android_stage_registry,
            stage_connections,
            heartbeat_config,
            caches: CacheManager::new(),
            stage_layout: Arc::new(RwLock::new(default_layout)),
            stage_text_mode: stage_text_mode::StageTextModeCell::new(),
            stage_trigger_lock: Arc::new(tokio::sync::Mutex::new(())),
            activation_lock: Arc::new(tokio::sync::Mutex::new(())),
            osc_bridge,
            ableset_bridge,
            broadcast_live: Arc::new(AtomicBool::new(false)),
            ai_conversation: Arc::new(RwLock::new(Vec::new())),
            ai_last_activity: Arc::new(RwLock::new(None)),
            ai_health_cache: Arc::new(crate::ai::health_cache::AiHealthCache::new(
                crate::ai::health_cache::AI_HEALTH_TTL,
            )),
            ai_call_health: Arc::new(crate::ai::last_error::AiCallHealth::default()),
            ndi_manager,
            api_stage: Arc::new(RwLock::new(ApiStageState::default())),
            local_public_ip,
            turn: TurnService::from_env(),
            access_identity: Arc::new(AccessIdentity::unconfigured()),
            sync: sync::SyncCoordinator::new(),
            presentation_locks: PresentationLockRegistry::new(),
            ableset_ack_lock: Arc::new(tokio::sync::Mutex::new(())),
            ableset_disabled_warn_shown: Arc::new(AtomicBool::new(false)),
            stream: stream::StreamManager::new(),
            nameplates: stream_nameplates::NameplateManager::new(),
            stream_assets_dir: stream_assets::resolve_dir(),
            stream_font_verdicts: Arc::new(stream_fonts::FontVerdictCache::default()),
            stream_font_rederive_lock: Arc::new(tokio::sync::Mutex::new(())),
            playback: crate::playback::PlaybackSync::new(),
            interpreter_tips: interpreter_tips::InterpreterTipsState::new(),
            listen: crate::listen::ListenService::new(),
            startup_mode,
        };
        // #771: heartbeat broadcasting is a background task — skip it in the
        // validate probe boot, which starts nothing beyond the DB + /healthz.
        if startup_mode.starts_integrations() {
            state.spawn_heartbeat_tasks();
        }
        state
    }

    // Background task spawning (heartbeats, trash pruning, timer ticking,
    // WAL checkpointing, NDI auto-reconnect) is in background_tasks.rs.

    #[instrument(skip_all)]
    pub async fn from_config(config: ServerConfig) -> anyhow::Result<Self> {
        let startup_mode = config.startup_mode;
        let db_url = config.database.url;
        let repo = Repository::connect(&DatabaseSettings::new(&db_url)).await?;
        let companion_token = config.companion.token;

        // Resolve the enabled flag + listen port from config overrides and
        // persisted app settings (persisting anything new). Extracted to
        // keep from_config under the function-length cap (#655 F2's
        // subscriber wiring pushed it over 120 lines).
        let (companion_enabled, companion_port) = resolve_companion_settings(
            &repo,
            config.companion.enabled_override,
            config.companion.port_override,
        )
        .await?;

        let registry = ResolumeRegistry::new()?;
        let android_stage_registry = AndroidStageRegistry::new();
        let osc_bridge = OscBridge::new(&config.osc);
        let ableset_bridge = AbleSetBridge::new();
        let heartbeat_config = config.stage.heartbeat;
        let local_public_ip = Arc::new(config.network.local_public_ip);
        let mut state = Self::new_with_heartbeat(
            repo,
            companion_token,
            companion_enabled,
            companion_port,
            registry,
            android_stage_registry,
            osc_bridge.clone(),
            ableset_bridge.clone(),
            heartbeat_config,
            local_public_ip,
            startup_mode,
        );

        state.access_identity = AccessIdentity::for_site(&db_url, startup_mode); // #915

        // Pre-load group color cache from database
        let group_colors = state
            .repository
            .load_all_group_colors()
            .await
            .unwrap_or_default();
        *state.caches.group_color.write().await = group_colors;

        // Restore the operator-selected stage layout from the database (#384).
        // Without this, every restart/deploy reset the layout to the default
        // (worship-snv), silently blanking NDI stage displays after each deploy.
        // This is a pure read — it writes nothing on an unchanged DB, preserving
        // the second-startup-no-audit invariant (CLAUDE.md).
        {
            let persisted = state.load_persisted_stage_layout().await;
            *state.stage_layout.write().await = persisted;
        }
        // #799: same restore for the API layouts' text mode (pure read).
        state.restore_stage_text_mode().await;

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

        Self::apply_osc_settings(&state, &osc_bridge).await?;
        Self::apply_ableset_settings(&state, &ableset_bridge).await?;

        // Re-broadcast stage snapshots whenever AbleSet switches songs.
        state.spawn_ableset_rebroadcast(&ableset_bridge);
        // Refresh the AbleSet mismatch report whenever AbleSet's tracked
        // setlist changes, not only on boot/ack (#655 F2).
        state.spawn_ableset_setlist_change_refresh(&ableset_bridge);

        state
            .configure_companion_service(companion_enabled, companion_port)
            .await?;
        state.backfill_orphaned_playlist_entries_on_boot().await;
        state.spawn_background_tasks();
        state.maybe_spawn_sync(config.sync.peer_url.clone());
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

    /// Restore the active NDI video source on startup, gated on BOTH the NDI
    /// manager being available AND a hardware H264 encoder being registered
    /// (#333 item 6: without the encoder gate a stale GStreamer registry would
    /// re-trigger the 2026-05-24 wedge the moment auto-restore ran). On
    /// encoder-missing hosts the saved source is NOT re-activated and a
    /// structured warning is logged. Extracted from `from_config` to keep that
    /// constructor under the function-length cap.
    async fn restore_active_ndi_source(&self) {
        let manager_loaded = self.ndi_manager().is_some();
        // Encoder probe requires gstreamer::init() to have run. In production
        // main.rs calls presenter_ndi::init() before AppState is built; in tests
        // (AppState::in_memory) it doesn't, so gst::ElementFactory::find would
        // panic. We re-call init() here — idempotent via OnceLock — so the probe
        // is safe regardless of caller. If init fails the encoder is treated as
        // unavailable and the auto-restore branch is skipped (the safer default).
        let encoder_available = manager_loaded
            && presenter_ndi::init().is_ok()
            && presenter_ndi::hw_h264_encoder().is_some();
        if should_auto_restore_ndi(manager_loaded, encoder_available) {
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
        } else if manager_loaded && !encoder_available {
            tracing::warn!(
                "NDI auto-restore skipped: no hardware H264 encoder registered. \
                 Saved active source will NOT be re-activated on startup. \
                 Operator must investigate (likely stale GStreamer registry or \
                 missing VAAPI/NVENC packages) and explicitly re-activate via UI. \
                 See #333 item 6."
            );
        }
    }

    /// Spawn the background task that re-broadcasts stage snapshots whenever
    /// AbleSet switches songs. Extracted from `from_config` to keep that
    /// constructor under the function-length cap.
    fn spawn_ableset_rebroadcast(&self, ableset_bridge: &AbleSetBridge) {
        let mut rx = ableset_bridge.subscribe_song_changes();
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(()) => {
                        if let Err(err) = app.broadcast_stage_snapshots().await {
                            tracing::warn!(
                                ?err,
                                "failed to broadcast stage after AbleSet song change"
                            );
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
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

    async fn apply_ableset_settings(
        state: &Self,
        ableset_bridge: &AbleSetBridge,
    ) -> anyhow::Result<()> {
        let ableset_settings = state.repository.get_ableset_settings().await?;
        match ableset_bridge
            .apply_settings(ableset_settings.clone())
            .await
        {
            Ok(()) => {
                let snapshot = state.ableset_bridge.status_snapshot().await;
                if let Err(err) = state.refresh_ableset_cache(&snapshot).await {
                    tracing::warn!(?err, "failed to seed AbleSet cache");
                }
            }
            Err(err) => tracing::warn!(?err, "failed to initialise AbleSet tracker"),
        }
        Ok(())
    }

    // `cfg(any(test, feature = "ai-eval"))`, not bare `cfg(test)`: the #680
    // `ai_eval` binary (feature `ai-eval`, non-default — see Cargo.toml)
    // builds a fresh isolated `AppState` per corpus case the exact same way
    // the existing test suite already proves works, rather than duplicating
    // this constructor. A default (`cargo build`/`cargo check`, no
    // `--features ai-eval`) build is unaffected — this widens the SAME cfg
    // gate the test build already uses, adding one more condition that is
    // false by default.
    #[cfg(any(test, feature = "ai-eval"))]
    #[instrument(skip_all)]
    pub async fn in_memory() -> anyhow::Result<Self> {
        let repo = Repository::connect_in_memory().await?;
        let registry = ResolumeRegistry::new()?;
        let android_stage_registry = AndroidStageRegistry::new();
        let osc_bridge = OscBridge::new(&OscConfig::default());
        let ableset_bridge = AbleSetBridge::new();
        let state = Self::new(
            repo,
            None,
            false,
            DEFAULT_COMPANION_PORT,
            registry,
            android_stage_registry,
            osc_bridge.clone(),
            ableset_bridge.clone(),
        );
        state.ensure_demo_playlist().await?;
        state.sync_android_stage_displays().await?;

        Self::apply_osc_settings(&state, &osc_bridge).await?;
        Self::apply_ableset_settings(&state, &ableset_bridge).await?;

        state
            .configure_companion_service(false, DEFAULT_COMPANION_PORT)
            .await?;
        Ok(state)
    }

    // OSC methods are in osc.rs
    // AbleSet methods are in ableset.rs
    // Resolume and Android stage methods are in integrations.rs

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn repository(&self) -> &Repository {
        &self.repository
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

    pub fn ai_conversation(&self) -> &Arc<RwLock<Vec<ChatMessage>>> {
        &self.ai_conversation
    }

    /// Last-touched timestamp for idle auto-clear — see the field doc.
    pub fn ai_last_activity(&self) -> &Arc<RwLock<Option<SystemTime>>> {
        &self.ai_last_activity
    }

    /// #760: the shared SWR cache backing the `/healthz` `ai` verdict.
    pub(crate) fn ai_health_cache(&self) -> &Arc<crate::ai::health_cache::AiHealthCache> {
        &self.ai_health_cache
    }

    /// #764: the shared record of the most recent REAL AI completion's health,
    /// recorded by `run_agent` and consulted by `evaluate_ai_status`.
    pub(crate) fn ai_call_health(&self) -> &Arc<crate::ai::last_error::AiCallHealth> {
        &self.ai_call_health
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

        if let Err(err) = self
            .repository
            .set_app_setting(COMPANION_PORT_KEY, &port.to_string())
            .await
        {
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
            .set_app_setting(COMPANION_FEATURE_KEY, if enabled { "1" } else { "0" })
            .await
        {
            if let Err(rollback_err) = self
                .repository
                .set_app_setting(COMPANION_PORT_KEY, &previous_port.to_string())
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

    // Presentation cache, group-color, and API-stage methods are in api_stage.rs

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
