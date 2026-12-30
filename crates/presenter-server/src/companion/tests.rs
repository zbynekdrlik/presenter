use super::variables::{write_timer_variables, CompanionVariableState, VariableBuilder};
use super::*;
use crate::live::LiveEvent;
use chrono::{TimeZone, Utc};
use presenter_api::stage::{SlideOnStage, Texts};
use presenter_api::stream::nameplates::PlateText;
use presenter_api::stream::outputs::NewOutput;
use presenter_api::stream::scenes::NewScene;
use presenter_core::{bible::BibleIngestionBatch, BiblePassage, BibleTranslation, SceneKind};
use presenter_graphics::Plate;
use serde_json::json;
use tokio::time::{timeout, Duration};

#[test]
fn token_validation_respects_expected_secret() {
    assert!(validate_token(None, None).is_ok());
    assert!(validate_token(None, Some("abc")).is_ok());
    assert!(validate_token(Some("secret"), Some("secret")).is_ok());
    assert!(validate_token(Some("secret"), Some("wrong")).is_err());
    assert!(validate_token(Some("secret"), None).is_err());
}

#[test]
fn stage_variable_serialisation_populates_defaults() {
    let builder = CompanionVariableState::default().to_variables();
    let map: std::collections::HashMap<_, _> = builder
        .into_iter()
        .map(|var| (var.name, var.value))
        .collect();
    assert_eq!(map.get("stage_current_main").unwrap(), "");
    assert_eq!(map.get("timer_countdown_state").unwrap(), "idle");
    assert_eq!(map.get("timer_countdown_remaining_hhmm").unwrap(), "00:00");
    assert_eq!(map.get("timer_preach_elapsed_hhmm").unwrap(), "00:00");
    assert_eq!(map.get("bible_text").unwrap(), "");
}

#[test]
fn timer_variables_reflect_snapshot() {
    let overview = TimersOverview {
        countdown_to_start: presenter_core::timer::CountdownTimerSnapshot {
            state: TimerState::Running,
            target: Utc.with_ymd_and_hms(2025, 9, 27, 18, 0, 0).unwrap(),
            target_local: chrono::Utc
                .with_ymd_and_hms(2025, 9, 27, 18, 0, 0)
                .unwrap()
                .with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string(),
            seconds_remaining: 120,
        },
        preach_timer: presenter_core::timer::PreachTimerSnapshot {
            state: TimerState::Paused,
            seconds_elapsed: 30,
            limit_seconds: None,
        },
    };
    let mut builder = VariableBuilder::default();
    write_timer_variables(&mut builder, Some(&overview));
    let variables = builder.finish();
    let map: std::collections::HashMap<_, _> = variables
        .into_iter()
        .map(|var| (var.name, var.value))
        .collect();
    assert_eq!(map.get("timer_countdown_state").unwrap(), "running");
    assert_eq!(map.get("timer_preach_state").unwrap(), "paused");
    assert_eq!(map.get("timer_countdown_remaining_seconds").unwrap(), "120");
    assert_eq!(map.get("timer_countdown_remaining_hhmm").unwrap(), "00:02");
    assert_eq!(map.get("timer_preach_elapsed_hhmm").unwrap(), "00:00");
}

impl CompanionVariableState {
    /// What the buttons show of the screens now.
    fn of(state: &AppState) -> Self {
        let mut variables = Self::default();
        variables.apply_shown(&state.program().shown());
        variables
    }
}

fn shown(variables: &CompanionVariableState, name: &str) -> String {
    let mut values = variables.to_variables().into_iter();
    values.find(|value| value.name == name).unwrap().value
}

/// A song of `library` with one slide, which is on.
async fn a_song_on(state: &AppState, library: &str, name: &str) {
    let songbook = state.songbook();
    let library = songbook.libraries.add(library).await.unwrap().id;
    let song = songbook.songs.add(library, name, None).await.unwrap();
    let song = song.presentation;
    let slide = SlideOnStage {
        presentation_id: song.id,
        current_slide_id: song.slides[0].id,
        playlist_id: None,
        entry_index: None,
    };
    state.program().choose(slide).await.unwrap();
}

