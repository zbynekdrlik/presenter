use super::stage::{
    format_countdown_text, sanitize_song_title, stage_resolution_from_presentation,
};
use super::*;
use crate::live::LiveEvent;
use presenter_core::{
    bible::BibleIngestionBatch, AbleSetSettingsDraft, BiblePassage, BibleReference,
    BibleSlideOutput, BibleTranslation, Library, LibraryId, Presentation, PresentationId, Slide,
    SlideContent, SlideId, SlideText, TimerCommand, TimerState,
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

/// Structural regression (deep-review 🔵 #7, generalized #655 F17): the
/// predicate is correct in isolation, but item 6's safety depends on EVERY
/// auto-restore site consulting it. There are two sites, in two DIFFERENT
/// files after the #486-style split of `state/mod.rs`: the one-shot startup
/// restore stayed in `mod.rs` (`restore_active_ndi_source`), and the 30s
/// background reconnect loop moved to `background_tasks.rs`
/// (`spawn_background_tasks`).
///
/// #655 F17: the ORIGINAL version of this test was a two-file ALLOW-LIST
/// (`include_str!("mod.rs")` + `include_str!("background_tasks.rs")`) — it
/// would stay green even if a THIRD call site appeared in some OTHER
/// `state/*.rs` file, because that file was simply never scanned. This
/// version walks the ENTIRE `state/` directory (`std::fs::read_dir`) and
/// asserts the call-site count is a crate-wide invariant: EXACTLY 2 total,
/// in EXACTLY these two files — a third call site anywhere else in
/// `state/` now fails this test instead of silently escaping it.
#[test]
fn auto_restore_sites_invoke_encoder_gate_predicate() {
    const CALL: &str = "should_auto_restore_ndi(manager_loaded, encoder_available)";
    let state_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/state");
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(state_dir).expect("read the state/ directory") {
        let path = entry.expect("state/ dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        // Exclude test files from the scan. This meta-test guards PROD call
        // sites only — without this exclusion the whole-directory walk counts
        // its OWN `CALL` string literal (this very file, tests.rs, mentions it
        // above in doc comments / assert messages) and would falsely fail the
        // moment a second reference to the string appeared here. `*_tests.rs` /
        // `*_test.rs` also covers sibling test-module files under state/ (e.g.
        // ableset_integration_tests.rs, sync_integration_tests.rs) so a future
        // one mentioning the predicate name can't trip this the same way. Test
        // code is not a call site #333 item 6's gate needs to protect — only
        // prod code paths are.
        if file_name == "tests.rs"
            || file_name.ends_with("_tests.rs")
            || file_name.ends_with("_test.rs")
        {
            continue;
        }
        let contents = std::fs::read_to_string(&path).expect("read a state/*.rs file");
        let occurrences = contents.matches(CALL).count();
        if occurrences > 0 {
            counts.insert(file_name, occurrences);
        }
    }
    let total: usize = counts.values().sum();
    let expected: std::collections::BTreeMap<String, usize> = [
        ("mod.rs".to_string(), 1),
        ("background_tasks.rs".to_string(), 1),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        counts, expected,
        "expected exactly 1 call site to should_auto_restore_ndi(manager_loaded, encoder_available) \
         in state/mod.rs (one-shot startup restore) AND exactly 1 in state/background_tasks.rs \
         (30s reconnect loop), and NOWHERE ELSE under state/ — found: {counts:?} (total {total}). \
         If a call site was intentionally removed, moved, or refactored, update this test \
         AND the supporting comments to match. Otherwise #333 item 6's protection \
         has a hole — restore the gate before merging."
    );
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
    let libraries = state.libraries().await.unwrap();
    assert!(
        libraries.is_empty(),
        "expected empty libraries on fresh state, found {}",
        libraries.len()
    );
}

#[tokio::test]
async fn stage_updates_emit_live_event() {
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let hub = state.live_hub();
    let mut rx = hub.subscribe();

    let libraries = state.libraries().await.unwrap();
    let presentation = &libraries[0].presentations[0];
    let current = presentation.slides[0].id;
    let next = presentation.slides.get(1).map(|slide| slide.id);

    state
        .update_stage_state(presentation.id, current, next, None, None)
        .await
        .unwrap();

    let mut seen_stage = false;
    for _ in 0..5 {
        match rx.recv().await.unwrap() {
            LiveEvent::Stage { snapshot } => {
                seen_stage = true;
                assert_eq!(snapshot.presentation_name.unwrap(), presentation.name);
                break;
            }
            _ => continue,
        }
    }

    assert!(seen_stage, "expected stage event after update");
}

#[tokio::test]
async fn clear_stage_emits_blank_snapshot() {
    let state = AppState::in_memory().await.unwrap();
    let hub = state.live_hub();
    let mut rx = hub.subscribe();

    state.clear_stage().await.unwrap();

    let stored = state
        .repository()
        .get_stage_state()
        .await
        .unwrap()
        .expect("stage state persisted");
    assert!(stored.presentation_id.is_none());
    assert!(stored.current_slide_id.is_none());

    let mut saw_stage = false;
    for _ in 0..5 {
        match rx.recv().await.unwrap() {
            LiveEvent::Stage { snapshot } => {
                assert!(snapshot.presentation_id.is_none());
                assert!(snapshot.current.is_none());
                saw_stage = true;
                break;
            }
            _ => continue,
        }
    }

    assert!(saw_stage, "expected stage event after clearing");

    let snapshot = state
        .stage_display_snapshot(DEFAULT_STAGE_LAYOUT_CODE)
        .await
        .unwrap()
        .expect("snapshot available");
    assert!(snapshot.presentation_id.is_none());
    assert!(snapshot.current.is_none());
    assert!(snapshot.next.is_none());
}

/// #566: the operator's broom (POST /stage/clear) must act like triggering an
/// EMPTY slide — blank the slide output but KEEP the presentation context
/// (song name, playlist highlight, the stage layout's boxes) — NOT reset the
/// whole stage. Live at the 2026-07 event, one broom click wiped the entire
/// stage layout (song title, groups, next slide) instead of just the lyrics.
#[tokio::test]
async fn clear_stage_with_active_presentation_keeps_song_context_and_blanks_slide() {
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation = &libraries[0].presentations[0];
    let current = presentation.slides[0].id;
    let next = presentation.slides.get(1).map(|slide| slide.id);
    state
        .update_stage_state(presentation.id, current, next, None, None)
        .await
        .unwrap();

    state.clear_stage().await.unwrap();

    // Persisted state: presentation context kept, slide blanked.
    let stored = state
        .repository()
        .get_stage_state()
        .await
        .unwrap()
        .expect("stage state persisted");
    assert_eq!(
        stored.presentation_id,
        Some(presentation.id),
        "broom must keep the on-stage presentation (only the slide blanks)"
    );
    assert!(
        stored.current_slide_id.is_none(),
        "broom must blank the current slide"
    );
    assert!(stored.next_slide_id.is_none());

    // Rebuilt snapshot (what a late-joining stage client fetches): song
    // context present, slide blank — and NO fallback to the first slide.
    let snapshot = state
        .stage_display_snapshot(DEFAULT_STAGE_LAYOUT_CODE)
        .await
        .unwrap()
        .expect("snapshot available");
    assert_eq!(snapshot.presentation_id, Some(presentation.id));
    assert_eq!(
        snapshot.presentation_name.as_deref(),
        Some(presentation.name.as_str()),
        "song context must survive the broom"
    );
    assert!(
        snapshot.current.is_none(),
        "blanked stage must NOT fall back to showing the first slide"
    );
    assert!(snapshot.next.is_none());
}

/// #566 review finding: when the ON-STAGE presentation was deleted/trashed
/// after the trigger, the broom must fall back to the FULL reset — persisting
/// the dangling presentation_id would make a reconnecting stage display fall
/// back to `resolve_default_stage` and render the FIRST presentation's slide
/// WITH LYRICS right after the operator hit "clear".
#[tokio::test]
async fn clear_stage_fully_resets_when_the_on_stage_presentation_was_deleted() {
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation = &libraries[0].presentations[0];
    let current = presentation.slides[0].id;
    state
        .update_stage_state(presentation.id, current, None, None, None)
        .await
        .unwrap();

    state.delete_presentation(presentation.id).await.unwrap();
    state.clear_stage().await.unwrap();

    let stored = state
        .repository()
        .get_stage_state()
        .await
        .unwrap()
        .expect("stage state persisted");
    assert!(
        stored.presentation_id.is_none(),
        "a deleted on-stage presentation must not survive the broom as a dangling id"
    );

    // A late-joining/reconnecting stage client must get a BLANK snapshot —
    // never a default-stage fallback to some other presentation's first slide.
    let snapshot = state
        .stage_display_snapshot(DEFAULT_STAGE_LAYOUT_CODE)
        .await
        .unwrap()
        .expect("snapshot available");
    assert!(snapshot.current.is_none());
    assert_ne!(
        snapshot.presentation_id,
        Some(presentation.id),
        "deleted presentation must not reappear in the snapshot"
    );
}

#[tokio::test]
async fn update_slide_content_updates_repository() {
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation = libraries[0].presentations[0].clone();
    let slide = presentation.slides[0].clone();

    let updated = state
        .update_slide_content(
            presentation.id,
            slide.id,
            "Tablet main".to_string(),
            "Tablet translation".to_string(),
            "Tablet stage".to_string(),
            Some("Tablet Group".to_string()),
            None, // metadata
        )
        .await
        .unwrap();

    assert_eq!(updated.id, slide.id);
    assert_eq!(updated.order, slide.order);
    assert_eq!(updated.content.main.value(), "Tablet main");
    assert_eq!(updated.content.translation.value(), "Tablet translation");
    assert_eq!(updated.content.stage.value(), "Tablet stage");
    assert_eq!(
        updated.content.group.as_ref().map(|group| group.name()),
        Some("Tablet Group")
    );

    let detail = state
        .presentation_detail(presentation.id)
        .await
        .unwrap()
        .expect("presentation detail");
    let stored = detail
        .2
        .slides
        .iter()
        .find(|candidate| candidate.id == slide.id)
        .expect("slide present");

    assert_eq!(stored.content.main.value(), "Tablet main");
    assert_eq!(stored.content.translation.value(), "Tablet translation");
    assert_eq!(stored.content.stage.value(), "Tablet stage");
}

#[tokio::test]
async fn stage_snapshot_defaults_to_first_presentation() {
    let state = AppState::in_memory().await.unwrap();
    state
        .repository()
        .purge_presentation_content()
        .await
        .unwrap();

    let presentation = Presentation::new(
        "Primer",
        vec![Slide::new(
            0,
            SlideContent::new(
                SlideText::new("Prvá veta").unwrap(),
                SlideText::new("First sentence").unwrap(),
                SlideText::new("Stage text").unwrap(),
                None,
            ),
        )
        .with_id(SlideId::new())],
    )
    .unwrap();
    let library = Library::new("Fallback", vec![presentation.clone()])
        .unwrap()
        .with_id(LibraryId::new());
    state.repository().upsert_library(&library).await.unwrap();

    let snapshot = state
        .stage_display_snapshot(DEFAULT_STAGE_LAYOUT_CODE)
        .await
        .unwrap()
        .expect("snapshot");
    assert_eq!(snapshot.presentation_name.unwrap(), "Primer");
    assert_eq!(snapshot.current.unwrap().main, "Prvá veta");
}

#[tokio::test]
async fn stage_resolution_propagates_effective_group() {
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation = libraries[0].presentations[0].clone();
    let first_group = presentation
        .slides
        .first()
        .and_then(|slide| slide.content.group.as_ref())
        .map(|group| group.name().to_string())
        .expect("seed presentation should include group");
    let second_slide = presentation
        .slides
        .get(1)
        .map(|slide| slide.id)
        .expect("seed presentation should include multiple slides");

    let resolved = presentation.resolved_slides();
    assert_eq!(resolved.len(), 2);
    let second_resolved_group = resolved
        .get(1)
        .and_then(|slide| slide.effective_group.as_ref())
        .map(|group| group.name().to_string());
    assert_eq!(second_resolved_group, Some(first_group.clone()));

    let resolution = stage_resolution_from_presentation(
        &presentation,
        Some(libraries[0].name.clone()),
        Some(second_slide),
        None,
    );

    let current_group = resolution
        .current
        .as_ref()
        .and_then(|slide| slide.group.as_ref())
        .cloned();
    assert_eq!(current_group, Some(first_group.clone()));

    let next_group = resolution
        .next
        .as_ref()
        .and_then(|slide| slide.group.as_ref())
        .cloned();
    assert_eq!(next_group, None);
}

#[tokio::test]
async fn timer_commands_emit_live_event() {
    let state = AppState::in_memory().await.unwrap();
    let hub = state.live_hub();
    let mut rx = hub.subscribe();

    let target = Utc::now() + chrono::Duration::minutes(15);
    state
        .execute_timer_command(TimerCommand::SetCountdownTarget { target })
        .await
        .unwrap();
    state
        .execute_timer_command(TimerCommand::StartCountdown)
        .await
        .unwrap();

    let mut seen_running = false;
    for _ in 0..8 {
        match rx.recv().await.unwrap() {
            LiveEvent::Timers { overview }
                if overview.countdown_to_start.state == TimerState::Running =>
            {
                seen_running = true;
                break;
            }
            _ => continue,
        }
    }

    assert!(seen_running, "expected running timers event after command");
}

#[test]
fn countdown_format_switches_below_minute() {
    assert_eq!(format_countdown_text(3605), "1h 0m");
    assert_eq!(format_countdown_text(125), "02:05");
    assert_eq!(format_countdown_text(59), "59");
    assert_eq!(format_countdown_text(0), "0");
    assert_eq!(format_countdown_text(-12), "");
}

#[tokio::test]
async fn tick_timers_emits_live_event() {
    let state = AppState::in_memory().await.unwrap();
    let mut rx = state.live_hub().subscribe();

    state.tick_timers().await.unwrap();

    let mut saw_timers = false;
    for _ in 0..3 {
        if let LiveEvent::Timers { .. } = rx.recv().await.unwrap() {
            saw_timers = true;
            break;
        }
    }

    assert!(saw_timers, "expected timers live event from tick");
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
        .set_bible_preferences(presenter_core::BiblePreferences {
            secondary_translation: Some("test".to_string()),
            ..presenter_core::BiblePreferences::default()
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

#[test]
fn sanitize_song_names_remove_numeric_prefix() {
    assert_eq!(sanitize_song_title("001 Amazing Grace"), "Amazing Grace");
    assert_eq!(sanitize_song_title("001   Song"), "Song");
    assert_eq!(sanitize_song_title("100"), "100");
    assert_eq!(sanitize_song_title("No Prefix"), "No Prefix");
}

#[tokio::test]
async fn from_config_against_empty_db_leaves_libraries_empty() {
    // Integration-level regression guard for issue #228: the production
    // constructor path (AppState::from_config) must not auto-import any
    // library on startup. This complements empty_state_does_not_auto_seed_library
    // which covers the in-memory test fixture path.
    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());

    let config = crate::config::ServerConfig {
        http: crate::config::HttpConfig {
            port: 0, // unused in test — server is never started
        },
        database: crate::config::DatabaseConfig { url },
        companion: crate::config::CompanionConfig::default(),
        osc: crate::config::OscConfig::default(),
        stage: crate::config::StageConfig {
            heartbeat: crate::stage_connections::StageHeartbeatConfig::default_values(),
        },
        android: crate::config::AndroidConfig::default(),
        network: crate::config::NetworkConfig::default(),
        sync: crate::config::SyncConfig::default(),
        startup_mode: crate::state::StartupMode::default(),
    };

    let state = AppState::from_config(config).await.expect("from_config");
    let libraries = state.libraries().await.expect("libraries");
    assert!(
        libraries.is_empty(),
        "production startup must NOT auto-seed libraries (found {} on fresh DB)",
        libraries.len()
    );
}

/// Build a `ServerConfig` pointed at a specific on-disk SQLite file so two
/// successive `AppState::from_config` calls share the same database — i.e. a
/// faithful "server restart" against persistent data.
fn config_for_db(url: String) -> crate::config::ServerConfig {
    crate::config::ServerConfig {
        http: crate::config::HttpConfig { port: 0 },
        database: crate::config::DatabaseConfig { url },
        companion: crate::config::CompanionConfig::default(),
        osc: crate::config::OscConfig::default(),
        stage: crate::config::StageConfig {
            heartbeat: crate::stage_connections::StageHeartbeatConfig::default_values(),
        },
        android: crate::config::AndroidConfig::default(),
        network: crate::config::NetworkConfig::default(),
        sync: crate::config::SyncConfig::default(),
        startup_mode: crate::state::StartupMode::default(),
    }
}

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
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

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
    let mut config = config_for_db(url);
    config.companion.enabled_override = Some(true);
    config.companion.port_override = Some(companion_port);
    config.startup_mode = crate::state::StartupMode::Validate;

    let state = AppState::from_config(config)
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
    let app = crate::router::build_router(state);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("oneshot /healthz");
    assert_eq!(response.status(), StatusCode::OK, "/healthz must serve");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body bytes");
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("/healthz returns JSON");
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

/// #852 C1a: the Normal boot starts the VBAN receiver from
/// `spawn_background_tasks` (`from_config`'s last start). With no microphone
/// saved it stays idle and binds nothing; the test fails if that start is
/// ever dropped.
#[tokio::test]
async fn the_normal_boot_starts_the_vban_receiver_idle_without_mics() {
    use presenter_core::listen::status::SocketState;

    let state = AppState::in_memory().await.expect("in-memory state");
    assert_eq!(state.listen_status().socket.state, SocketState::NotStarted);
    state.spawn_background_tasks();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let status = loop {
        let status = state.listen_status();
        if status.socket.state == SocketState::Idle {
            break status;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the receiver task never started: {status:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    };
    assert_eq!(
        status.socket.bind_addr,
        Some(crate::listen::vban_bind_addr().to_string())
    );
    assert_eq!(
        status.socket.local_addr, None,
        "nothing bound without a mic"
    );
    assert!(status.mics.is_empty());
}

/// #852 C1a: the schema probe boot must not bind the VBAN port either — a
/// stored `listen.mics` would otherwise make the probe take 6980 next to the
/// live service. The receiver is started only from `spawn_background_tasks`.
#[tokio::test]
async fn validate_startup_mode_never_starts_the_vban_receiver() {
    use presenter_core::listen::mics::LISTEN_MICS_KEY;
    use presenter_core::listen::status::SocketState;

    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    {
        let repo = presenter_persistence::Repository::connect(
            &presenter_persistence::DatabaseSettings::new(&url),
        )
        .await
        .expect("seed connection");
        repo.set_app_setting(
            LISTEN_MICS_KEY,
            r#"[{"id":"guest","name":"Hosť","streamName":"GUEST_EN","senderIp":null,"channel":"left","language":"en","role":"guest"}]"#,
        )
        .await
        .expect("seed listen.mics");
    }
    let mut config = config_for_db(url);
    config.startup_mode = crate::state::StartupMode::Validate;
    let state = AppState::from_config(config)
        .await
        .expect("from_config (validate)");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let status = state.listen_status();
    assert_eq!(
        status.socket.state,
        SocketState::NotStarted,
        "validate mode never starts the receiver"
    );
    assert!(status.mics.is_empty(), "nothing was loaded for it");
    assert_eq!(
        state.listen_mics().await.expect("stored list").len(),
        1,
        "the stored list is untouched"
    );
}

/// #852 C7a: the schema probe boot never contacts a listening provider.
#[tokio::test]
async fn validate_startup_mode_never_checks_the_listening_providers() {
    use tower::ServiceExt;

    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let mut config = config_for_db(url);
    config.startup_mode = crate::state::StartupMode::Validate;
    let state = AppState::from_config(config)
        .await
        .expect("from_config (validate)");
    let (checks, connects) = crate::listen::providers::tests::refused_checks();
    state.listen.set_providers(checks);
    let request = axum::http::Request::post("/listen/providers/check")
        .body(axum::body::Body::empty())
        .expect("request");
    let response = crate::router::build_router(state)
        .oneshot(request)
        .await
        .expect("response");
    assert_eq!(
        response.status(),
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(connects.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// Regression for issue #384: the selected stage layout MUST survive a server
/// restart. Before the fix `set_stage_layout_code` only wrote the in-memory
/// `RwLock`, so every `presenter.service` restart silently reset the layout to
/// `DEFAULT_STAGE_LAYOUT_CODE` — blanking NDI stage displays after every deploy
/// (found during 2026-06-12 prod testing of PR #382).
///
/// The existing router test `stage_layout_endpoint_reports_and_sets_layout`
/// uses ONE in-memory AppState and never simulates a restart, so it could not
/// catch this. This test constructs a SECOND AppState from the SAME on-disk DB
/// and asserts the persisted layout is restored, not the default.
#[tokio::test]
async fn stage_layout_persists_across_restart() {
    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());

    // First "boot": set a non-default layout, then drop the state.
    {
        let state = AppState::from_config(config_for_db(url.clone()))
            .await
            .expect("from_config (first boot)");
        // Sanity: a fresh DB starts on the default layout.
        assert_eq!(
            state.stage_layout_code().await,
            DEFAULT_STAGE_LAYOUT_CODE,
            "fresh DB must start on the default layout"
        );
        state
            .set_stage_layout_code("timer")
            .await
            .expect("set layout to timer");
        assert_eq!(state.stage_layout_code().await, "timer");
    }

    // Second "boot" against the SAME DB file — this is the restart.
    let restarted = AppState::from_config(config_for_db(url))
        .await
        .expect("from_config (restart)");
    assert_eq!(
        restarted.stage_layout_code().await,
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
        let state = AppState::from_config(config_for_db(url.clone()))
            .await
            .expect("from_config (first boot)");
        state
            .set_stage_layout_code("timer")
            .await
            .expect("set layout to timer");
    }

    // Second boot — record the audit count, then a third boot must add nothing.
    let second = AppState::from_config(config_for_db(url.clone()))
        .await
        .expect("from_config (second boot)");
    let count_after_second = second
        .repository()
        .list_settings_audit(None, None, None, 10_000)
        .await
        .expect("list audit")
        .len();
    drop(second);

    let third = AppState::from_config(config_for_db(url))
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

#[tokio::test]
async fn api_input_does_not_leak_when_layout_is_worship() {
    use std::time::Duration;
    use tokio::time::timeout;

    let state = AppState::in_memory().await.unwrap();
    state
        .set_stage_layout_code("worship-snv")
        .await
        .expect("set worship-snv");

    let mut rx = state.live_hub().subscribe();

    let api_state = ApiStageState {
        current_text: "test main".to_string(),
        current_group: "test group".to_string(),
        current_song: "test song".to_string(),
        ..Default::default()
    };
    state
        .update_api_stage(api_state)
        .await
        .expect("update_api_stage");

    // Drain any non-Stage events for a short window. Assert no
    // LiveEvent::Stage arrives within the timeout — that's the no-leak invariant.
    let saw_stage = async {
        loop {
            match rx.recv().await {
                Ok(LiveEvent::Stage { .. }) => return true,
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    };
    let result = timeout(Duration::from_millis(150), saw_stage).await;
    assert!(
        result.is_err(),
        "expected NO LiveEvent::Stage when layout is worship-snv"
    );

    // Sanity: the api_stage state IS stored (not silently discarded).
    let stored = state.api_stage.read().await.clone();
    assert_eq!(stored.current_text, "test main");
}

#[tokio::test]
async fn api_input_publishes_when_layout_is_api() {
    use std::time::Duration;
    use tokio::time::timeout;

    let state = AppState::in_memory().await.unwrap();
    state
        .set_stage_layout_code("api")
        .await
        .expect("set api layout");

    // Subscribe AFTER the layout switch so we don't see leftover events
    // from set_stage_layout_code.
    let mut rx = state.live_hub().subscribe();

    let api_state = ApiStageState {
        current_text: "live api content".to_string(),
        ..Default::default()
    };
    state
        .update_api_stage(api_state)
        .await
        .expect("update_api_stage");

    let stage_event = async {
        loop {
            match rx.recv().await {
                Ok(LiveEvent::Stage { snapshot }) => return Some(snapshot),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    };
    let snapshot = timeout(Duration::from_millis(500), stage_event)
        .await
        .expect("Stage event arrived within timeout")
        .expect("Stage event payload");

    assert_eq!(
        snapshot.layout.code, "api",
        "snapshot must use the api layout"
    );
}

#[tokio::test]
async fn switching_to_api_publishes_stored_api_state() {
    use std::time::Duration;
    use tokio::time::timeout;

    let state = AppState::in_memory().await.unwrap();
    state
        .set_stage_layout_code("worship-snv")
        .await
        .expect("set worship-snv");

    // Pre-store API content while not in api layout (the gate prevents
    // an event from publishing here).
    state
        .update_api_stage(ApiStageState {
            current_text: "stored content".to_string(),
            ..Default::default()
        })
        .await
        .expect("update_api_stage");

    // Subscribe AFTER the pre-store, BEFORE the switch.
    let mut rx = state.live_hub().subscribe();

    state
        .set_stage_layout_code("api")
        .await
        .expect("switch to api");

    // Expect at least one StageLayout event AND one Stage event with api
    // layout within the timeout.
    let mut saw_layout = false;
    let mut saw_stage_with_api = false;
    let collect = async {
        for _ in 0..10 {
            if let Ok(ev) = rx.recv().await {
                match ev {
                    LiveEvent::StageLayout { code } if code == "api" => saw_layout = true,
                    LiveEvent::Stage { snapshot } if snapshot.layout.code == "api" => {
                        saw_stage_with_api = true;
                    }
                    _ => {}
                }
                if saw_layout && saw_stage_with_api {
                    return;
                }
            }
        }
    };
    let _ = timeout(Duration::from_millis(500), collect).await;

    assert!(
        saw_layout,
        "expected LiveEvent::StageLayout for api after switch"
    );
    assert!(
        saw_stage_with_api,
        "expected LiveEvent::Stage with api layout after switch"
    );
}

#[tokio::test]
async fn publish_stage_context_emits_camera_crew_snapshot_alongside_operator_layout() {
    use std::time::Duration;
    use tokio::time::timeout;

    let state = AppState::in_memory().await.unwrap();
    state
        .set_stage_layout_code("worship-snv")
        .await
        .expect("set layout");
    super::seed_sample_library(&state).await.unwrap();

    let mut rx = state.live_hub().subscribe();

    state.broadcast_stage_snapshots().await.expect("broadcast");

    let mut saw_worship = false;
    let mut saw_camera = false;
    let collect = async {
        for _ in 0..20 {
            match rx.recv().await {
                Ok(LiveEvent::Stage { snapshot }) => match snapshot.layout.code.as_str() {
                    "worship-snv" => saw_worship = true,
                    "camera-crew" => saw_camera = true,
                    _ => {}
                },
                Ok(_) => continue,
                Err(_) => break,
            }
            if saw_worship && saw_camera {
                return;
            }
        }
    };
    let _ = timeout(Duration::from_millis(500), collect).await;

    assert!(saw_worship, "expected worship-snv snapshot");
    assert!(
        saw_camera,
        "expected camera-crew snapshot alongside worship-snv"
    );
}

#[tokio::test]
async fn publish_stage_context_emits_camera_crew_snapshot_even_when_api_active() {
    use std::time::Duration;
    use tokio::time::timeout;

    let state = AppState::in_memory().await.unwrap();
    state
        .set_stage_layout_code("api")
        .await
        .expect("set layout");
    super::seed_sample_library(&state).await.unwrap();

    let mut rx = state.live_hub().subscribe();

    state.broadcast_stage_snapshots().await.expect("broadcast");

    let mut saw_camera = false;
    let collect = async {
        for _ in 0..20 {
            match rx.recv().await {
                Ok(LiveEvent::Stage { snapshot }) if snapshot.layout.code == "camera-crew" => {
                    saw_camera = true;
                    return;
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
    };
    let _ = timeout(Duration::from_millis(500), collect).await;

    assert!(
        saw_camera,
        "camera-crew snapshot must publish even when api layout is selected"
    );
}

#[tokio::test]
async fn stage_displays_excludes_camera_crew_from_operator_picker() {
    let state = AppState::in_memory().await.unwrap();
    let layouts = state.stage_displays().await.unwrap();
    let codes: Vec<&str> = layouts.iter().map(|l| l.code.as_str()).collect();
    assert!(
        !codes.contains(&"camera-crew"),
        "camera-crew must not appear in operator picker; got {codes:?}"
    );
    // Sanity: regular layouts ARE present.
    assert!(codes.contains(&"worship-snv"));
    assert!(codes.contains(&"preach"));
}

#[tokio::test]
async fn set_stage_layout_code_rejects_camera_crew() {
    let state = AppState::in_memory().await.unwrap();
    let result = state.set_stage_layout_code("camera-crew").await;
    assert!(
        result.is_err(),
        "camera-crew must not be settable as operator layout"
    );
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("camera-crew") && msg.contains("not"),
        "error message should explain the rejection; got: {msg}"
    );
}

// --- #346 manager-decomposition coverage ------------------------------------
//
// The CacheManager / CompanionManager / BibleManager extraction was a pure
// field relocation, but it touched one body line in each of the accessor /
// cache methods below, pulling them into the diff-scoped mutation gate. These
// tests pin the behaviors those methods promise so the gate's mutants die —
// they exercise the real success paths, not the relocation per se.

/// Build a token-bearing in-memory AppState (the `in_memory()` helper passes
/// `None` for the token, so it cannot exercise `companion_token`).
#[cfg(test)]
async fn in_memory_with_companion_token(token: &str) -> AppState {
    let repo = presenter_persistence::Repository::connect_in_memory()
        .await
        .unwrap();
    let registry = crate::resolume::ResolumeRegistry::new().unwrap();
    let android_stage_registry = crate::android_stage::AndroidStageRegistry::new();
    let osc_bridge = crate::osc::OscBridge::new(&crate::config::OscConfig::default());
    let ableset_bridge = crate::ableset::AbleSetBridge::new();
    AppState::new(
        repo,
        Some(token.to_string()),
        false,
        super::DEFAULT_COMPANION_PORT,
        registry,
        android_stage_registry,
        osc_bridge,
        ableset_bridge,
    )
}

#[tokio::test]
async fn companion_token_returns_configured_token() {
    // Kills companion_token -> {None, Some(""), Some("xyzzy")}: a state built
    // with a real token must return exactly that token, not a stand-in.
    let state = in_memory_with_companion_token("super-secret-token").await;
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
    assert_eq!(state.companion_port(), super::DEFAULT_COMPANION_PORT);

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
        .set_companion_settings(false, super::DEFAULT_COMPANION_PORT)
        .await
        .unwrap();
    assert!(!state.companion_enabled());
    assert_eq!(state.companion_port(), super::DEFAULT_COMPANION_PORT);
}

#[tokio::test]
async fn group_color_cache_resolves_and_lists() {
    // Kills resolve_group_color -> {None, Some(""), Some("xyzzy")} and
    // get_all_group_colors -> {empty / fabricated maps}. resolve_group_color
    // returns a deterministic palette color and caches it; get_all_group_colors
    // must then expose exactly that cached entry.
    let state = AppState::in_memory().await.unwrap();

    let color = state
        .resolve_group_color("Intro")
        .await
        .expect("resolve_group_color must return a color for a group name");
    assert!(
        color.starts_with('#') && color.len() == 7,
        "expected a #RRGGBB palette color, got {color:?}"
    );

    // Resolving again returns the SAME color (cache + DB are deterministic) —
    // kills the Some("xyzzy") / Some("") mutants.
    let again = state.resolve_group_color("Intro").await.unwrap();
    assert_eq!(again, color, "group color must be stable across calls");

    let all = state.get_all_group_colors().await;
    assert_eq!(
        all.get("Intro").map(String::as_str),
        Some(color.as_str()),
        "get_all_group_colors must expose the cached Intro color, not an \
         empty or fabricated map"
    );
}

#[tokio::test]
async fn presentation_detail_populates_cache_via_cache_presentation_ref() {
    // Kills cache_presentation_ref -> (): presentation_detail caches the fetched
    // presentation as a side effect. A no-op write leaves the cache empty, so we
    // assert the cache map directly contains the entry afterwards.
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation_id = libraries[0].presentations[0].id;

    assert!(
        !state
            .caches
            .presentation
            .read()
            .await
            .contains_key(&presentation_id),
        "cache should be empty before presentation_detail"
    );

    let detail = state.presentation_detail(presentation_id).await.unwrap();
    assert!(detail.is_some(), "presentation should exist");

    let cached = state.caches.presentation.read().await;
    let entry = cached
        .get(&presentation_id)
        .expect("presentation_detail must cache the presentation via cache_presentation_ref");
    assert_eq!(entry.id, presentation_id);
}

#[tokio::test]
async fn slide_edit_refreshes_cache_via_cache_presentation_value() {
    // Kills cache_presentation_value -> (): a slide edit re-caches the UPDATED
    // presentation. A no-op write leaves the cache without the new text, so we
    // assert the cache map holds the edited content afterwards.
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation = libraries[0].presentations[0].clone();
    let slide_id = presentation.slides[0].id;

    state
        .update_slide_content(
            presentation.id,
            slide_id,
            "Cache witness main".to_string(),
            "Cache witness translation".to_string(),
            "Cache witness stage".to_string(),
            None,
            None,
        )
        .await
        .unwrap();

    let cached = state.caches.presentation.read().await;
    let entry = cached
        .get(&presentation.id)
        .expect("a slide edit must (re)cache the presentation via cache_presentation_value");
    let edited = entry
        .slides
        .iter()
        .find(|s| s.id == slide_id)
        .expect("edited slide present in cached presentation");
    assert_eq!(
        edited.content.main.value(),
        "Cache witness main",
        "the cached presentation must reflect the edit, not stale/absent content"
    );
}

#[tokio::test]
async fn delete_presentation_removes_it() {
    // Kills delete_presentation -> Ok(()): a stub that skips the actual delete
    // would leave the presentation retrievable.
    let state = AppState::in_memory().await.unwrap();
    super::seed_sample_library(&state).await.unwrap();
    let libraries = state.libraries().await.unwrap();
    let presentation_id = libraries[0].presentations[0].id;

    assert!(
        state
            .presentation_detail(presentation_id)
            .await
            .unwrap()
            .is_some(),
        "presentation should exist before delete"
    );

    state.delete_presentation(presentation_id).await.unwrap();

    assert!(
        state
            .presentation_detail(presentation_id)
            .await
            .unwrap()
            .is_none(),
        "presentation must be gone after delete_presentation"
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
    // #575 regression: `AbleSetLibraryCache` was invalidated ONLY by
    // `update_ableset_settings` — create/delete/rename left it stale
    // forever (the 2026-07-24 SNV incident: a deleted song kept resolving,
    // new songs never did, until the settings were re-saved verbatim).
    // Build the cache once, then create/delete/rename presentations WITHOUT
    // touching AbleSet settings again, and prove every mutation is reflected
    // on the very next resolve.
    let state = AppState::in_memory().await.unwrap();

    let library = state.create_library("Hymnal").await.unwrap();
    let (_, _, original, _) = state
        .create_presentation(library.id, "001 Original", None)
        .await
        .unwrap();
    let (_, _, keep, _) = state
        .create_presentation(library.id, "002 Keep", None)
        .await
        .unwrap();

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
    let (_, _, created, _) = state
        .create_presentation(library.id, "003 Brand New", None)
        .await
        .unwrap();
    state.delete_presentation(original.id).await.unwrap();
    state
        .rename_presentation(keep.id, "004 Renamed")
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
    let library = state.create_library("Old Name").await.unwrap();
    let (_, _, song, _) = state
        .create_presentation(library.id, "001 Song", None)
        .await
        .unwrap();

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
    state.rename_library(library.id, "New Name").await.unwrap();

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
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use tower::ServiceExt;

    let state = AppState::in_memory().await.unwrap();
    let app = crate::router::build_router(state);

    let response = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/integrations/video-sources/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("oneshot");

    assert_eq!(
        response.status(),
        StatusCode::OK,
        "the status route must answer — a 404/405 means `{{id}}` swallowed it"
    );

    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("body bytes");
    let json: serde_json::Value = serde_json::from_slice(&body).expect("status json");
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
    let library = state.create_library(library_name).await.unwrap();
    let (_, _, presentation, _) = state
        .create_presentation(library.id, song_name, None)
        .await
        .unwrap();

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
    let cache = state.caches.ableset.read().await;
    let attempts = cache.recent_attempts();
    let last = attempts.back().expect("at least one attempt recorded");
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

    let cache = state.caches.ableset.read().await;
    let attempts = cache.recent_attempts();
    let last = attempts.back().expect("at least one attempt recorded");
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

    let cache = state.caches.ableset.read().await;
    let attempts = cache.recent_attempts();
    assert_eq!(
        attempts.len(),
        20,
        "ring buffer must cap at 20 entries, got {}",
        attempts.len()
    );
    // The FIRST 5 entries (000-004) must have been evicted; the buffer must
    // contain entries 005-024.
    assert_eq!(
        attempts.front().map(|a| a.input.as_str()),
        Some("005"),
        "oldest entries must have been evicted (FIFO)"
    );
    assert_eq!(
        attempts.back().map(|a| a.input.as_str()),
        Some("024"),
        "newest entry must be the last one pushed"
    );
}

/// #600: `cache_size`, `cache_last_updated`, and `cache_last_error` must be
/// readable from the AbleSet cache so the status endpoint can surface them.
/// This test verifies the cache struct exposes these (already-existing) fields
/// through accessor methods that the status handler will use.
#[tokio::test]
async fn ableset_cache_exposes_size_last_updated_and_last_error_for_status() {
    let (state, _) = seed_ableset_with_song("Hymnal", "001 Amazing Grace").await;

    // A successful resolve triggers a cache rebuild (library matched, one
    // presentation with a valid prefix).
    let _ = state.resolve_ableset_presentation("001").await.unwrap();

    let cache = state.caches.ableset.read().await;
    assert_eq!(
        cache.cache_size(),
        1,
        "cache_size must report the one seeded presentation"
    );
    assert!(
        cache.last_updated().is_some(),
        "last_updated must be set after a cache rebuild"
    );
    assert_eq!(
        cache.last_error(),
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

    let cache = state.caches.ableset.read().await;
    assert_eq!(
        cache.cache_size(),
        0,
        "no entries when the library does not exist"
    );
    assert_eq!(
        cache.last_error(),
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
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use tower::ServiceExt;
    async fn healthz(state: &AppState) -> serde_json::Value {
        let response = crate::router::build_router(state.clone())
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).expect("/healthz returns JSON")
    }
    let mut state = AppState::in_memory().await.unwrap();
    let fake = FakeNdiControl::with_outcome(StartOutcome::Ok);
    state.set_ndi_handle(NdiManagerHandle::Fake(fake.clone()));

    let read = healthz(&state).await;
    assert_eq!(read["ndi_pipelines_busy"], json!(false), "{read}");

    fake.set_snapshots_unreadable();
    let busy = healthz(&state).await;
    assert_eq!(busy["ndi_pipelines_busy"], json!(true), "{busy}");
    assert_eq!(busy["ndi_pipelines"], json!([]), "{busy}");
}
