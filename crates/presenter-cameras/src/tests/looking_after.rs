//! The look every 30 s: what it repairs, what it leaves alone, and what it
//! writes to the log.

use presenter_kit::capture::{Capture, Captured};
use presenter_ndi::manager::SILENT_BUT_ADVERTISED_WARN_ATTEMPT;
use presenter_ndi::pipeline::PipelineState;
use tracing::Level;

use crate::fixture::{Hall, CHURCH};
use crate::receiver::stand_in::{Asked, Start};

const NOTHING: [&str; 0] = [];

#[tokio::test]
async fn a_picture_that_comes_is_left_alone() {
    let (mut hall, _) = Hall::with_a_picture().await;

    hall.cameras.look_after().await;

    assert_eq!(hall.receiver.asked(), []);
    assert_eq!(hall.page_hears(), NOTHING);
}

/// Whatever ended it: it is built again, and the pages hear nothing new, because
/// for them nothing changed.
#[tokio::test]
async fn a_receiver_that_ended_is_started_again() {
    let broken = PipelineState::Errored("the sender disappeared".to_string());
    for ended in [None, Some(PipelineState::Stopped), Some(broken)] {
        let (mut hall, church) = Hall::with_a_picture().await;
        let id = church.id.to_string();
        hall.receiver.has_the_pipeline(&id, ended.clone());

        hall.cameras.look_after().await;

        let start = Asked::Start(id.clone(), CHURCH.to_string());
        assert_eq!(hall.receiver.asked(), [start, Asked::StopOthers(id)]);
        assert_eq!(hall.page_hears(), NOTHING, "{ended:?}");
    }
}

