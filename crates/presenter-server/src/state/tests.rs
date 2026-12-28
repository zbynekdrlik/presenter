use super::*;
use crate::live::LiveEvent;
use crate::router::asked::raw;
use axum::http::{Method, StatusCode};
use presenter_core::{
    bible::BibleIngestionBatch, AbleSetSettingsDraft, BiblePassage, BibleReference,
    BibleSlideOutput, BibleTranslation, Library, LibraryId, Presentation, PresentationId, Slide,
    SlideContent, SlideId, SlideText,
};

/// Regression for #333 item 6: the startup auto-restore branch must skip when
/// no hardware H264 encoder is registered. Otherwise the host can immediately
/// re-enter the wedge state that took prod down on 2026-05-24 (encoder probe
/// succeeded after registry rescan → supervisor activated source → pipeline
/// melted the N100). The predicate is the single decision point and is
/// dependency-injected for testability.
#[test]
fn should_auto_restore_ndi_requires_manager_and_encoder() {
    assert!(super::should_auto_restore_ndi(true, true));
    assert!(
        !super::should_auto_restore_ndi(true, false),
        "must skip restore when NDI manager exists but no encoder is registered \
         (#333 item 6 — prevent immediate re-melt after registry rescan)"
    );
    assert!(!super::should_auto_restore_ndi(false, true));
    assert!(!super::should_auto_restore_ndi(false, false));
}

/// Regression for #339: cold-reboot verification of PR #334 on prod
/// (2026-05-24 17:07 CEST) reproduced the boot-time race. Item 1's forced
/// registry rescan executed (log line emitted) but the resulting registry
/// still showed the `va` plugin with zero features — `vah264enc` remained
/// unregistered for ~50s after boot. Item 6's encoder gate correctly
/// skipped the auto-restore (host stayed administrable), but the user
/// still had to manually restart presenter to get streaming back.
///
/// Fix: add `ExecStartPre` that polls `gst-inspect-1.0 vah264enc` until
/// the encoder is probeable (capped at 30s by `timeout`). systemd will
/// not exec the presenter binary until the encoder is visible, closing
/// the boot race without code-side polling.
///
/// This test pins the ExecStartPre line in BOTH unit files (prod +
/// dev). Without both files, a partial revert would re-open the race
/// on one environment.
#[test]
fn presenter_service_blocks_start_until_h264_encoder_probeable() {
    let prod = include_str!("../../../../scripts/deploy/presenter.service");
    let dev = include_str!("../../../../scripts/deploy/presenter-dev.service");
    for (name, src) in [("presenter.service", prod), ("presenter-dev.service", dev)] {
        // Tighten substring-only checks (deep-review 🔵 #4) by pinning all
        // required tokens on the SAME line. A refactor that leaves comments
        // mentioning the encoders but removes the actual probe would still
        // have satisfied substring assertions across the whole file.
        let exec_pre = src
            .lines()
            .find(|l| l.trim_start().starts_with("ExecStartPre="))
            .unwrap_or_else(|| {
                panic!(
                    "{name}: missing ExecStartPre directive — the binary can exec \
                 before /dev/dri/renderD128 is fully usable for VA-API (see #339 \
                 prod cold-reboot reproduction 2026-05-24 17:07 CEST)"
                )
            });
        let exec_pre_trimmed = exec_pre.trim_start();
        assert!(
            exec_pre_trimmed.starts_with("ExecStartPre=-"),
            "{name}: ExecStartPre must use leading `-` (best-effort prefix). \
             Without `-`, a host that cannot satisfy the gate (no GPU, or the script \
             not yet deployed) would fail the whole unit — blocking non-NDI features \
             (lyrics, Bible, timers) from starting. The encoder gate inside presenter \
             takes over instead (#339). Line: {exec_pre}"
        );
        // #539: the gate moved from an inline `timeout 30 sh -c 'until gst-inspect …'`
        // into a script, because it must SKIP the wait on a host that can never satisfy
        // it (no GPU / render node the service user cannot open) instead of burning the
        // full timeout on every start, and it must know the modern nvcodec encoders
        // (#541). The unit's job is to CALL that gate — the gate's own behaviour is
        // pinned by tests/deploy/deploy-config.test.sh.
        assert!(
            exec_pre.contains("wait-for-h264-encoder.sh"),
            "{name}: ExecStartPre must call the encoder-ready gate script \
             (scripts/deploy/wait-for-h264-encoder.sh). Without it the binary can exec \
             before /dev/dri/renderD128 is usable for VA-API and NDI stays down until a \
             manual restart (#339, prod cold-reboot 2026-05-24 17:07 CEST). Line: {exec_pre}"
        );
    }

    // The gate must probe the way the SERVER decides — a real one-frame encode through
    // `gst-launch-1.0` (#541/#547), not a `gst-inspect --exists` name lookup, which only
    // re-reads the cached plugin registry and therefore can neither see a late-registering
    // encoder nor notice a registered-but-broken one.
    let gate = include_str!("../../../../scripts/deploy/wait-for-h264-encoder.sh");
    assert!(
        gate.contains("gst-launch-1.0") && gate.contains("videotestsrc"),
        "the encoder gate must probe FUNCTIONALLY (videotestsrc → encoder → fakesink via \
         gst-launch-1.0), the same check presenter_ndi runs before it trusts an encoder. \
         A name-only `gst-inspect --exists` answers from the registry cache: it green-lit \
         encoders the server then rejected, and its poll loop never rescanned (#547)."
    );
    // …and it must not fall back to one. (Comments may still NAME `gst-inspect-1.0` —
    // they explain why it is wrong — so only executable lines are checked.)
    let name_lookup_in_code = gate
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .any(|line| line.contains("gst-inspect-1.0"));
    assert!(
        !name_lookup_in_code,
        "the gate must not probe with a `gst-inspect` registry name lookup (#547)"
    );

    // …and it must cover EVERY encoder the server can select — derived from the server's
    // own list, so adding a 5th candidate cannot silently escape the gate. The software
    // fallback is excluded: it needs no GPU, so there is nothing to wait for.
    //
    // Read the gate's actual `ENCODERS=(…)` array, NOT the file text: half the candidate
    // names also appear in the script's prose (it explains WHY nvh264enc is dead), so a
    // whole-file `contains` was green even with the name deleted from the array.
    let probed = gate
        .lines()
        .find_map(|line| line.trim().strip_prefix("ENCODERS=("))
        .and_then(|rest| rest.split(')').next())
        .expect("the gate must declare its candidates as ENCODERS=(…)")
        .split_whitespace()
        .collect::<Vec<_>>();

    let expected: Vec<_> = presenter_ndi::H264_ENCODER_CANDIDATES
        .iter()
        .copied()
        .filter(|name| *name != "x264enc")
        .collect();

    assert_eq!(
        probed, expected,
        "the encoder gate must probe exactly the encoders the server can select, in the \
         same priority order (presenter_ndi::H264_ENCODER_CANDIDATES minus the software \
         fallback). A gate that misses one either stalls the start (waiting for an \
         encoder that will never register) or lets the binary exec before the one it \
         WILL use is ready (#339, #541)"
    );
}

