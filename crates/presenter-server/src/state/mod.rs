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
//!    - `stream`: StreamManager show-state cache (own lock; never held across a repository await)
//!
//! What the screens show is not here: `presenter_program::Program` keeps it and
//! orders its changes itself.
//!
//! If future changes require holding multiple locks, establish and document a consistent
//! acquisition order (e.g., alphabetical by field name) to prevent deadlocks.

pub(crate) mod ableset;
#[cfg(test)]
mod ableset_integration_tests;
mod ableset_mismatch;
mod ai_tips;
mod background_tasks;
pub(crate) mod bible;
mod bible_labels;
pub(crate) mod bible_show_log;
pub(crate) mod bible_suggestions;
mod companion;
mod companion_manager;
mod integrations;
pub(crate) mod interpreter_places;
pub(crate) mod interpreter_tips;
mod listen;
mod listen_transcription;
mod osc;
mod seed;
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
mod stage_announce;
// `pub` re-export below: `StartupMode` is consumed by the `main.rs` binary
// crate (gates the post-bind Android launch) and by `ServerConfig`, so a
// `pub fn startup_mode()` must return a `pub` type — see startup_mode.rs (#771).
pub mod startup_mode;
mod stream;
pub(crate) mod stream_assets;
mod stream_copies;
pub(crate) mod stream_fonts;
pub(crate) mod stream_nameplates;
mod stream_playback;
mod stream_presets;
#[cfg(test)]
mod sync_integration_tests;
#[cfg(test)]
mod sync_race_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod two_halls;

pub use startup_mode::StartupMode;

use crate::access::{AccessIdentity, ProgramKeys};
use crate::ai::service::AiService;
use crate::ai::soniox_spend::SonioxSpend;
use crate::{
    ableset::AbleSetBridge,
    android_stage::AndroidStageRegistry,
    config::ServerConfig,
    live::LiveHub,
    osc::OscBridge,
    resolume::ResolumeRegistry,
    stage_connections::{StageConnections, StageHeartbeatConfig},
    turn::TurnService,
};
use presenter_cameras::Cameras;
use presenter_core::{StageClientSnapshot, Tell};
use presenter_library::Songbook;
use presenter_persistence::{DatabaseSettings, Repository};
use presenter_program::Program;
use presenter_scripture::Scripture;
use presenter_sermons::Preparation;
use presenter_study::Study;
use std::sync::{atomic::Ordering, Arc};
use tracing::instrument;

use companion::{Switch, COMPANION_ENABLED, COMPANION_PORT};
pub(crate) use companion_manager::CompanionConfig;
use companion_manager::CompanionManager;
#[cfg(test)]
pub(crate) use seed::seed_sample_library;

/// The parts tell the open pages of their changes by themselves.
fn tell(live_hub: &LiveHub) -> Tell {
    let live_hub = live_hub.clone();
    Arc::new(move |event| live_hub.publish(event))
}

