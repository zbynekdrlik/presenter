//! The settings the server starts with. Each part keeps its own beside its
//! code; [`ServerConfig`] reads them all from one [`Env`].

use crate::access::{AccessConfig, ProgramKeys};
use crate::ai::config::AiConfig;
use crate::android_stage::AndroidStageConfig;
use crate::https::HttpsConfig;
use crate::router::study_site;
use crate::stage_connections::StageHeartbeatConfig;
use crate::state::{CompanionConfig, StartupMode};
use crate::turn::TurnKey;
use anyhow::Context;
use presenter_graphics::GraphicsConfig;
use presenter_kit::{Account, ApiKey, Env, Peer};
use presenter_listen::ListenConfig;
use presenter_scripture::NltConfig;
use presenter_study::StudyConfig;
use std::path::{Path, PathBuf};

pub const DEFAULT_SERVER_PORT: u16 = 80;
pub(crate) const GUEST_HOST_VAR: &str = "PRESENTER_GUEST_HOST";
const DEFAULT_DATABASE_URL: &str = "sqlite://presenter_dev.db";

pub struct ServerConfig {
    pub port: u16,
    pub startup_mode: StartupMode,
    /// Another server on this machine may already hold their fixed ports.
    pub skip_mock_integrations: bool,
    /// The name under which the study stands alone.
    pub study_host: Option<String>,
    pub(crate) shared: Shared,
    pub(crate) companion: CompanionConfig,
    /// Where Ableton's notes come to, over the stored setting.
    pub(crate) notes_port: Option<u16>,
    pub(crate) heartbeat: StageHeartbeatConfig,
    /// The church's public address as Cloudflare sees it (`/api/network-mode`).
    /// The start asks the internet for it when it is not set.
    pub(crate) local_public_ip: Option<String>,
    pub(crate) turn: Option<TurnKey>,
    pub(crate) access: AccessConfig,
    /// The programs that may read what the microphones heard.
    pub(crate) transcript_readers: ProgramKeys,
    /// `None` = off, `Err` = on, but a value cannot be used.
    pub(crate) https: Option<Result<HttpsConfig, String>>,
    pub(crate) nlt: NltConfig,
    pub(crate) study: StudyConfig,
    pub(crate) listen: ListenConfig,
    pub(crate) android_stage: AndroidStageConfig,
    pub(crate) graphics: GraphicsConfig,
    pub(crate) ai: AiConfig,
}

/// What more than one part needs.
pub(crate) struct Shared {
    pub(crate) database_url: String,
    /// The other site, without a slash at the end. Not set: no song sync.
    pub(crate) sync_peer_url: Option<String>,
    /// The guests' public name, as [`bare_host`] gives it.
    pub(crate) guest_host: Option<String>,
    /// Listening, reading aloud and the transcripts of talks are all Soniox.
    pub(crate) soniox: Option<Account>,
}

impl ServerConfig {
    /// A wrong port refuses the start. Any other wrong value counts as not set.
    pub fn read(env: &Env) -> anyhow::Result<Self> {
        let port = match env.raw("PRESENTER_PORT") {
            Some(raw) => raw
                .parse()
                .with_context(|| format!("invalid PRESENTER_PORT value: {raw}"))?,
            None => DEFAULT_SERVER_PORT,
        };
        let shared = Shared::read(env);
        Ok(Self {
            port,
            startup_mode: StartupMode::read(env),
            skip_mock_integrations: env.raw("PRESENTER_SKIP_MOCK_INTEGRATIONS").is_some(),
            companion: CompanionConfig::read(env),
            notes_port: crate::osc::port_of(env),
            heartbeat: StageHeartbeatConfig::read(env),
            local_public_ip: env.text("PRESENTER_LOCAL_PUBLIC_IP"),
            study_host: study_site::host(env),
            turn: TurnKey::read(env),
            access: AccessConfig::read(env, &shared),
            transcript_readers: ProgramKeys::read(env),
            https: HttpsConfig::read(env, &shared),
            nlt: NltConfig::read(env),
            study: StudyConfig::read(env, &shared.for_study()),
            listen: ListenConfig::read(env, &shared.for_listening()),
            android_stage: AndroidStageConfig::read(env),
            graphics: GraphicsConfig::read(env, &shared.folder_or_here()),
            ai: AiConfig::read(env, &shared),
            shared,
        })
    }