/// Regression for #335: cap presenter.service resource usage so a runaway
/// NDI pipeline cannot wedge the entire host. The 2026-05-24 prod incident
/// showed that once `whepserversink` spawned multiple per-consumer
/// encoders, the N100 saturated all 4 cores within 3 minutes — sshd and
/// presenter both stopped responding to TCP handshakes; recovery required
/// power-cycling. CPUQuota leaves at least one core for sshd. MemoryMax
/// bounds growth so the kernel's per-service OOM kicks in before the
/// host-wide OOM killer. TasksMax caps thread/process explosion if a
/// pipeline rebuild leaks (e.g. a leaked tokio task per failed retry).
///
/// Without this test, a future deploy-script refactor could silently
/// drop these directives — re-opening the wedge failure mode that took
/// prod offline. Both unit files (prod + dev) are pinned.
#[test]
fn presenter_service_has_resource_limits() {
    let prod = include_str!("../../../../scripts/deploy/presenter.service");
    let dev = include_str!("../../../../scripts/deploy/presenter-dev.service");
    for (name, src) in [("presenter.service", prod), ("presenter-dev.service", dev)] {
        assert!(
            src.contains("CPUQuota="),
            "{name}: missing CPUQuota directive — runaway pipeline can saturate \
             all cores and lock out sshd (see #335 + 2026-05-24 prod incident)"
        );
        assert!(
            src.contains("MemoryMax="),
            "{name}: missing MemoryMax directive — runaway pipeline can grow \
             until host-wide OOM killer fires unpredictable victims (#335)"
        );
        assert!(
            src.contains("TasksMax="),
            "{name}: missing TasksMax directive — pipeline rebuilds that leak \
             tasks can exhaust the kernel PID space (#335)"
        );
    }
}

#[tokio::test]
async fn empty_state_does_not_auto_seed_library() {
    // Regression guard for issue #228: server startup must NOT auto-import any
    // library. The Import Data workflow is the ONLY (re)populate path.
    let state = AppState::in_memory().await.unwrap();
    let libraries = state.songbook().libraries.read_all().await.unwrap();
    assert!(
        libraries.is_empty(),
        "expected empty libraries on fresh state, found {}",
        libraries.len()
    );
}

