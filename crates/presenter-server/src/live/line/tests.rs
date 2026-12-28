use std::collections::BTreeSet;
use std::future::Future;
use std::time::Duration;

use presenter_core::VideoSourceDraft;
use presenter_ndi::pipeline::PipelineState;
use presenter_persistence::SettingsAuditSource;
use sea_orm::TransactionTrait;

use super::*;
use crate::state::{FakeNdiControl, NdiManagerHandle, StartOutcome};

fn kind(event: &LiveEvent) -> String {
    let event = serde_json::to_value(event).unwrap();
    event["type"].as_str().unwrap().to_string()
}

fn kinds(told: &[LiveEvent]) -> BTreeSet<String> {
    told.iter().map(kind).collect()
}

#[tokio::test]
async fn a_page_is_told_everything_when_it_opens() {
    let state = AppState::in_memory().await.unwrap();
    let mut line = state.open_line().await.opened().await;
    let told = kinds(&line.told_since());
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

/// Something writes for seconds (Bibles are imported beside the service): a TV
/// that is switched on then has its picture at once, and the rest when the
/// database answers. A change in between is never overtaken by what was read.
#[tokio::test]
async fn a_page_hears_the_screens_while_the_database_is_busy() {
    let state = AppState::in_memory().await.unwrap();
    let busy = state.repository().connection().begin().await.unwrap();
    let screens = async {
        let mut line = state.open_line().await;
        until(&mut line, |event| {
            matches!(event, LiveEvent::BroadcastLive { .. })
        })
        .await;
        line
    };
    let mut line = soon(screens).await;

    state.live_hub().publish(LiveEvent::StreamState {
        output: "stream".to_string(),
        active_scene_id: None,
        active_overlay_ids: Vec::new(),
        config_revision: 99,
    });
    busy.rollback().await.unwrap();
    let mut revisions = Vec::new();
    while revisions.last() != Some(&99) {
        let told = soon(until(
            &mut line,
            |event| matches!(event, LiveEvent::StreamState { output, .. } if output == "stream"),
        ))
        .await;
        let LiveEvent::StreamState {
            config_revision, ..
        } = told
        else {
            unreachable!("it waited for this one");
        };
        revisions.push(config_revision);
    }
    assert_eq!(revisions.len(), 2, "first what was read: {revisions:?}");
}

async fn until(line: &mut Line, is_it: impl Fn(&LiveEvent) -> bool) -> LiveEvent {
    loop {
        let event = line.next().await.expect("the line is open");
        if is_it(&event) {
            return event;
        }
    }
}

async fn soon<T>(work: impl Future<Output = T>) -> T {
    let within = tokio::time::timeout(Duration::from_secs(5), work).await;
    within.expect("the page waits for the database")
}

/// A page that opens late, or again after its line broke, has the same as one
/// that heard every change.
#[tokio::test]
async fn a_change_reaches_the_open_page_and_the_one_opened_after_it() {
    let state = AppState::in_memory().await.unwrap();
    let mut open = state.open_line().await.opened().await;
    open.told_since();
    state.program().set_live(true);
    let layout = state.program().choose_layout("timer").await;
    layout.unwrap();
    let mut late = state.open_line().await.opened().await;
    for line in [&mut open, &mut late] {
        let told = line.told_since();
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
    let mut line = state.open_line().await.opened().await;
    line.told_since();
    for code in ["timer", "preach", "worship-pp"] {
        state.program().choose_layout(code).await.unwrap();
    }
    let told = line.told_since();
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
    let mut line = state.open_line().await.opened().await;
    line.told_since();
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

/// The server looks after the source twice a minute. As long as nothing about
/// it changes, the open pages hear nothing.
#[tokio::test]
async fn a_source_that_goes_on_is_told_once() {
    let mut state = AppState::in_memory().await.unwrap();
    let fake = FakeNdiControl::with_outcome(StartOutcome::Ok);
    state.set_ndi_handle(NdiManagerHandle::Fake(fake.clone()));
    let source = VideoSourceDraft::new("RESOLUME-SNV (SP-program)");
    let source = state
        .create_video_source(source, SettingsAuditSource::HttpSetter, "test")
        .await
        .unwrap();
    let mut line = state.open_line().await.opened().await;
    line.told_since();
    state
        .activate_video_source(source.id, SettingsAuditSource::HttpSetter, "test")
        .await
        .unwrap();
    fake.set_pipeline(&source.id.to_string(), PipelineState::Streaming);
    let told: Vec<_> = line.told_since().iter().map(kind).collect();
    assert_eq!(told, ["ndi_source_activated", "ndi_connection_status"]);
    for _ in 0..2 {
        state.ndi_reconnect_once().await;
    }
    let told: Vec<_> = line.told_since().iter().map(kind).collect();
    assert!(told.is_empty(), "{told:?}");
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
    let told = kinds(&line.told_since());
    assert_eq!(told, ["bible_slides_changed".to_string()].into());
}