    /// The service on this database, with nothing else set.
    #[cfg(test)]
    pub(crate) fn for_tests(database_url: impl AsRef<str>) -> Self {
        let database = ("PRESENTER_DB_URL", database_url.as_ref());
        let mut config = Self::read(&Env::of(&[database])).unwrap();
        config.listen = config.listen.for_tests();
        config
    }

    /// The same, with the settings of the stream's graphics.
    #[cfg(test)]
    pub(crate) fn with_graphics(mut self, variables: &[(&str, &str)]) -> Self {
        self.graphics = GraphicsConfig::read(&Env::of(variables), Path::new("."));
        self
    }

    /// The same, with the four microphones on the test device.
    #[cfg(test)]
    pub(crate) fn with_mics(mut self) -> Self {
        self.listen = self.listen.with_mics();
        self
    }
}

impl Shared {
    pub(crate) fn read(env: &Env) -> Self {
        // An empty address stays empty and refuses the start: the default would
        // open a new, empty database in place of the site's own.
        let database_url = env.raw("PRESENTER_DB_URL").unwrap_or(DEFAULT_DATABASE_URL);
        let peer = env.text("PRESENTER_SYNC_PEER_URL");
        let peer = peer.map(|url| url.trim_end_matches('/').to_string());
        let site = env.text_or("PRESENTER_SITE", "unnamed");
        let soniox = |key| Account {
            key: ApiKey(key),
            holder: format!("presenter {}", site.to_lowercase()),
        };
        Self {
            database_url: database_url.to_string(),
            sync_peer_url: peer.filter(|url| !url.is_empty()),
            guest_host: env.text(GUEST_HOST_VAR).map(|host| bare_host(&host)),
            soniox: env.text("PRESENTER_LISTEN_SONIOX_API_KEY").map(soniox),
        }
    }

    /// The folder of the database's file: what a site keeps beside it lies there.
    /// `None` for a database that is only in the memory.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        let url = &self.database_url;
        let path = url.strip_prefix("sqlite://").unwrap_or(url);
        let path = path.strip_prefix("sqlite:").unwrap_or(path);
        let file = path.split('?').next().unwrap_or(path);
        if file.is_empty() || file.contains(":memory:") {
            return None;
        }
        let folder = Path::new(file).parent();
        let folder = folder.filter(|it| !it.as_os_str().is_empty());
        Some(folder.unwrap_or_else(|| Path::new(".")).to_path_buf())
    }

    fn folder_or_here(&self) -> PathBuf {
        self.folder().unwrap_or_else(|| PathBuf::from("."))
    }

    /// The other hall's server.
    pub(crate) fn peer(&self) -> Option<Peer> {
        self.sync_peer_url.as_deref().and_then(Peer::at)
    }

    fn for_listening(&self) -> presenter_listen::Given {
        presenter_listen::Given {
            folder: self.folder_or_here(),
            guest_host: self.guest_host.clone(),
            soniox: self.soniox.clone(),
        }
    }

    fn for_study(&self) -> presenter_study::Given {
        presenter_study::Given {
            folder: self.folder_or_here(),
            peer: self.peer(),
            soniox: self.soniox.clone(),
        }
    }
}