#[tokio::test]
async fn the_song_is_on_the_buttons_also_while_the_displays_show_the_clock() {
    let state = AppState::in_memory().await.unwrap();
    state.program().choose_layout("timer").await.unwrap();
    for (song, library) in [
        ("Alpha Song", "Alpha Library"),
        ("Beta Hymn", "Beta Library"),
    ] {
        a_song_on(&state, library, song).await;
        let buttons = CompanionVariableState::of(&state);
        assert_eq!(shown(&buttons, "song_name"), song);
        assert_eq!(shown(&buttons, "band_name"), library);
    }
}

#[tokio::test]
async fn stage_set_command_updates_state_and_emits_event() {
    let state = AppState::in_memory().await.unwrap();
    crate::state::seed_sample_library(&state).await.unwrap();
    let libraries = state.songbook().libraries.read_all().await.unwrap();
    let presentation = &libraries[0].presentations[0];
    let current = &presentation.slides[0];
    let presentation_id = presentation.id.to_string();
    let current_id = current.id.to_string();
    let next = presentation.slides.get(1).map(|slide| slide.id.to_string());

    let payload = json!({
        "presentationId": presentation_id,
        "currentSlideId": current_id,
        "nextSlideId": next.clone(),
    });

    let response = handle_command(&state, "stage.set", payload).await;

    match response {
        OutgoingMessage::Ack { ref command } => assert_eq!(command, "stage.set"),
        other => panic!("unexpected response: {other:?}"),
    }
    let buttons = CompanionVariableState::of(&state);
    assert_eq!(shown(&buttons, "stage_current_slide_id"), current_id);
}

#[tokio::test]
async fn timer_command_updates_overview_and_broadcasts() {
    let state = AppState::in_memory().await.unwrap();
    let target = (Utc::now() + chrono::Duration::minutes(30)).to_rfc3339();
    let payload = json!({ "target": target });
    let response = handle_command(&state, "timer.set_countdown_target", payload).await;

    match response {
        OutgoingMessage::Ack { ref command } => {
            assert_eq!(command, "timer.set_countdown_target")
        }
        other => panic!("unexpected response: {other:?}"),
    }
    let buttons = CompanionVariableState::of(&state);
    assert_eq!(shown(&buttons, "timer_countdown_target"), target);
}

#[tokio::test]
async fn bible_trigger_and_clear_flow_updates_variables() {
    let state = AppState::in_memory().await.unwrap();

    let translation = BibleTranslation::new("KJV", "King James Version", "en");
    let reference = BibleReference::new("John", 3, 16, 16).unwrap();
    let passage = BiblePassage::new(
        reference.clone(),
        translation.clone(),
        "For God so loved the world".into(),
    );
    let batch = BibleIngestionBatch::new(translation.clone(), vec![passage]).unwrap();

    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();

    let trigger_payload = json!({
        "translation": "KJV",
        "book": "John",
        "chapter": 3,
        "verseStart": 16,
    });

    let trigger_response = handle_command(&state, "bible.trigger", trigger_payload).await;
    assert!(matches!(
        trigger_response,
        OutgoingMessage::Ack { ref command } if command == "bible.trigger"
    ));
    let buttons = CompanionVariableState::of(&state);
    assert_eq!(shown(&buttons, "bible_reference"), "John 3:16 (KJV)");
    assert_eq!(
        shown(&buttons, "bible_text"),
        "16. For God so loved the world"
    );
    assert_eq!(shown(&buttons, "bible_translation_code"), "KJV");
    assert_ne!(shown(&buttons, "bible_triggered_at"), "");

    let clear_response = handle_command(&state, "bible.clear", Value::Null).await;
    assert!(matches!(
        clear_response,
        OutgoingMessage::Ack { ref command } if command == "bible.clear"
    ));
    let buttons = CompanionVariableState::of(&state);
    for name in ["reference", "text", "translation_code", "triggered_at"] {
        assert_eq!(shown(&buttons, &format!("bible_{name}")), "", "{name}");
    }
}

