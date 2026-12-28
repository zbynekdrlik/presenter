//! A display opens the picture, and a source that is parked is woken for it
//! (#979).

use presenter_ndi::manager::{NdiSessionError, WhepOp};
use presenter_ndi::pipeline::client_stats::ClientStatsSample;
use presenter_ndi::pipeline::PipelineState;
use presenter_ndi::StreamProfile;

use crate::fixture::{opens, Hall, CHURCH};
use crate::receiver::stand_in::{Answer, Asked, Start};

/// A hall whose source is parked, and the id of the source.
async fn parked() -> (Hall, String) {
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver.park(&id);
    (hall, id)
}

/// The receiver starts, and a display is connected to it.
fn a_wake(id: &str) -> [Asked; 2] {
    let start = Asked::Start(id.to_string(), CHURCH.to_string());
    [start, Asked::StopOthers(id.to_string())]
}

fn refused(answer: anyhow::Result<presenter_ndi::manager::WhepReply>) -> NdiSessionError {
    let refused = answer.err().expect("it is refused");
    refused.downcast().expect("a reason of the receiver")
}

/// It is no change of the settings: the source was on all the time.
#[tokio::test]
async fn the_first_display_wakes_a_parked_source() {
    let (hall, id) = parked().await;
    let changes = hall.settings_changed().await;

    let answer = hall.cameras.connect(&id, opens()).await.unwrap();

    assert_eq!(answer.status, 201);
    let [start, ends_others] = a_wake(&id);
    let asked = [start, ends_others, Asked::Connect(id)];
    assert_eq!(hall.receiver.asked(), asked);
    assert_eq!(hall.settings_changed().await, changes);
    assert_eq!(hall.stored().await.as_deref(), Some(CHURCH));
}

/// The look every 30 s parked it at the very moment the display asked.
#[tokio::test]
async fn a_source_that_is_parked_meanwhile_is_woken_and_asked_again() {
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver.answers(Answer::ParkedMeanwhile);

    let answer = hall.cameras.connect(&id, opens()).await.unwrap();

    assert_eq!(answer.status, 201);
    let [start, ends_others] = a_wake(&id);
    let connect = Asked::Connect(id);
    let asked = [connect.clone(), start, ends_others, connect];
    assert_eq!(hall.receiver.asked(), asked);
}

/// The sender is silent: the display asks again by itself, and the look every
/// 30 s starts the receiver.
#[tokio::test]
async fn a_source_that_is_not_parked_is_neither_started_nor_asked_twice() {
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver.has_the_pipeline(&id, None);

    let why = refused(hall.cameras.connect(&id, opens()).await);

    assert!(matches!(why, NdiSessionError::SourceNotActive), "{why}");
    assert_eq!(hall.receiver.asked(), [Asked::Connect(id)]);
}

#[tokio::test]
async fn a_sender_that_is_silent_when_it_is_woken_is_refused() {
    let (mut hall, id) = parked().await;
    hall.receiver.starts(Start::Silent);

    let why = refused(hall.cameras.connect(&id, opens()).await);

    assert!(matches!(why, NdiSessionError::SourceNotActive), "{why}");
    assert_eq!(hall.page_hears(), ["no-signal"]);
}

/// Something parked is left from a source that is not on any more.
#[tokio::test]
async fn a_source_that_is_not_on_is_not_woken() {
    let (hall, _) = Hall::with_a_picture().await;
    hall.receiver.park("old");

    refused(hall.cameras.connect("old", opens()).await);

    let connects = |asked: &Asked| matches!(asked, Asked::Connect(of) if of == "old");
    assert!(hall.receiver.asked().iter().all(connects));
}

/// They belong to a connection that is there already.
#[tokio::test]
async fn the_later_steps_of_a_connection_wake_nobody() {
    let id = || "connection".to_string();
    let later = [
        WhepOp::Post {
            id: Some(id()),
            body: Vec::new(),
            profile: StreamProfile::Default,
            turn_server: None,
        },
        WhepOp::Patch {
            id: id(),
            body: Vec::new(),
            headers: Vec::new(),
        },
        WhepOp::Delete { id: id() },
    ];
    for step in later {
        let (hall, id) = parked().await;
        refused(hall.cameras.connect(&id, step).await);
        assert_eq!(hall.receiver.asked(), [Asked::Connect(id)]);
    }
}

#[tokio::test]
async fn two_displays_that_open_at_once_wake_it_once() {
    let (hall, id) = parked().await;
    let (reached, go) = hall.receiver.hold_the_start_of(&id);
    // The start ends when both of them wait for it.
    let both_wait = async {
        reached.notified().await;
        tokio::task::yield_now().await;
        go.notify_one();
    };
    let one = hall.cameras.connect(&id, opens());
    let other = hall.cameras.connect(&id, opens());

    let (one, other, ()) = tokio::join!(one, other, both_wait);

    assert_eq!((one.unwrap().status, other.unwrap().status), (201, 201));
    let started = |asked: &&Asked| matches!(asked, Asked::Start(..));
    assert_eq!(hall.receiver.asked().iter().filter(started).count(), 1);
}

/// The next display has its picture at once.
#[tokio::test]
async fn a_wake_is_finished_also_when_its_display_has_left() {
    let (hall, id) = parked().await;
    let (reached, go) = hall.receiver.hold_the_start_of(&id);
    tokio::select! {
        _ = hall.cameras.connect(&id, opens()) => panic!("it waits for the start"),
        () = reached.notified() => {}
    }

    go.notify_one();

    // Whoever comes next has to wait for it.
    hall.cameras.look_after().await;
    assert_eq!(hall.receiver.asked(), a_wake(&id));
}

/// Which source is received, for whoever watches over the server. That it could
/// not be read is not "nothing is received".
#[tokio::test]
async fn the_health_tells_nothing_from_not_known() {
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();

    let health = hall.cameras.health().await;
    let receivers = health.receivers.expect("it was read");
    assert_eq!(receivers.len(), 1);
    assert_eq!(receivers[0].source_id, id);
    assert_eq!(receivers[0].state, PipelineState::Streaming);
    assert!(health.parked.is_empty());
    assert!(hall.cameras.snapshot(&id).await.unwrap().is_none());

    hall.receiver.is_busy(true);
    assert!(hall.cameras.health().await.receivers.is_none());
    let busy = hall.cameras.snapshot(&id).await.unwrap_err();
    assert!(matches!(busy.downcast().unwrap(), NdiSessionError::Busy));
}

#[tokio::test]
async fn a_report_of_a_connection_that_is_gone_is_refused() {
    let (hall, _) = Hall::with_a_picture().await;
    let sample = ClientStatsSample {
        presented_fps: 25.0,
        max_present_gap_ms: 40.0,
        jitter_buffer_ms: None,
        frames_decoded: 100.0,
        frames_live: true,
        received_at: std::time::Instant::now(),
    };

    let gone = hall.cameras.report("gone", sample).await.unwrap_err();

    let why = gone.downcast().unwrap();
    assert!(matches!(why, NdiSessionError::SessionNotFound { session_id } if session_id == "gone"));
}