/// A start goes on, or it could not be read whether one does (#546): the next
/// look decides.
#[tokio::test]
async fn what_is_not_known_yet_is_left_for_the_next_look() {
    let (mut hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();

    hall.receiver
        .has_the_pipeline(&id, Some(PipelineState::Starting));
    hall.cameras.look_after().await;
    hall.receiver.is_busy(true);
    hall.cameras.look_after().await;

    assert_eq!(hall.receiver.asked(), []);
    assert_eq!(hall.page_hears(), NOTHING);
}

/// An encoder that runs for a source that is not on (#370).
#[tokio::test]
async fn a_receiver_that_was_left_behind_ends() {
    let (hall, church) = Hall::with_a_picture().await;
    hall.receiver
        .has_the_pipeline("old", Some(PipelineState::Streaming));

    hall.cameras.look_after().await;

    let asked = hall.receiver.asked();
    assert_eq!(asked, [Asked::StopOthers(church.id.to_string())]);
}

/// Nobody watches: its receiver rests, on purpose, so the next look does not
/// start it again (#979). A page that opens then is told the source, and not that
/// its picture comes, which nobody knows.
#[tokio::test]
async fn a_source_nobody_watches_is_parked_and_stays_so() {
    let (mut hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver.nobody_watches(&id);

    hall.cameras.look_after().await;
    hall.cameras.look_after().await;

    assert_eq!(hall.receiver.asked(), [Asked::Park(id.clone())]);
    assert_eq!(hall.page_hears(), NOTHING);
    assert_eq!(hall.a_new_page_hears(), [format!("on: {CHURCH}")]);
    let health = hall.cameras.health().await;
    let parked: Vec<_> = health.parked.iter().map(|(of, _)| of).collect();
    assert_eq!(parked, [&id]);
}

#[tokio::test]
async fn a_source_that_was_switched_off_stays_off() {
    let (mut hall, _) = Hall::with_a_picture().await;
    hall.cameras.switch_off("test").await.unwrap();

    hall.cameras.look_after().await;

    assert_eq!(hall.receiver.asked(), [Asked::StopAll]);
    assert_eq!(hall.page_hears(), ["off"]);
}

/// The start of the server could not read which source was on. Settings show it
/// as the one that is on, so its picture has to come without anybody's help.
#[tokio::test]
async fn a_source_that_the_start_could_not_read_comes_at_the_next_look() {
    let (mut hall, church) = Hall::with_a_picture().await;
    hall.restarted_without_the_sources().await;
    assert_eq!(hall.receiver.asked(), []);

    hall.cameras.look_after().await;

    let id = church.id.to_string();
    let asked = [
        Asked::Start(id.clone(), CHURCH.to_string()),
        Asked::StopOthers(id),
    ];
    assert_eq!(hall.receiver.asked(), asked);
    assert_eq!(hall.page_hears(), [&format!("on: {CHURCH}"), "connected"]);
}

/// The look came at the same moment as the operator, who was first (#747).
#[tokio::test]
async fn a_look_that_waits_for_the_operator_does_not_undo_what_they_did() {
    let (mut hall, church) = Hall::with_a_picture().await;
    let (reached, go) = hall.receiver.hold_the_start_of(&church.id.to_string());
    let cameras = hall.cameras.clone();
    let again = tokio::spawn(async move { cameras.switch_on(church.id, "test").await });
    reached.notified().await;
    let cameras = hall.cameras.clone();
    let off = tokio::spawn(async move { cameras.switch_off("test").await });
    tokio::task::yield_now().await;
    let cameras = hall.cameras.clone();
    let look = tokio::spawn(async move { cameras.look_after().await });
    tokio::task::yield_now().await;

    go.notify_one();

    again.await.unwrap().unwrap();
    off.await.unwrap().unwrap();
    look.await.unwrap();
    assert_eq!(hall.receiver.asked().last(), Some(&Asked::StopAll));
    assert_eq!(hall.page_hears(), ["off"]);
}

/// The sender is switched on, and off again.
#[tokio::test]
async fn the_pages_hear_every_change_of_the_picture_once() {
    let (mut hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    let mut heard = Vec::new();
    let ends = [
        Start::Silent,
        Start::Silent,
        Start::Fails,
        Start::Fails,
        Start::Streams,
        Start::Streams,
    ];
    for end in ends {
        hall.receiver
            .has_the_pipeline(&id, Some(PipelineState::Stopped));
        hall.receiver.starts(end);
        hall.cameras.look_after().await;
        heard.push(hall.page_hears().join(", "));
    }

    let failed = "failed: simulated start failure";
    assert_eq!(heard, ["no-signal", "", failed, "", "connected", ""]);
}

const SILENT: &str = "broadcaster silent (#448)";
const UNREACHABLE: &str = "but this server gets no connection to it";
const NO_PICTURE: &str = "and answers, but sends no picture";

fn attempt(line: &Captured) -> Option<u32> {
    line.field("attempt")
        .and_then(|attempt| attempt.parse().ok())
}

/// The number of the attempt and its level, of every line with `words`.
fn lines(log: &Capture, words: &str) -> Vec<(Option<u32>, Level)> {
    let lines = log.events_with_message(words);
    lines
        .iter()
        .map(|line| (attempt(line), line.level))
        .collect()
}

/// A sender is off for hours between the services, and is tried every 30 s
/// (#858).
#[tokio::test]
async fn a_silent_sender_writes_a_line_ever_more_rarely() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.starts(Start::Silent);
    let log = Capture::install();

    hall.on(&church).await;
    for _ in 2..=8 {
        hall.cameras.look_after().await;
    }

    let (info, debug) = (Level::INFO, Level::DEBUG);
    let levels = [info, info, debug, info, debug, debug, debug, info];
    let expected: Vec<_> = (1..=8).map(Some).zip(levels).collect();
    assert_eq!(lines(&log, SILENT), expected);
    // It is in no network, so it is simply off.
    assert_eq!(lines(&log, UNREACHABLE), []);
}

/// The sender is in the network. That it does not answer is a fault of the
/// network, that it answers and sends nothing is its own: the one that is true
/// is said once, with the address (#925).
#[tokio::test]
async fn why_a_listed_sender_has_no_picture_is_said_once() {
    for (answers, said, unsaid) in [
        (false, UNREACHABLE, NO_PICTURE),
        (true, NO_PICTURE, UNREACHABLE),
    ] {
        let hall = Hall::new().await;
        let church = hall.source(CHURCH).await;
        hall.receiver.starts(Start::Silent);
        hall.receiver.listed_at("192.0.2.7:5961", answers);
        let log = Capture::install();

        hall.on(&church).await;
        for _ in 2..=6 {
            hall.cameras.look_after().await;
        }

        let once = (Some(SILENT_BUT_ADVERTISED_WARN_ATTEMPT), Level::WARN);
        assert_eq!(lines(&log, said), [once]);
        assert_eq!(lines(&log, unsaid), []);
        let line = &log.events_with_message(said)[0];
        assert_eq!(line.field("advertised_address"), Some("192.0.2.7:5961"));
    }
}

/// The same reason every 30 s is one error, not thousands of them.
#[tokio::test]
async fn a_start_that_goes_on_failing_is_one_error() {
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver
        .has_the_pipeline(&id, Some(PipelineState::Stopped));
    hall.receiver.starts(Start::Fails);
    let log = Capture::install();

    for _ in 0..3 {
        hall.cameras.look_after().await;
    }

    let levels = lines(&log, "NDI pipeline start failed").into_iter();
    let levels: Vec<_> = levels.map(|(_, level)| level).collect();
    assert_eq!(levels, [Level::ERROR, Level::DEBUG, Level::DEBUG]);
}

/// Only a picture that comes is a repair.
#[tokio::test]
async fn a_repair_is_written_when_the_picture_comes_again() {
    const REPAIRED: &str = "NDI auto-reconnect: re-activated the source's pipeline";
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver
        .has_the_pipeline(&id, Some(PipelineState::Stopped));
    hall.receiver.starts(Start::Silent);
    let log = Capture::install();

    hall.cameras.look_after().await;
    hall.cameras.look_after().await;
    assert_eq!(lines(&log, REPAIRED), []);

    hall.receiver.starts(Start::Streams);
    hall.cameras.look_after().await;
    hall.cameras.look_after().await;
    assert_eq!(lines(&log, REPAIRED), [(None, Level::DEBUG)]);
}