#[test]
fn parse_command_accepts_all_documented_commands() {
    let target = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let cases: Vec<(&str, Value)> = vec![
        ("timer.start_countdown", json!({})),
        ("timer.pause_countdown", json!({})),
        ("timer.reset_countdown", json!({})),
        ("timer.set_countdown_target", json!({ "target": target })),
        ("timer.start_preach", json!({})),
        ("timer.pause_preach", json!({})),
        ("timer.reset_preach", json!({})),
        ("timer.set_preach_limit", json!({ "seconds": 2700 })),
        ("timer.clear_preach_limit", json!({})),
        ("stage.layout", json!({ "code": "timer" })),
        (
            "stage.set",
            json!({
                "presentationId": "00000000-0000-0000-0000-000000000001",
                "currentSlideId": "00000000-0000-0000-0000-000000000002",
            }),
        ),
        (
            "bible.trigger",
            json!({
                "translation": "KJV",
                "book": "John",
                "chapter": 3,
                "verseStart": 16,
            }),
        ),
        ("bible.clear", json!({})),
        ("broadcast.set_live", json!({ "enabled": true })),
    ];

    for (command, payload) in &cases {
        let result = parse_command(command, payload.clone());
        assert!(
            result.is_ok(),
            "parse_command({command}) should succeed but got: {:?}",
            result.err()
        );
    }

    let unknown = parse_command("nonexistent.command", json!({}));
    assert!(unknown.is_err(), "unknown command should return error");
}

// ---- Stream-graphics companion commands + variables (#711) ----------------

/// An output with the base scene "Chvaly" and the overlay "Verse": their ids.
pub(super) async fn seed_stream(state: &AppState, slug: &str) -> (i64, i64) {
    seed_output(state, slug, "Test").await;
    let base = seed_scene(state, slug, "Chvaly", SceneKind::Base).await;
    let overlay = seed_scene(state, slug, "Verse", SceneKind::Overlay).await;
    (base, overlay)
}

pub(super) async fn seed_output(state: &AppState, slug: &str, name: &str) {
    let (slug, name) = (slug.to_string(), name.to_string());
    let output = NewOutput { slug, name };
    state.graphics().outputs.add(output).await.unwrap();
}

pub(super) async fn seed_scene(state: &AppState, slug: &str, name: &str, kind: SceneKind) -> i64 {
    let scene = NewScene {
        name: name.to_string(),
        kind,
        preset_id: None,
    };
    let made = state.graphics().scenes.add(slug, scene).await;
    made.unwrap().id
}

/// The name of a guest of the output.
pub(super) async fn seed_plate(state: &AppState, slug: &str, name: &str, role: &str) -> i64 {
    let plate = PlateText {
        primary_text: name.to_string(),
        secondary_text: role.to_string(),
    };
    let made = state.graphics().nameplates.add(slug, plate).await;
    made.unwrap().id
}

pub(super) async fn expect_ack(state: &AppState, command: &str, payload: Value) {
    let response = handle_command(state, command, payload).await;
    match response {
        OutgoingMessage::Ack { command: acked } => {
            assert_eq!(acked, command, "ack command mismatch")
        }
        other => panic!("expected ack for {command}, got {other:?}"),
    }
}

pub(super) async fn expect_error(state: &AppState, command: &str, payload: Value) -> String {
    let response = handle_command(state, command, payload).await;
    match response {
        OutgoingMessage::Error { message } => message,
        other => panic!("expected error reply for {command}, got {other:?}"),
    }
}

#[tokio::test]
async fn stream_scene_set_activates_base_and_emits_event() {
    let state = AppState::in_memory().await.unwrap();
    let (base, _overlay) = seed_stream(&state, "t711-set").await;
    let mut rx = state.live_hub().subscribe();

    expect_ack(
        &state,
        "stream_scene_set",
        json!({ "scene": "Chvaly", "output": "t711-set" }),
    )
    .await;

    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-set")
            .await
            .unwrap()
            .active_scene_id,
        Some(base)
    );

    let mut saw = false;
    for _ in 0..5 {
        let event = timeout(Duration::from_millis(250), rx.recv())
            .await
            .expect("event")
            .unwrap();
        if matches!(event, LiveEvent::StreamState { ref output, .. } if output == "t711-set") {
            saw = true;
            break;
        }
    }
    assert!(saw, "expected StreamState live event");
}