/// A `Host` value as a site's name is compared: lowercase, no port, no
/// trailing dot.
pub(crate) fn bare_host(host: &str) -> String {
    let host = host.trim().to_ascii_lowercase();
    let without_port = match host.rsplit_once(':') {
        Some((name, port))
            if (!name.contains(':') || name.ends_with(']'))
                && port.chars().all(|c| c.is_ascii_digit()) =>
        {
            name
        }
        _ => host.as_str(),
    };
    without_port.trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn read(variables: &[(&str, &str)]) -> ServerConfig {
        ServerConfig::read(&Env::of(variables)).unwrap()
    }

    #[test]
    fn an_empty_environment_gives_the_defaults() {
        let config = read(&[]);
        assert_eq!(config.port, 80);
        assert_eq!(config.shared.database_url, "sqlite://presenter_dev.db");
        assert_eq!(config.startup_mode, StartupMode::Normal);
        assert!(!config.skip_mock_integrations);
        assert_eq!(config.companion.token, None);
        assert_eq!(config.companion.enabled_override, None);
        assert_eq!(config.companion.port_override, None);
        assert_eq!(config.notes_port, None);
        assert_eq!(config.heartbeat.interval, Duration::from_millis(1500));
    }

    #[test]
    fn a_key_debug_print_hides_the_key() {
        let printed = format!("{:?}", ApiKey("SECRETKEY".to_string()));
        assert!(!printed.contains("SECRETKEY"));
    }

    #[test]
    fn a_wrong_port_refuses_the_start() {
        for wrong in ["", "http", "70000"] {
            let read = ServerConfig::read(&Env::of(&[("PRESENTER_PORT", wrong)]));
            let said = read.err().expect(wrong).to_string();
            assert_eq!(said, format!("invalid PRESENTER_PORT value: {wrong}"));
        }
        assert_eq!(read(&[("PRESENTER_PORT", "0")]).port, 0);
    }

    #[test]
    fn an_empty_database_address_is_not_the_default_one() {
        assert_eq!(read(&[("PRESENTER_DB_URL", "")]).shared.database_url, "");
    }

    #[test]
    fn the_mock_integrations_are_skipped_whatever_the_value() {
        for value in ["1", "0", ""] {
            let config = read(&[("PRESENTER_SKIP_MOCK_INTEGRATIONS", value)]);
            assert!(config.skip_mock_integrations, "{value:?}");
        }
    }

    #[test]
    fn a_companion_setting_overrides_and_a_wrong_one_does_not() {
        let config = read(&[
            ("PRESENTER_COMPANION_TOKEN", "abc"),
            ("PRESENTER_COMPANION_ENABLED", "0"),
            ("PRESENTER_COMPANION_PORT", "28175"),
        ]);
        assert_eq!(config.companion.token.as_deref(), Some("abc"));
        assert_eq!(config.companion.enabled_override, Some(false));
        assert_eq!(config.companion.port_override, Some(28_175));
        let config = read(&[
            ("PRESENTER_COMPANION_TOKEN", ""),
            ("PRESENTER_COMPANION_ENABLED", "maybe"),
            ("PRESENTER_COMPANION_PORT", "0"),
        ]);
        // An empty token still refuses a client that sends another one.
        assert_eq!(config.companion.token.as_deref(), Some(""));
        assert_eq!(config.companion.enabled_override, None);
        assert_eq!(config.companion.port_override, None);
    }

    #[test]
    fn the_osc_listen_port_is_a_positive_port() {
        let port = |value| read(&[("PRESENTER_OSC_LISTEN_PORT", value)]).notes_port;
        assert_eq!(port("1200"), Some(1200));
        assert_eq!(port("0"), None);
        assert_eq!(port("bad"), None);
    }

    #[test]
    fn the_heartbeat_takes_milliseconds_and_keeps_the_default_for_a_wrong_value() {
        let config = read(&[
            ("PRESENTER_HEARTBEAT_INTERVAL_MS", "not-a-number"),
            ("PRESENTER_HEARTBEAT_GRACE_MS", "0"),
            ("PRESENTER_HEARTBEAT_DISCONNECT_MS", "9000"),
        ]);
        assert_eq!(config.heartbeat.interval, Duration::from_millis(1500));
        assert_eq!(config.heartbeat.grace, Duration::ZERO);
        assert_eq!(config.heartbeat.disconnect_after, Duration::from_secs(9));
    }

    #[test]
    fn the_listening_is_given_the_databases_folder_the_guests_name_and_the_key() {
        let given = |variables: &[(&str, &str)]| Shared::read(&Env::of(variables)).for_listening();
        let folder = |url| given(&[("PRESENTER_DB_URL", url)]).folder;
        let dev = "sqlite:///opt/presenter-dev/presenter.db?mode=rwc";
        assert_eq!(folder(dev), PathBuf::from("/opt/presenter-dev"));
        assert_eq!(folder("sqlite::memory:?cache=shared"), PathBuf::from("."));
        assert_eq!(folder("sqlite://presenter_dev.db"), PathBuf::from("."));
        assert_eq!(folder(""), PathBuf::from("."));
        let set = given(&[
            (GUEST_HOST_VAR, " Listen.Example.org:443 "),
            ("PRESENTER_LISTEN_SONIOX_API_KEY", " test-key-not-real\n"),
        ]);
        assert_eq!(set.guest_host.as_deref(), Some("listen.example.org"));
        let soniox = set.soniox.unwrap();
        assert_eq!(soniox.key.0, "test-key-not-real");
        assert_eq!(soniox.holder, "presenter unnamed");
        let blank = given(&[
            (GUEST_HOST_VAR, " "),
            ("PRESENTER_LISTEN_SONIOX_API_KEY", "  "),
        ]);
        assert!(blank.guest_host.is_none() && blank.soniox.is_none());
    }

    #[test]
    fn the_study_is_given_the_databases_folder_the_other_hall_and_the_key() {
        let config = read(&[
            (
                "PRESENTER_DB_URL",
                "sqlite:///opt/presenter-dev/presenter.db",
            ),
            ("PRESENTER_SYNC_PEER_URL", "http://hall.example.org/"),
            ("PRESENTER_LISTEN_SONIOX_API_KEY", "test-key-not-real"),
            ("PRESENTER_SITE", "SNV"),
        ]);
        let (aloud, stories) = (&config.study.aloud, &config.study.stories);
        assert!(aloud.dir.starts_with("/opt/presenter-dev"));
        for peer in [&aloud.peer, &stories.peer] {
            let peer = peer.as_ref().map(presenter_kit::Peer::base);
            assert_eq!(peer, Some("http://hall.example.org"));
        }
        let speech = &config.study.talks.speech;
        for account in [&aloud.account, &speech.account] {
            let account = account.as_ref().unwrap();
            assert_eq!(account.key.0, "test-key-not-real");
            assert_eq!(account.call_name("talk"), "presenter snv talk");
        }
    }

    #[test]
    fn a_host_is_compared_lowercase_without_its_port() {
        assert_eq!(bare_host("Listen.Example.org"), "listen.example.org");
        assert_eq!(bare_host("listen.example.org:8080"), "listen.example.org");
        assert_eq!(bare_host("listen.example.org."), "listen.example.org");
        assert_eq!(bare_host("localhost:18999"), "localhost");
        assert_eq!(bare_host("[::1]:80"), "[::1]");
    }

    #[test]
    fn the_public_ip_is_trimmed_and_an_empty_one_is_not_set() {
        let ip = |value| read(&[("PRESENTER_LOCAL_PUBLIC_IP", value)]).local_public_ip;
        assert_eq!(read(&[]).local_public_ip, None);
        assert_eq!(ip(""), None);
        assert_eq!(ip("   "), None);
        assert_eq!(ip("  203.0.113.50  ").as_deref(), Some("203.0.113.50"));
    }

    #[test]
    fn the_sync_peer_is_trimmed_without_its_last_slash_and_an_empty_one_is_not_set() {
        let peer = |url| {
            read(&[("PRESENTER_SYNC_PEER_URL", url)])
                .shared
                .sync_peer_url
        };
        assert_eq!(read(&[]).shared.sync_peer_url, None);
        assert_eq!(peer(""), None);
        assert_eq!(peer("   "), None);
        assert_eq!(
            peer("  http://100.101.72.101/ ").as_deref(),
            Some("http://100.101.72.101")
        );
    }
}