#[tokio::test]
async fn trigger_bible_passage_publishes_event_and_state() {
    let state = AppState::in_memory().await.unwrap();
    let translation = BibleTranslation::new("test", "Test", "en");
    let reference = BibleReference::new("John", 3, 16, 16).unwrap();
    let passage = BiblePassage::new(
        reference.clone(),
        translation.clone(),
        "For God so loved".to_string(),
    );
    let batch = BibleIngestionBatch::new(translation, vec![passage]).unwrap();
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();

    let mut rx = state.live_hub().subscribe();
    let broadcast = state
        .trigger_bible_passage(
            "test",
            &reference,
            Default::default(),
            crate::state::bible_show_log::BibleShowOrigin::internal(
                crate::state::bible_show_log::BibleShowSource::Trigger,
            ),
        )
        .await
        .unwrap();
    assert_eq!(broadcast.passage.reference, reference);
    assert!(state.active_bible_broadcast().await.is_some());

    match rx.recv().await.unwrap() {
        LiveEvent::Bible { broadcast: evt } => {
            assert_eq!(evt.passage.translation.code, "test");
        }
        other => panic!("unexpected live event: {other:?}"),
    }
    match rx.recv().await.unwrap() {
        LiveEvent::BibleSlide { output } => {
            assert_eq!(output.main_reference, "John 3:16 (TEST)");
            assert_eq!(output.main_text, "16. For God so loved");
            assert_eq!(state.active_bible_slide_output().await, Some(output));
        }
        other => panic!("expected the wall output, got {other:?}"),
    }
    // #1009: every wall change ends with its time.
    match rx.recv().await.unwrap() {
        LiveEvent::BibleWall { wall } => assert_eq!(wall.source, None),
        other => panic!("expected the time of the change, got {other:?}"),
    }

    state.clear_bible_broadcast().await;
    match rx.recv().await.unwrap() {
        LiveEvent::BibleCleared => {}
        other => panic!("expected bible cleared event, got {other:?}"),
    }

    assert!(state.active_bible_broadcast().await.is_none());
    assert!(state.active_bible_slide_output().await.is_none());
}

#[tokio::test]
async fn trigger_bible_passage_without_secondary_text_has_no_secondary_reference() {
    let state = AppState::in_memory().await.unwrap();
    let translation = BibleTranslation::new("test", "Test", "en");
    let reference = BibleReference::new("John", 3, 16, 16).unwrap();
    let passage = BiblePassage::new(
        reference.clone(),
        translation.clone(),
        "For God so loved".to_string(),
    );
    let batch = BibleIngestionBatch::new(translation, vec![passage]).unwrap();
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();
    state
        .preparation()
        .change_preferences(presenter_core::BiblePreferencesDraft {
            secondary_translation: Some("test".to_string()),
            ..Default::default()
        })
        .await
        .unwrap();

    let overrides = crate::state::bible::BibleTriggerOverrides {
        main_text: None,
        translation_text: Some(String::new()),
    };
    state
        .trigger_bible_passage(
            "test",
            &reference,
            overrides,
            crate::state::bible_show_log::BibleShowOrigin::internal(
                crate::state::bible_show_log::BibleShowSource::Trigger,
            ),
        )
        .await
        .unwrap();

    let output = state.active_bible_slide_output().await.unwrap();
    assert_eq!(output.secondary_text, "");
    assert_eq!(output.secondary_reference, "");
}

#[tokio::test]
async fn from_config_against_empty_db_leaves_libraries_empty() {
    // Integration-level regression guard for issue #228: the production
    // constructor path (AppState::from_config) must not auto-import any
    // library on startup. This complements empty_state_does_not_auto_seed_library
    // which covers the in-memory test fixture path.
    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());

    let config = crate::config::ServerConfig::for_tests(url);
    let state = AppState::from_config(&config).await.expect("from_config");
    let libraries = state
        .songbook()
        .libraries
        .read_all()
        .await
        .expect("libraries");
    assert!(
        libraries.is_empty(),
        "production startup must NOT auto-seed libraries (found {} on fresh DB)",
        libraries.len()
    );
}