#[tokio::test]
async fn stream_scene_set_matches_name_case_insensitively() {
    let state = AppState::in_memory().await.unwrap();
    let (base, _overlay) = seed_stream(&state, "t711-ci").await;

    // Stored name is "Chvaly"; the command sends "chvaly".
    expect_ack(
        &state,
        "stream_scene_set",
        json!({ "scene": "chvaly", "output": "t711-ci" }),
    )
    .await;

    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-ci")
            .await
            .unwrap()
            .active_scene_id,
        Some(base)
    );
}

#[tokio::test]
async fn stream_scene_set_unknown_scene_errors_without_state_change() {
    let state = AppState::in_memory().await.unwrap();
    seed_stream(&state, "t711-unknown-scene").await;

    let message = expect_error(
        &state,
        "stream_scene_set",
        json!({ "scene": "Nope", "output": "t711-unknown-scene" }),
    )
    .await;
    assert!(message.contains("unknown stream scene"), "got: {message}");

    // No base was activated.
    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-unknown-scene")
            .await
            .unwrap()
            .active_scene_id,
        None
    );
}

#[tokio::test]
async fn stream_scene_set_unknown_output_errors() {
    let state = AppState::in_memory().await.unwrap();
    let message = expect_error(
        &state,
        "stream_scene_set",
        json!({ "scene": "Chvaly", "output": "t711-nonexistent-output" }),
    )
    .await;
    assert!(message.contains("unknown stream output"), "got: {message}");
}

#[tokio::test]
async fn stream_scene_set_on_overlay_name_is_refused() {
    let state = AppState::in_memory().await.unwrap();
    seed_stream(&state, "t711-wrongkind").await;

    // "Verse" is an OVERLAY — activating it as the base must be refused (typed
    // RepositoryError::Invalid → error reply), never a panic.
    let message = expect_error(
        &state,
        "stream_scene_set",
        json!({ "scene": "Verse", "output": "t711-wrongkind" }),
    )
    .await;
    assert!(
        message.contains("Toto nie je základná scéna"),
        "got: {message}"
    );
    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-wrongkind")
            .await
            .unwrap()
            .active_scene_id,
        None
    );
}

#[tokio::test]
async fn stream_overlay_on_then_off() {
    let state = AppState::in_memory().await.unwrap();
    let (_base, overlay) = seed_stream(&state, "t711-overlay").await;

    expect_ack(
        &state,
        "stream_overlay_on",
        json!({ "scene": "Verse", "output": "t711-overlay" }),
    )
    .await;
    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-overlay")
            .await
            .unwrap()
            .active_overlay_ids,
        vec![overlay]
    );

    expect_ack(
        &state,
        "stream_overlay_off",
        json!({ "scene": "Verse", "output": "t711-overlay" }),
    )
    .await;
    assert!(state
        .graphics()
        .on_air
        .now("t711-overlay")
        .await
        .unwrap()
        .active_overlay_ids
        .is_empty());
}

#[tokio::test]
async fn stream_overlay_toggle_flips_twice_to_original() {
    let state = AppState::in_memory().await.unwrap();
    let (_base, overlay) = seed_stream(&state, "t711-toggle").await;

    // First toggle turns it on.
    expect_ack(
        &state,
        "stream_overlay_toggle",
        json!({ "scene": "Verse", "output": "t711-toggle" }),
    )
    .await;
    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-toggle")
            .await
            .unwrap()
            .active_overlay_ids,
        vec![overlay]
    );

    // Second toggle turns it back off (original state).
    expect_ack(
        &state,
        "stream_overlay_toggle",
        json!({ "scene": "Verse", "output": "t711-toggle" }),
    )
    .await;
    assert!(state
        .graphics()
        .on_air
        .now("t711-toggle")
        .await
        .unwrap()
        .active_overlay_ids
        .is_empty());
}

