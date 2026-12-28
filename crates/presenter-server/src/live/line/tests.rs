use std::collections::BTreeSet;
use std::time::Duration;

use super::*;

/// What the page of `line` was told and has not read yet.
async fn told_so_far(line: &mut Line) -> Vec<LiveEvent> {
    let mut told = Vec::new();
    while let Ok(event) = tokio::time::timeout(Duration::from_millis(20), line.next()).await {
        told.push(event.expect("the line is open"));
    }
    told
}

fn kind(event: &LiveEvent) -> String {
    let event = serde_json::to_value(event).unwrap();
    event["type"].as_str().unwrap().to_string()
}

fn kinds(told: &[LiveEvent]) -> BTreeSet<String> {
    let kinds = told.iter().map(kind).filter(|kind| kind != "heartbeat");
    kinds.collect()
}

#[tokio::test]
async fn a_page_is_told_everything_when_it_opens() {
    let state = AppState::in_memory().await.unwrap();
    let mut line = state.open_line().await;
    let told = kinds(&told_so_far(&mut line).await);
    let all = [
        "bible_cleared",
        "bible_suggestions",
        "bible_wall",
        "broadcast_live",
        "interpreter_places",
        "interpreter_tips",
        "ndi_source_deactivated",
        "stage",
        "stage_connections",
        "stage_layout",
        "stage_text_mode",
        "stream_nameplate",
        "stream_state",
        "timers",
        "transcription_demand",
    ];
    assert_eq!(told, all.map(str::to_string).into());
}

/// A page that opens late, or again after its line broke, has the same as one
/// that heard every change.
#[tokio::test]
async fn a_change_reaches_the_open_page_and_the_one_opened_after_it() {
    let state = AppState::in_memory().await.unwrap();
    let mut open = state.open_line().await;
    told_so_far(&mut open).await;
    state.program().set_live(true);
    let layout = state.program().choose_layout("timer").await;
    layout.unwrap();
    let mut late = state.open_line().await;
    for line in [&mut open, &mut late] {
        let told = told_so_far(line).await;
        let live = told
            .iter()
            .any(|event| matches!(event, LiveEvent::BroadcastLive { enabled: true }));
        let layout = told
            .iter()
            .any(|event| matches!(event, LiveEvent::StageLayout { code } if code == "timer"));
        assert!(live && layout, "{told:?}");
    }
}

/// A display that was slow gets the newest picture, not those in between.
#[tokio::test]
async fn a_slow_page_jumps_to_the_newest_picture() {
    let state = AppState::in_memory().await.unwrap();
    let mut line = state.open_line().await;
    told_so_far(&mut line).await;
    for code in ["timer", "preach", "worship-pp"] {
        state.program().choose_layout(code).await.unwrap();
    }
    let told = told_so_far(&mut line).await;
    let layouts = told.iter().filter_map(|event| match event {
        LiveEvent::StageLayout { code } => Some(code.as_str()),
        _ => None,
    });
    assert_eq!(layouts.collect::<Vec<_>>(), ["worship-pp"]);
}

/// Regression (the stage white-screen incident): a display that missed the
/// message of a new video source never learned of it, because its socket stayed
/// open. Now the line ends, and the next one starts with everything.
#[tokio::test]
async fn a_page_that_missed_a_message_loses_its_line() {
    let state = AppState::in_memory().await.unwrap();
    let mut line = state.open_line().await;
    told_so_far(&mut line).await;
    for number in 0..300 {
        let status = format!("status {number}");
        state
            .live_hub()
            .publish(LiveEvent::NdiConnectionStatus { status });
    }
    let end = loop {
        if let Err(reason) = line.next().await {
            break reason;
        }
    };
    assert!(matches!(end, WsEndReason::Behind(1..)), "{end:?}");
}

#[tokio::test]
async fn the_study_hears_nothing_of_the_service() {
    let state = AppState::in_memory().await.unwrap();
    let mut line = state.open_study_line();
    state.program().set_live(true);
    let presentation_id = "a sermon".to_string();
    state
        .live_hub()
        .publish(LiveEvent::BibleSlidesChanged { presentation_id });
    let told = kinds(&told_so_far(&mut line).await);
    assert_eq!(told, ["bible_slides_changed".to_string()].into());
}