/// Build a `ServerConfig` pointed at a specific on-disk SQLite file so two
/// successive `AppState::from_config` calls share the same database — i.e. a
/// faithful "server restart" against persistent data.
/// Regression for #771: the schema-validation probe boot MUST NOT start any
/// integration. The deploy "Validate database schema" step runs the release
/// binary against a COPY of the live DB while the real service still holds the
/// fixed Companion port (18175) — before this fix the probe took the normal
/// boot path, tried to bind Companion, and the collision was misreported as a
/// broken migration (Deploy run 34760844535). This asserts that in
/// `StartupMode::Validate`, even with Companion ENABLED in config, the server
/// never binds the Companion port, and `/healthz` still serves (migrations +
/// DB open + readiness) with an empty `ndi_pipelines` and the cold AI
/// placeholder (no outbound AI probe).
#[tokio::test]
async fn validate_startup_mode_starts_no_integrations_but_serves_healthz() {
    // Reserve a free port, then release it, so `companion.port_override` names a
    // port that is genuinely free at boot — a NORMAL boot with Companion enabled
    // WOULD bind it; the point of the test is that a VALIDATE boot does not.
    let companion_port = {
        let probe = tokio::net::TcpListener::bind("0.0.0.0:0")
            .await
            .expect("reserve port");
        probe.local_addr().expect("local addr").port()
    };

    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let mut config = crate::config::ServerConfig::for_tests(url);
    config.companion.enabled_override = Some(true);
    config.companion.port_override = Some(companion_port);
    config.startup_mode = crate::state::StartupMode::Validate;

    let state = AppState::from_config(&config)
        .await
        .expect("from_config (validate)");

    assert!(
        state.startup_mode().is_validate(),
        "state must record the validate startup mode"
    );
    assert!(
        !state.companion_server_running().await,
        "validate mode must NOT start the Companion websocket even when enabled in config"
    );

    // The Companion port the config asked for must be free — proof the probe
    // boot never bound it (the #771 `Address already in use` collision).
    let rebind = tokio::net::TcpListener::bind(("0.0.0.0", companion_port)).await;
    assert!(
        rebind.is_ok(),
        "the Companion port must be free after a validate boot (probe must not bind it)"
    );
    drop(rebind);

    // `/healthz` must still serve — migrations ran, the DB is open, readiness is
    // green — with an empty NDI pipeline list and the cold AI placeholder (no
    // outbound AI probe from a validate run).
    let (status, body) = raw(&state, Method::GET, "/healthz", None).await;
    assert_eq!(status, StatusCode::OK, "/healthz must serve");
    assert_eq!(
        body["ndi_pipelines"],
        serde_json::json!([]),
        "validate boot activates no NDI pipeline"
    );
    assert_eq!(
        body["ai"]["connected"],
        serde_json::json!(false),
        "validate /healthz returns the cold AI placeholder, not a live probe verdict"
    );
    assert_eq!(
        body["ai"]["error"], "AI status not yet available",
        "validate /healthz reuses the SWR cold placeholder (no outbound AI request)"
    );
}