#[tokio::test]
async fn stream_scene_clear_and_clear_reset_state() {
    let state = AppState::in_memory().await.unwrap();
    let (base, overlay) = seed_stream(&state, "t711-clear").await;

    // Activate base + overlay first.
    expect_ack(
        &state,
        "stream_scene_set",
        json!({ "scene": "Chvaly", "output": "t711-clear" }),
    )
    .await;
    expect_ack(
        &state,
        "stream_overlay_on",
        json!({ "scene": "Verse", "output": "t711-clear" }),
    )
    .await;

    // stream_scene_clear drops only the base.
    expect_ack(
        &state,
        "stream_scene_clear",
        json!({ "output": "t711-clear" }),
    )
    .await;
    let after_scene_clear = state.graphics().on_air.now("t711-clear").await.unwrap();
    assert_eq!(after_scene_clear.active_scene_id, None);
    assert_eq!(after_scene_clear.active_overlay_ids, vec![overlay]);

    // Re-set the base, then stream_clear drops base + all overlays.
    expect_ack(
        &state,
        "stream_scene_set",
        json!({ "scene": "Chvaly", "output": "t711-clear" }),
    )
    .await;
    assert_eq!(
        state
            .graphics()
            .on_air
            .now("t711-clear")
            .await
            .unwrap()
            .active_scene_id,
        Some(base)
    );
    expect_ack(&state, "stream_clear", json!({ "output": "t711-clear" })).await;
    let after_clear = state.graphics().on_air.now("t711-clear").await.unwrap();
    assert_eq!(after_clear.active_scene_id, None);
    assert!(after_clear.active_overlay_ids.is_empty());
}

#[test]
fn stream_command_defaults_output_to_stream_and_trims() {
    use super::stream::StreamCommand;

    // Omitting `output` defaults it to "stream"; scene + output are trimmed.
    match parse_command("stream_scene_set", json!({ "scene": "  Chvaly  " })) {
        Ok(CompanionCommand::Stream(StreamCommand::SceneSet { output, scene })) => {
            assert_eq!(output, "stream");
            assert_eq!(scene, "Chvaly");
        }
        _ => panic!("expected a Stream(SceneSet) with defaulted output"),
    }

    // A blank output also falls back to the default.
    match parse_command("stream_clear", json!({ "output": "   " })) {
        Ok(CompanionCommand::Stream(StreamCommand::Clear { output })) => {
            assert_eq!(output, "stream");
        }
        _ => panic!("expected a Stream(Clear) with defaulted output"),
    }
}

#[tokio::test]
async fn resolve_stream_variables_maps_ids_to_names() {
    use super::stream::resolve_stream_variables;
    let state = AppState::in_memory().await.unwrap();
    let (base, overlay) = seed_stream(&state, "t711-vars").await;

    let vars = resolve_stream_variables(&state, "t711-vars", Some(base), &[overlay]).await;
    assert_eq!(vars.scene, "Chvaly");
    assert_eq!(vars.overlays, "Verse");

    // Cleared activation → placeholders.
    let cleared = resolve_stream_variables(&state, "t711-vars", None, &[]).await;
    assert_eq!(cleared.scene, "-");
    assert_eq!(cleared.overlays, "-");
}

#[tokio::test]
async fn apply_stream_state_event_resolves_names_and_ignores_other_events() {
    use super::stream::apply_stream_state_event;
    let state = AppState::in_memory().await.unwrap();
    let (base, overlay) = seed_stream(&state, "t711-event").await;
    let mut variables = CompanionVariableState::default();

    // A StreamState event is resolved id→name and updates the variables (this is
    // the companion live-loop glue that the mod.rs branch routes to).
    let event = LiveEvent::StreamState {
        output: "t711-event".to_string(),
        active_scene_id: Some(base),
        active_overlay_ids: vec![overlay],
        config_revision: 0,
    };
    assert!(apply_stream_state_event(&state, &mut variables, &event).await);
    let map: std::collections::HashMap<_, _> = variables
        .to_variables()
        .into_iter()
        .map(|var| (var.name, var.value))
        .collect();
    assert_eq!(map.get("stream_scene").unwrap(), "Chvaly");
    assert_eq!(map.get("stream_overlays").unwrap(), "Verse");

    // A non-StreamState event is not this glue's concern → no change reported.
    assert!(!apply_stream_state_event(&state, &mut variables, &LiveEvent::BibleCleared).await);
}