#[derive(Clone)]
pub struct AppState {
    repository: Repository,
    live_hub: LiveHub,
    /// The Bible's text.
    scripture: Scripture,
    preparation: Preparation,
    /// The songs, their slides and playlists (#1142).
    songbook: Songbook,
    /// What is on the screens now, and the one place that changes it (#1142).
    program: Program,
    /// What the study page reads, keeps and has written (#1142).
    study: Arc<Study>,
    /// The verses heard from the microphones (#852).
    suggestions: bible_suggestions::Suggestions,
    /// Companion (Bitfocus) integration state (see [`CompanionManager`]).
    companion: CompanionManager,
    resolume_registry: ResolumeRegistry,
    android_stage_registry: AndroidStageRegistry,
    stage_connections: StageConnections,
    heartbeat_config: StageHeartbeatConfig,
    /// The video source of the stage displays (#1142).
    cameras: Cameras,
    osc_bridge: OscBridge,
    ableset_bridge: AbleSetBridge,
    asked_songs: Arc<ableset::AskedSongs>,
    ai_config: Arc<crate::ai::config::AiConfig>,
    /// The AI chat's conversations, one per browser (#1076), each with its
    /// own #665 idle clear. `Arc` so every `AppState` clone shares them.
    ai_conversations: Arc<crate::ai::conversations::AiConversations>,
    ai: Arc<AiService>,
    /// `None` without Soniox's key.
    soniox_spend: Option<Arc<SonioxSpend>>,
    pub local_public_ip: Arc<Option<String>>,
    /// Cloudflare Realtime TURN minting (#502). Disabled (no-op) when the
    /// `PRESENTER_TURN_KEY_*` env vars are unset — on-LAN WebRTC is unaffected.
    turn: TurnService,
    /// #915: who a request is (verified Access token / remembered device).
    access_identity: Arc<AccessIdentity>,
    transcript_readers: Arc<ProgramKeys>,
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

impl AppState {
    pub(crate) fn new(repository: Repository, config: &ServerConfig) -> anyhow::Result<Self> {
        let android_stage_registry = AndroidStageRegistry::new(&config.android_stage);
        let stage_connections = StageConnections::new();
        // #990: the Android keep-alive reads which displays' pages connect.
        android_stage_registry.attach_stage_connections(stage_connections.clone());
        let provider = config.ai.provider.clone();
        let ai = Arc::new(AiService::new(repository.clone(), provider));
        let soniox_spend = SonioxSpend::new(
            &config.study.talks.speech,
            repository.clone(),
            config.ai.spend.is_development(),
        )?;
        let scripture = Scripture::new(repository.clone(), config.nlt.clone());
        let study = Study::new(
            config.study.clone(),
            repository.clone(),
            scripture.clone(),
            ai.clone(),
        );
        let live_hub = LiveHub::new();
        let tell = tell(&live_hub);
        let preparation = Preparation::new(repository.clone(), scripture.clone(), tell.clone());
        let songbook = Songbook::new(repository.clone(), tell);
        let ableset_bridge = AbleSetBridge::new();
        let program = Program::new(
            repository.clone(),
            songbook.clone(),
            ableset_bridge.follow_now_playing(),
        );
        let state = Self {
            cameras: Cameras::new(repository.clone()),
            repository,
            live_hub,
            scripture,
            preparation,
            songbook,
            program,
            study: Arc::new(study),
            suggestions: bible_suggestions::Suggestions::default(),
            companion: CompanionManager::new(&config.companion),
            resolume_registry: ResolumeRegistry::new()?,
            android_stage_registry,
            stage_connections,
            heartbeat_config: config.heartbeat,
            osc_bridge: OscBridge::new(&config.osc),
            ableset_bridge,
            asked_songs: Arc::default(),
            ai_config: Arc::new(config.ai.clone()),
            ai_conversations: Arc::default(),
            ai,
            soniox_spend,
            local_public_ip: Arc::new(config.local_public_ip.clone()),
            turn: TurnService::new(config.turn.clone()),
            access_identity: Arc::new(AccessIdentity::unconfigured()),
            transcript_readers: Arc::new(config.transcript_readers.clone()),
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
        // #771: neither in the validate probe boot, which starts nothing beyond
        // the DB + /healthz.
        if config.startup_mode.starts_integrations() {
            state.spawn_heartbeat_tasks();
        }
        Ok(state)
    }

    /// From now on the walls follow the program. They have what is on already:
    /// after a start this comes when that was brought back.
    fn drive_the_walls(&self) {
        let walls = self.resolume_registry.clone();
        tokio::spawn(crate::outputs::wall::follow(self.program.follow(), walls));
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

        // Before AbleSet's first song, which decides whether it stays (#1010).
        state.program.restore().await;

        state.songbook.playlists.ensure_one().await?;

        // #771: the single seam that gates every integration + background task.
        // In validate (schema-probe) mode migrations ran, the DB is open, and
        // `/healthz` serves above — but nothing that binds a fixed port, builds
        // the NDI pipeline, polls, or reaches the network starts. See the field
        // doc + `main`'s post-bind Android-launch gate.
        if !startup_mode.starts_integrations() {
            tracing::info!("startup mode: validate — integrations skipped");
            return Ok(state);
        }

        state.drive_the_walls();
        state.sync_resolume_hosts().await?;
        // #423: android stage displays are launched from `main` AFTER bind, not here (raced the listener) — see start_android_stage_displays.

        if let Err(err) = state.cameras.restore().await {
            tracing::warn!(?err, "the video source that was on could not be read");
        }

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
        state.apply_ableset_settings().await?;
        state.follow_the_setlist();

        state
            .configure_companion_service(state.companion_enabled(), state.companion_port())
            .await?;
        state.spawn_background_tasks();
        if let Some(other_hall) = config.shared.peer() {
            state.songbook.exchange.start(other_hall);
        }
        Ok(state)
    }

    // OSC settings application is in osc.rs (Self::apply_osc_settings)

    /// A new state on an in-memory database, for the tests and for `ai_eval`,
    /// which makes one for every case.
    #[cfg(any(test, feature = "ai-eval"))]
    #[instrument(skip_all)]
    pub async fn in_memory_with(config: &ServerConfig) -> anyhow::Result<Self> {
        let state = Self::new(Repository::connect_in_memory().await?, config)?;
        state.drive_the_walls();
        state.songbook.playlists.ensure_one().await?;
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

    /// The songs, their slides and the playlists.
    #[must_use]
    pub fn songbook(&self) -> &Songbook {
        &self.songbook
    }

    /// What is on the screens now.
    #[must_use]
    pub fn program(&self) -> &Program {
        &self.program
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
        let (repository, scripture) = (self.repository.clone(), self.scripture.clone());
        self.preparation = Preparation::new(repository, scripture, tell(&self.live_hub));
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

    pub(crate) fn soniox_spend(&self) -> Option<&Arc<SonioxSpend>> {
        self.soniox_spend.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn set_test_soniox(&mut self, spend: Option<Arc<SonioxSpend>>) {
        self.soniox_spend = spend;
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

    /// The video source of the stage displays.
    #[must_use]
    pub fn cameras(&self) -> &Cameras {
        &self.cameras
    }

    /// With a stand-in for the NDI library and the encoder. What the computer of
    /// the test has makes no difference then.
    #[cfg(test)]
    pub(crate) async fn with_a_receiver() -> (Self, Arc<presenter_cameras::StandIn>) {
        let mut state = Self::in_memory().await.expect("a state");
        let receiver = presenter_cameras::StandIn::new();
        let stand_in = Some(Arc::clone(&receiver));
        state.cameras = Cameras::on_a_test(state.repository.clone(), stand_in);
        (state, receiver)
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