/// #852: the Normal boot starts the listening from `spawn_background_tasks`; the
/// test fails if that start is ever dropped.
#[tokio::test]
async fn the_normal_boot_starts_the_listening() {
    use presenter_core::listen::status::DanteState;

    let state = AppState::in_memory().await.expect("in-memory state");
    assert_eq!(state.listen_status().dante.state, DanteState::NotStarted);
    state.spawn_background_tasks();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while state.listen_status().dante.state != DanteState::NoInterface {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the listening never started: {:?}",
            state.listen_status()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(state.listen_status().mics.is_empty());
}

/// #852: the schema probe boot never opens a Dante device next to the live
/// service's: the listening is started only from `spawn_background_tasks`.
#[tokio::test]
async fn validate_startup_mode_never_starts_the_listening() {
    use presenter_core::listen::status::DanteState;

    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let mut config = crate::config::ServerConfig::for_tests(url).with_mics();
    config.startup_mode = crate::state::StartupMode::Validate;
    let state = AppState::from_config(&config)
        .await
        .expect("from_config (validate)");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let status = state.listen_status();
    assert_eq!(
        status.dante.state,
        DanteState::NotStarted,
        "validate mode never starts the device"
    );
    assert_eq!(status.mics.len(), 4, "the box has its mics, unheard");
}

/// #852 C7a: the schema probe boot never contacts a listening provider.
#[tokio::test]
async fn validate_startup_mode_never_checks_the_listening_providers() {
    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let mut config = crate::config::ServerConfig::for_tests(url);
    config.startup_mode = crate::state::StartupMode::Validate;
    let state = AppState::from_config(&config)
        .await
        .expect("from_config (validate)");
    let (checks, connects) = presenter_listen::testing::refused_checks();
    state.listen.set_providers(checks);
    let (status, _) = raw(&state, Method::POST, "/listen/providers/check", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(connects.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// Regression for issue #384: the selected stage layout MUST survive a server
/// restart. Before the fix it was kept in memory only, so every `presenter.service` restart silently reset the layout to
/// `DEFAULT_STAGE_LAYOUT_CODE` — blanking NDI stage displays after every deploy
/// (found during 2026-06-12 prod testing of PR #382).
///
/// The recorded answers (`stage.txt`) come from ONE in-memory AppState without a
/// restart, so they cannot catch this. This test constructs a SECOND AppState
/// from the SAME on-disk DB and asserts the persisted layout is restored, not
/// the default.
#[tokio::test]
async fn stage_layout_persists_across_restart() {
    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());

    // First "boot": set a non-default layout, then drop the state.
    {
        let state = AppState::from_config(&crate::config::ServerConfig::for_tests(&url))
            .await
            .expect("from_config (first boot)");
        // Sanity: a fresh DB starts on the default layout.
        assert_eq!(
            state.program().shown().layout.code,
            presenter_core::DEFAULT_STAGE_LAYOUT_CODE,
            "fresh DB must start on the default layout"
        );
        state
            .program()
            .choose_layout("timer")
            .await
            .expect("set layout to timer");
        assert_eq!(state.program().shown().layout.code, "timer");
    }

    // Second "boot" against the SAME DB file — this is the restart.
    let restarted = AppState::from_config(&crate::config::ServerConfig::for_tests(url))
        .await
        .expect("from_config (restart)");
    assert_eq!(
        restarted.program().shown().layout.code,
        "timer",
        "stage layout must persist across restart, not reset to default (#384)"
    );
}

/// Regression guard tied to the CLAUDE.md startup invariant
/// (`second_startup_writes_no_audit_rows`): loading the persisted stage layout
/// on startup is a READ and must not write any `settings_audit` rows on an
/// unchanged DB. A second restart on the same DB produces zero new audit rows.
#[tokio::test]
async fn stage_layout_load_on_startup_writes_no_audit_rows() {
    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());

    // First boot: select a layout (this is an intentional change).
    {
        let state = AppState::from_config(&crate::config::ServerConfig::for_tests(&url))
            .await
            .expect("from_config (first boot)");
        state
            .program()
            .choose_layout("timer")
            .await
            .expect("set layout to timer");
    }

    // Second boot — record the audit count, then a third boot must add nothing.
    let second = AppState::from_config(&crate::config::ServerConfig::for_tests(&url))
        .await
        .expect("from_config (second boot)");
    let count_after_second = second
        .repository()
        .list_settings_audit(None, None, None, 10_000)
        .await
        .expect("list audit")
        .len();
    drop(second);

    let third = AppState::from_config(&crate::config::ServerConfig::for_tests(url))
        .await
        .expect("from_config (third boot)");
    let count_after_third = third
        .repository()
        .list_settings_audit(None, None, None, 10_000)
        .await
        .expect("list audit")
        .len();

    assert_eq!(
        count_after_second, count_after_third,
        "startup load of stage layout must not write audit rows on an unchanged DB"
    );
}

// --- #346 manager-decomposition coverage ------------------------------------
//
// The CompanionManager / BibleManager extraction was a pure
// field relocation, but it touched one body line in each of the accessor /
// cache methods below, pulling them into the diff-scoped mutation gate. These
// tests pin the behaviors those methods promise so the gate's mutants die —
// they exercise the real success paths, not the relocation per se.

#[tokio::test]
async fn companion_token_returns_configured_token() {
    // Kills companion_token -> {None, Some(""), Some("xyzzy")}: a state built
    // with a real token must return exactly that token, not a stand-in.
    let mut config = crate::config::ServerConfig::for_tests("sqlite::memory:");
    config.companion.token = Some("super-secret-token".to_string());
    let state = AppState::in_memory_with(&config).await.unwrap();
    assert_eq!(state.companion_token(), Some("super-secret-token"));

    // And the default (no-token) state returns None — kills the Some("") /
    // Some("xyzzy") mutants which would force a token where none exists.
    let no_token = AppState::in_memory().await.unwrap();
    assert_eq!(no_token.companion_token(), None);
}

#[tokio::test]
async fn set_companion_settings_updates_enabled_and_port() {
    // Kills: companion_enabled -> {true,false}, companion_port -> {0,1},
    // set_companion_settings -> Ok(()), configure_companion_service -> Ok(()).
    // A no-op stub for any of these would leave the atomics at their defaults
    // (disabled / DEFAULT_COMPANION_PORT) and the assertions below would fail.
    let state = AppState::in_memory().await.unwrap();
    assert!(!state.companion_enabled(), "fresh state is disabled");
    assert_eq!(
        state.companion_port(),
        super::companion::DEFAULT_COMPANION_PORT
    );

    // Pick a free ephemeral port so enabling actually binds a real listener
    // (configure_companion_service must run; a no-op stub would not change state).
    let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);

    state.set_companion_settings(true, port).await.unwrap();
    assert!(
        state.companion_enabled(),
        "companion must be enabled after set_companion_settings(true, _)"
    );
    assert_eq!(
        state.companion_port(),
        port,
        "companion port must reflect the value just set"
    );

    // Side effect of configure_companion_service: the websocket server must be
    // actually LISTENING on the port. This kills the `configure_companion_service
    // -> Ok(())` mutant — a no-op stub would set the atomics (so the asserts
    // above still pass) but never bind the listener, so this connect would fail.
    let connected = tokio::net::TcpStream::connect(("127.0.0.1", port)).await;
    assert!(
        connected.is_ok(),
        "companion server must be listening on port {port} after enable — \
         configure_companion_service must have bound the listener, not no-op'd"
    );
    drop(connected);

    // Disabling flips it back and persists a different port — proves the setter
    // writes both fields, not a fixed value — AND tears the listener down so the
    // port is free again (further proof configure_companion_service ran).
    state
        .set_companion_settings(false, super::companion::DEFAULT_COMPANION_PORT)
        .await
        .unwrap();
    assert!(!state.companion_enabled());
    assert_eq!(
        state.companion_port(),
        super::companion::DEFAULT_COMPANION_PORT
    );
}

#[tokio::test]
async fn trigger_and_read_bible_slide_output() {
    // Kills trigger_bible_slide_output -> () and active_bible_slide_output -> None:
    // after triggering an output it must be readable back verbatim.
    let state = AppState::in_memory().await.unwrap();
    assert!(
        state.active_bible_slide_output().await.is_none(),
        "no slide output before any trigger"
    );

    let output = BibleSlideOutput::new(
        "For God so loved the world",
        "John 3:16 (NIV)",
        "",
        "",
        chrono::Utc::now(),
    );
    state
        .trigger_bible_slide_output(
            output.clone(),
            super::bible::BibleSlideReferenceMetadata::default(),
            super::bible_show_log::BibleShowOrigin {
                source: super::bible_show_log::BibleShowSource::Api,
                device: None,
                client_ip: "anonymous".to_string(),
            },
        )
        .await;

    let active = state
        .active_bible_slide_output()
        .await
        .expect("slide output must be readable after trigger");
    assert_eq!(active.main_text, "For God so loved the world");
    assert_eq!(active.main_reference, "John 3:16 (NIV)");

    // The legacy broadcast must also be set (trigger updates both) — a `-> ()`
    // stub would leave both empty.
    assert!(
        state.active_bible_broadcast().await.is_some(),
        "legacy bible broadcast must be set by trigger_bible_slide_output"
    );
}

#[tokio::test]
async fn ableset_resolves_presentation_through_cache() {
    // Kills resolve_ableset_presentation -> Ok(None)/Ok(Some(default)),
    // ensure_ableset_cache -> Ok(()), refresh_ableset_cache -> Ok(()): enabling
    // AbleSet with a digit-prefixed library and resolving the prefix must return
    // the matching presentation id (which requires the cache to be built).
    let state = AppState::in_memory().await.unwrap();

    // Seed a library with a digit-prefixed presentation so extract_song_prefix
    // (length 3) yields a cacheable key "001".
    let pres = Presentation::new(
        "001 Amazing Grace",
        vec![Slide::new(
            0,
            SlideContent::new(
                SlideText::new("Amazing grace").unwrap(),
                SlideText::new("Úžasná milosť").unwrap(),
                SlideText::new("").unwrap(),
                None,
            ),
        )
        .with_id(SlideId::new())],
    )
    .unwrap()
    .with_id(PresentationId::new());
    let expected_id = pres.id;
    let library = Library::new("Hymnal", vec![pres])
        .unwrap()
        .with_id(LibraryId::new());
    state.repository().upsert_library(&library).await.unwrap();

    // Enable AbleSet pointing at that library (start_tracker spawns async and
    // returns Ok without a live host, so the snapshot reports enabled=true).
    let draft = AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: "Hymnal".to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(
            draft,
            presenter_persistence::SettingsAuditSource::HttpSetter,
            "test",
        )
        .await
        .unwrap();

    let resolved = state
        .resolve_ableset_presentation("001")
        .await
        .expect("resolve must not error");
    assert_eq!(
        resolved,
        Some(expected_id),
        "AbleSet prefix '001' must resolve to the seeded presentation via the \
         (re)built cache — a None/default/no-op stub would not"
    );

    // Unknown prefix resolves to None — proves the lookup discriminates rather
    // than always returning the same id.
    let missing = state.resolve_ableset_presentation("999").await.unwrap();
    assert_eq!(missing, None, "unknown prefix must resolve to None");
}

#[tokio::test]
async fn ableset_cache_invalidates_after_presentation_create_delete_rename() {
    // #575 regression: `AbleSetLibraryCache` was read again ONLY after
    // `update_ableset_settings` — create/delete/rename left it stale
    // forever (the 2026-07-24 SNV incident: a deleted song kept resolving,
    // new songs never did, until the settings were re-saved verbatim).
    // Build the cache once, then create/delete/rename presentations WITHOUT
    // touching AbleSet settings again, and prove every mutation is reflected
    // on the very next resolve.
    let state = AppState::in_memory().await.unwrap();

    let library = state.songbook().libraries.add("Hymnal").await.unwrap();
    let original = state
        .songbook()
        .songs
        .add(library.id, "001 Original", None)
        .await
        .unwrap()
        .presentation;
    let keep = state
        .songbook()
        .songs
        .add(library.id, "002 Keep", None)
        .await
        .unwrap()
        .presentation;

    let draft = AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: "Hymnal".to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(
            draft,
            presenter_persistence::SettingsAuditSource::HttpSetter,
            "test",
        )
        .await
        .unwrap();

    // Build the cache: "001" resolves to the original presentation.
    assert_eq!(
        state.resolve_ableset_presentation("001").await.unwrap(),
        Some(original.id),
        "cache must resolve the seeded song before any mutation"
    );

    // Mutate the presentation set WITHOUT touching AbleSet settings again —
    // this is the exact scenario that left the cache stale in production.
    let created = state
        .songbook()
        .songs
        .add(library.id, "003 Brand New", None)
        .await
        .unwrap()
        .presentation;
    state.songbook().songs.delete(original.id).await.unwrap();
    state
        .songbook()
        .songs
        .rename(keep.id, "004 Renamed")
        .await
        .unwrap();

    assert_eq!(
        state.resolve_ableset_presentation("003").await.unwrap(),
        Some(created.id),
        "a song created after the cache was built must be resolvable without a settings re-save"
    );
    assert_eq!(
        state.resolve_ableset_presentation("001").await.unwrap(),
        None,
        "a deleted song must stop resolving without a settings re-save"
    );
    assert_eq!(
        state.resolve_ableset_presentation("004").await.unwrap(),
        Some(keep.id),
        "a renamed song must resolve under its new prefix without a settings re-save"
    );
    assert_eq!(
        state.resolve_ableset_presentation("002").await.unwrap(),
        None,
        "the old prefix of a renamed song must stop resolving after the rename"
    );
}

#[tokio::test]
async fn ableset_cache_invalidates_after_library_rename() {
    // #575: renaming the AbleSet-tracked library must not leave the cache
    // resolving against the OLD library-name match forever.
    let state = AppState::in_memory().await.unwrap();
    let library = state.songbook().libraries.add("Old Name").await.unwrap();
    let song = state
        .songbook()
        .songs
        .add(library.id, "001 Song", None)
        .await
        .unwrap()
        .presentation;

    let draft = AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: "Old Name".to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(
            draft,
            presenter_persistence::SettingsAuditSource::HttpSetter,
            "test",
        )
        .await
        .unwrap();
    assert_eq!(
        state.resolve_ableset_presentation("001").await.unwrap(),
        Some(song.id)
    );

    // Rename the tracked library WITHOUT touching AbleSet settings.
    state
        .songbook()
        .libraries
        .rename(library.id, "New Name")
        .await
        .unwrap();

    // The cache's own `library_name` was "Old Name"; the actual DB library
    // is now "New Name", so a stale cache would keep resolving against a
    // library that AbleSet settings claim to track but no longer exists
    // under that name. After invalidation, resolve must rebuild against the
    // CURRENT settings.library_name ("Old Name") — which no longer matches
    // any library — and correctly return None.
    assert_eq!(
        state.resolve_ableset_presentation("001").await.unwrap(),
        None,
        "after the tracked library is renamed away, a stale cache entry must not survive"
    );
}

/// #546: `GET /integrations/video-sources/status` is a STATIC segment sitting next to
/// `/integrations/video-sources/{id}`. axum's matchit gives static segments priority, so
/// the status route wins — but nothing in the tree pinned that, and a future reorder or a
/// switch to a wildcard would silently route `/status` into the `{id}` handler (which
/// would then look up a video source whose id is the literal string "status" and 404).
/// This asserts the status handler actually answers.
#[tokio::test]
async fn video_source_status_route_is_not_shadowed_by_the_id_route() {
    let state = AppState::in_memory().await.unwrap();
    let address = "/integrations/video-sources/status";
    let (status, json) = raw(&state, Method::GET, address, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the status route must answer — a 404/405 means `{{id}}` swallowed it"
    );
    assert!(
        json.get("sources").is_some() && json.get("ndiAvailable").is_some(),
        "the status payload, not the by-id payload: {json}"
    );
}

// ── #600: AbleSet miss visibility + ring buffer ─────────────────────────────

/// Helper: seed an in-memory state with a digit-prefixed library and enable
/// AbleSet pointing at it, mirroring the existing AbleSet test setup.
async fn seed_ableset_with_song(
    library_name: &str,
    song_name: &str,
) -> (crate::state::AppState, presenter_core::PresentationId) {
    let state = AppState::in_memory().await.unwrap();
    let library = state.songbook().libraries.add(library_name).await.unwrap();
    let presentation = state
        .songbook()
        .songs
        .add(library.id, song_name, None)
        .await
        .unwrap()
        .presentation;

    let draft = presenter_core::AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: library_name.to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(
            draft,
            presenter_persistence::SettingsAuditSource::HttpSetter,
            "test",
        )
        .await
        .unwrap();
    (state, presentation.id)
}

/// #600: a resolution MISS must be recorded in the attempt ring buffer with
/// `found=false`. On prod a miss leaves zero evidence — a WARN log (asserted
/// separately) and the ring buffer are the diagnostic trail operators need.
#[tokio::test]
async fn ableset_miss_is_recorded_in_attempt_ring_buffer() {
    let (state, _) = seed_ableset_with_song("Hymnal", "001 Amazing Grace").await;

    // Resolve a prefix that does NOT exist in the seeded library.
    let result = state.resolve_ableset_presentation("999").await.unwrap();
    assert_eq!(result, None, "unknown prefix must resolve to None");

    // The ring buffer must have recorded this miss.
    let attempts = state.ableset_status_snapshot().await.recent_attempts;
    let last = attempts.last().expect("at least one attempt recorded");
    assert_eq!(last.input, "999", "input prefix must be recorded");
    assert!(!last.found, "a miss must be recorded as found=false");
}

/// #600: a resolution HIT must be recorded in the attempt ring buffer with
/// `found=true`. This proves the buffer tracks every attempt, not just misses.
#[tokio::test]
async fn ableset_hit_is_recorded_in_attempt_ring_buffer() {
    let (state, expected_id) = seed_ableset_with_song("Hymnal", "001 Amazing Grace").await;

    let result = state.resolve_ableset_presentation("001").await.unwrap();
    assert_eq!(result, Some(expected_id));

    let attempts = state.ableset_status_snapshot().await.recent_attempts;
    let last = attempts.last().expect("at least one attempt recorded");
    assert_eq!(last.input, "001");
    assert!(last.found, "a hit must be recorded as found=true");
}

/// #600: the ring buffer must cap at 20 entries (FIFO eviction). Without a
/// cap, a long-running prod instance accumulates entries forever.
#[tokio::test]
async fn ableset_ring_buffer_caps_at_twenty_entries() {
    let (state, _) = seed_ableset_with_song("Hymnal", "001 Amazing Grace").await;

    // Resolve 25 different prefixes to overflow the 20-entry cap.
    for i in 0..25 {
        let prefix = format!("{i:03}");
        let _ = state.resolve_ableset_presentation(&prefix).await.unwrap();
    }

    let attempts = state.ableset_status_snapshot().await.recent_attempts;
    assert_eq!(
        attempts.len(),
        20,
        "ring buffer must cap at 20 entries, got {}",
        attempts.len()
    );
    // The FIRST 5 entries (000-004) must have been evicted; the buffer must
    // contain entries 005-024.
    assert_eq!(
        attempts.first().map(|a| a.input.as_str()),
        Some("005"),
        "oldest entries must have been evicted (FIFO)"
    );
    assert_eq!(
        attempts.last().map(|a| a.input.as_str()),
        Some("024"),
        "newest entry must be the last one pushed"
    );
}

/// #600: the status says how many songs are known, since when, and what is
/// wrong with them.
#[tokio::test]
async fn ableset_cache_exposes_size_last_updated_and_last_error_for_status() {
    let (state, _) = seed_ableset_with_song("Hymnal", "001 Amazing Grace").await;

    // A successful resolve triggers a cache rebuild (library matched, one
    // presentation with a valid prefix).
    let _ = state.resolve_ableset_presentation("001").await.unwrap();

    let status = state.ableset_status_snapshot().await;
    assert_eq!(
        status.cache_size,
        Some(1),
        "cache_size must report the one seeded presentation"
    );
    assert!(
        status.cache_last_updated.is_some(),
        "last_updated must be set after a cache rebuild"
    );
    assert_eq!(
        status.cache_last_error.as_deref(),
        None,
        "last_error must be None when the library was found and has valid prefixes"
    );
}

/// #600: when the tracked library does not exist in the DB, `last_error` must
/// be "library not found" — surfaced so operators can see WHY resolution is
/// failing without SSH access.
#[tokio::test]
async fn ableset_cache_records_library_not_found_error_on_rebuild() {
    let state = AppState::in_memory().await.unwrap();

    // Enable AbleSet pointing at a library that does NOT exist.
    let draft = presenter_core::AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: "Nonexistent Library".to_string(),
        song_prefix_length: 3,
    };
    state
        .update_ableset_settings(
            draft,
            presenter_persistence::SettingsAuditSource::HttpSetter,
            "test",
        )
        .await
        .unwrap();

    let _ = state.resolve_ableset_presentation("001").await.unwrap();

    let status = state.ableset_status_snapshot().await;
    assert_eq!(
        status.cache_size,
        Some(0),
        "no entries when the library does not exist"
    );
    assert_eq!(
        status.cache_last_error.as_deref(),
        Some("library not found"),
        "last_error must explain the miss reason"
    );
}

/// `/healthz` flags a manager it could not read (`ndi_pipelines_busy`), so the
/// stage's last-resort reload guard does not read the empty list as "source
/// down" while a source switch holds the manager's lock.
#[tokio::test]
async fn health_endpoint_flags_an_unreadable_ndi_manager() {
    use super::ndi_control::{FakeNdiControl, NdiManagerHandle, StartOutcome};
    use serde_json::json;
    let mut state = AppState::in_memory().await.unwrap();
    let fake = FakeNdiControl::with_outcome(StartOutcome::Ok);
    state.set_ndi_handle(NdiManagerHandle::Fake(fake.clone()));

    let (status, read) = raw(&state, Method::GET, "/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["ndi_pipelines_busy"], json!(false), "{read}");

    fake.set_snapshots_unreadable();
    let (status, busy) = raw(&state, Method::GET, "/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(busy["ndi_pipelines_busy"], json!(true), "{busy}");
    assert_eq!(busy["ndi_pipelines"], json!([]), "{busy}");
}