#[tokio::test]
async fn initial_state_seeds_stream_variables_from_live_show_state() {
    // #780: after a module (re)connect the stream variables must reflect the
    // LIVE show state at connect — not `-` until the first toggle. This proves
    // the connect-time seed path: read the current show state, resolve ids →
    // names, store it in the initial variable state.
    use super::stream::resolve_current_stream_variables;
    let state = AppState::in_memory().await.unwrap();
    let (base, overlay) = seed_stream(&state, "t780-init").await;

    // Put a base scene + an overlay ON AIR and PERSIST it, as an operator would
    // before the Companion module connects.
    state
        .graphics()
        .on_air
        .show("t780-init", Some(base))
        .await
        .unwrap();
    state
        .graphics()
        .on_air
        .overlay("t780-init", overlay, true)
        .await
        .unwrap();

    // The connect-time seed reads that persisted show state and resolves names.
    // Without the fix, connect never read the show state, so these were "-"/"-".
    let seeded = resolve_current_stream_variables(&state, "t780-init").await;
    assert_eq!(seeded.scene, "Chvaly");
    assert_eq!(seeded.overlays, "Verse");

    // And it lands in the outgoing variables the freshly-connected module reads.
    let mut variables = CompanionVariableState::default();
    variables.apply_stream_state(seeded);
    let map: std::collections::HashMap<_, _> = variables
        .to_variables()
        .into_iter()
        .map(|var| (var.name, var.value))
        .collect();
    assert_eq!(map.get("stream_scene").unwrap(), "Chvaly");
    assert_eq!(map.get("stream_overlays").unwrap(), "Verse");
}

#[test]
fn stream_variables_default_to_placeholders() {
    let map: std::collections::HashMap<_, _> = CompanionVariableState::default()
        .to_variables()
        .into_iter()
        .map(|var| (var.name, var.value))
        .collect();
    assert_eq!(map.get("stream_scene").unwrap(), "-");
    assert_eq!(map.get("stream_overlays").unwrap(), "-");
}

#[test]
fn apply_stream_state_updates_variables_and_dedups() {
    use super::stream::StreamVariables;
    let mut state = CompanionVariableState::default();
    let vars = StreamVariables {
        scene: "Chvaly".to_string(),
        overlays: "Verse, Lower Third".to_string(),
    };
    assert!(state.apply_stream_state(vars.clone()));
    // Idempotent: applying the same values again reports no change.
    assert!(!state.apply_stream_state(vars));

    let map: std::collections::HashMap<_, _> = state
        .to_variables()
        .into_iter()
        .map(|var| (var.name, var.value))
        .collect();
    assert_eq!(map.get("stream_scene").unwrap(), "Chvaly");
    assert_eq!(map.get("stream_overlays").unwrap(), "Verse, Lower Third");
}

#[test]
fn parse_command_accepts_all_stream_commands() {
    let cases: Vec<(&str, Value)> = vec![
        (
            "stream_scene_set",
            json!({ "scene": "Chvaly", "output": "stream" }),
        ),
        ("stream_scene_clear", json!({ "output": "stream" })),
        (
            "stream_overlay_on",
            json!({ "scene": "Verse", "output": "stream" }),
        ),
        (
            "stream_overlay_off",
            json!({ "scene": "Verse", "output": "stream" }),
        ),
        (
            "stream_overlay_toggle",
            json!({ "scene": "Verse", "output": "stream" }),
        ),
        ("stream_clear", json!({ "output": "stream" })),
    ];
    for (command, payload) in &cases {
        let parsed = parse_command(command, payload.clone());
        assert!(
            matches!(parsed, Ok(CompanionCommand::Stream(_))),
            "parse_command({command}) should be a Stream command, got {:?}",
            parsed.err()
        );
    }

    // Missing scene on a scene-required command is a parse error.
    let missing_scene = parse_command("stream_scene_set", json!({ "output": "stream" }));
    assert!(missing_scene.is_err(), "missing scene should error");

    // An unknown stream_* command is still an error (not a silent accept).
    let unknown = parse_command("stream_bogus", json!({}));
    assert!(unknown.is_err(), "unknown stream_* command should error");
}

// ---- Lower-third nameplates (#779) ----------------------------------------

async fn seed_nameplate(state: &AppState, slug: &str) -> i64 {
    seed_output(state, slug, "Test").await;
    seed_plate(state, slug, "Ján Novák", "pastor").await
}

#[test]
fn parse_command_accepts_nameplate_commands() {
    let cases: Vec<(&str, Value)> = vec![
        ("stream_nameplate_show", json!({ "id": 3 })),
        ("stream_nameplate_show", json!({ "name": "Ján" })),
        ("stream_nameplate_song", json!({})),
        ("stream_nameplate_toggle", json!({ "song": true })),
        ("stream_nameplate_toggle", json!({ "id": 5 })),
        ("stream_nameplate_hide", json!({})),
    ];
    for (command, payload) in &cases {
        assert!(
            parse_command(command, payload.clone()).is_ok(),
            "parse_command({command}) should succeed"
        );
    }
}

#[tokio::test]
async fn nameplate_show_command_activates_person() {
    let state = AppState::in_memory().await.unwrap();
    let id = seed_nameplate(&state, "t779-show").await;
    expect_ack(
        &state,
        "stream_nameplate_show",
        json!({ "id": id, "output": "t779-show" }),
    )
    .await;
    let active = state.graphics().nameplates.on_air("t779-show").unwrap();
    assert_eq!(active.primary, "Ján Novák");
    assert_eq!(active.secondary, "pastor");
}

#[tokio::test]
async fn nameplate_show_by_name_matches_case_insensitively() {
    let state = AppState::in_memory().await.unwrap();
    seed_nameplate(&state, "t779-name").await;
    expect_ack(
        &state,
        "stream_nameplate_show",
        json!({ "name": "  ján novák  ", "output": "t779-name" }),
    )
    .await;
    assert!(state.graphics().nameplates.on_air("t779-name").is_some());
}

#[tokio::test]
async fn nameplate_toggle_person_then_hide() {
    let state = AppState::in_memory().await.unwrap();
    let id = seed_nameplate(&state, "t779-toggle").await;
    expect_ack(
        &state,
        "stream_nameplate_toggle",
        json!({ "id": id, "output": "t779-toggle" }),
    )
    .await;
    assert!(state.graphics().nameplates.on_air("t779-toggle").is_some());
    expect_ack(
        &state,
        "stream_nameplate_toggle",
        json!({ "id": id, "output": "t779-toggle" }),
    )
    .await;
    assert!(state.graphics().nameplates.on_air("t779-toggle").is_none());
}

#[tokio::test]
async fn nameplate_hide_command_clears() {
    let state = AppState::in_memory().await.unwrap();
    let id = seed_nameplate(&state, "t779-hide").await;
    state
        .graphics()
        .nameplates
        .show("t779-hide", Plate::Person(id))
        .await
        .unwrap();
    expect_ack(
        &state,
        "stream_nameplate_hide",
        json!({ "output": "t779-hide" }),
    )
    .await;
    assert!(state.graphics().nameplates.on_air("t779-hide").is_none());
}

#[tokio::test]
async fn nameplate_show_missing_id_and_name_errors() {
    let state = AppState::in_memory().await.unwrap();
    seed_nameplate(&state, "t779-noid").await;
    let msg = expect_error(
        &state,
        "stream_nameplate_show",
        json!({ "output": "t779-noid" }),
    )
    .await;
    assert!(msg.contains("id or name"), "unexpected error: {msg}");
}

#[test]
fn nameplate_variables_render_list_song_and_active() {
    use super::nameplates::NameplatePlate;
    use presenter_core::{ActiveNameplate, NameplateSource};

    let mut state = CompanionVariableState::default();
    state.apply_nameplates(vec![
        NameplatePlate {
            id: 3,
            name: "Ján Novák".to_string(),
            role: "pastor".to_string(),
        },
        NameplatePlate {
            id: 7,
            name: "Eva Malá".to_string(),
            role: String::new(),
        },
    ]);
    state.apply_nameplate_active(Some(ActiveNameplate {
        source: NameplateSource::Person,
        nameplate_id: Some(3),
        primary: "Ján Novák".to_string(),
        secondary: "pastor".to_string(),
        seq: 1,
    }));

    let vars: std::collections::HashMap<_, _> = state
        .to_variables()
        .into_iter()
        .map(|v| (v.name, v.value))
        .collect();

    assert_eq!(vars.get("nameplate_3_name").unwrap(), "Ján Novák");
    assert_eq!(vars.get("nameplate_3_role").unwrap(), "pastor");
    assert_eq!(vars.get("nameplate_7_name").unwrap(), "Eva Malá");
    assert_eq!(vars.get("nameplate_7_role").unwrap(), "");
    assert_eq!(vars.get("nameplate_active_name").unwrap(), "Ján Novák");
    assert_eq!(vars.get("nameplate_active_role").unwrap(), "pastor");
    assert_eq!(vars.get("nameplate_active_id").unwrap(), "3");
    // Song variables exist (empty with no live worship) + idle active default.
    assert!(vars.contains_key("nameplate_song_name"));
    assert!(vars.contains_key("nameplate_song_role"));
}

/// #956: the label of the song's plate is the plate's text: Presenter's title
/// without the number, never AbleSet's name of it (#962).
#[tokio::test]
async fn the_label_of_the_songs_plate_is_presenters_title_without_its_number() {
    let state = AppState::in_memory().await.unwrap();
    let label = |state| shown(&CompanionVariableState::of(state), "nameplate_song_name");
    assert_eq!(label(&state), "");
    a_song_on(&state, "NEW LEVEL", "040 Žalm 8").await;
    assert_eq!(label(&state), "Žalm 8");
}

/// SongPlayer's texts are on the displays, the plate stays the song's.
#[tokio::test]
async fn under_the_layout_of_another_program_the_plate_keeps_the_song() {
    let state = AppState::in_memory().await.unwrap();
    a_song_on(&state, "NEW LEVEL", "040 Žalm 8").await;
    let program = state.program();
    let texts = json!({ "currentText": "Deň sa končí", "currentSong": "Večer" });
    let texts: Texts = serde_json::from_value(texts).unwrap();
    program.show_texts(texts).await.unwrap();
    program.choose_layout("api").await.unwrap();

    let buttons = CompanionVariableState::of(&state);
    let values = ["stage_current_main", "song_name", "nameplate_song_name"];
    let values = values.map(|name| shown(&buttons, name));
    assert_eq!(values, ["Deň sa končí", "Večer", "Žalm 8"]);
    assert_eq!(shown(&buttons, "nameplate_song_role"), "NEW LEVEL");
}

#[tokio::test]
async fn a_picture_that_changes_no_button_is_not_sent() {
    let state = AppState::in_memory().await.unwrap();
    let mut buttons = CompanionVariableState::of(&state);
    assert!(!buttons.apply_shown(&state.program().shown()));
    state.program().set_live(true);
    assert!(buttons.apply_shown(&state.program().shown()));
    assert_eq!(shown(&buttons, "broadcast_live"), "true");
}

/// #850 S2: Companion's button sends a short code and the name people use;
/// `KJV` matched no installed code and `Židom` no SEB book before.
#[tokio::test]
async fn bible_trigger_reads_a_short_code_and_any_form_of_the_book() {
    let state = AppState::in_memory().await.unwrap();
    let translation = BibleTranslation::new("slk-seb", "SEB", "sk");
    let reference =
        presenter_core::BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, 1, 1).unwrap();
    let passage = BiblePassage::new(reference, translation.clone(), "Viera".to_string());
    let batch = BibleIngestionBatch::new(translation, vec![passage]).unwrap();
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();
    let payload = json!({ "translation": "SEB", "book": "Židom", "chapter": 11, "verseStart": 1 });

    let response = handle_command(&state, "bible.trigger", payload).await;

    match response {
        OutgoingMessage::Ack { ref command } => assert_eq!(command, "bible.trigger"),
        other => panic!("unexpected response: {other:?}"),
    }
    let verse = state.program().shown().verse.unwrap();
    assert_eq!(verse.broadcast.passage.reference.book, "Hebrejom");
    assert!(verse.slide.main_reference.starts_with("Hebrejom 11:1"));
}

/// #1010: a layout chosen on Companion is a choice by hand, also when it is
/// the current one, so an older first-slide note does not undo it.
#[tokio::test]
async fn a_layout_chosen_on_companion_is_newer_than_the_notes_before_it() {
    let state = AppState::in_memory().await.unwrap();
    for code in ["timer", "timer"] {
        let before = state.ableset_note_arrived();
        let payload = json!({ "code": code });
        handle_command(&state, "stage.layout", payload).await;
        assert_eq!(state.program().shown().layout.code, code);
        assert_ne!(state.ableset_note_arrived(), before);
    }
}
