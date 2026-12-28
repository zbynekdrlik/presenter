//! The operator switches a source on and off.

use std::sync::Arc;
use std::time::Duration;

use presenter_core::VideoSourceId;
use tokio::time::timeout;

use crate::fixture::{Hall, CHURCH};
use crate::receiver::stand_in::{Asked, Start};
use crate::{Cameras, NoLibrary};

const SECOND: &str = "HALL (balcony)";
/// Long enough for a change that does not wait, short enough for a test.
const A_MOMENT: Duration = Duration::from_millis(200);

fn start(source: &VideoSourceId, ndi_name: &str) -> Asked {
    Asked::Start(source.to_string(), ndi_name.to_string())
}

/// The other one is stopped after the new one has started, so the displays have
/// no gap, and in the end one picture is encoded (#370).
#[tokio::test]
async fn one_source_is_on_and_the_other_one_ends() {
    let (mut hall, _) = Hall::with_a_picture().await;
    let balcony = hall.source(SECOND).await;

    hall.on(&balcony).await;

    let id = balcony.id;
    let asked = [start(&id, SECOND), Asked::StopOthers(id.to_string())];
    assert_eq!(hall.receiver.asked(), asked);
    assert_eq!(hall.page_hears(), [&format!("on: {SECOND}"), "connected"]);
    assert_eq!(hall.stored().await.as_deref(), Some(SECOND));
}

/// A sender that is switched off is an everyday thing: the source is on and
/// waits for it (#448).
#[tokio::test]
async fn a_silent_sender_is_no_error() {
    let (mut hall, _) = Hall::with_a_picture().await;
    let balcony = hall.source(SECOND).await;
    hall.receiver.starts(Start::Silent);

    hall.on(&balcony).await;

    assert_eq!(hall.page_hears(), [&format!("on: {SECOND}"), "no-signal"]);
    let ends_the_other = Asked::StopOthers(balcony.id.to_string());
    assert!(hall.receiver.asked().contains(&ends_the_other));
}

/// Its own fault is said to who switched it on and to every page. The receiver
/// of the source before ends too: its picture is on no display any more, and it
/// may be what keeps the encoder busy.
#[tokio::test]
async fn a_start_that_fails_says_why_and_ends_the_other_one() {
    let (mut hall, _) = Hall::with_a_picture().await;
    let balcony = hall.source(SECOND).await;
    hall.receiver.starts(Start::Fails);

    let refused = hall.cameras.switch_on(balcony.id, "test").await;

    let why = "simulated start failure";
    assert_eq!(refused.unwrap_err().to_string(), why);
    let told = [format!("on: {SECOND}"), format!("failed: {why}")];
    assert_eq!(hall.page_hears(), told);
    let ends_the_other = Asked::StopOthers(balcony.id.to_string());
    assert!(hall.receiver.asked().contains(&ends_the_other));
    // It is still the chosen one, and is tried again.
    assert_eq!(hall.stored().await.as_deref(), Some(SECOND));
}

/// Something stopped the start from outside. Nothing is known of the picture, so
/// nothing is said of it (#741).
#[tokio::test]
async fn a_start_that_was_stopped_from_outside_says_nothing_of_the_picture() {
    let mut hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.starts(Start::Superseded);

    hall.on(&church).await;

    assert_eq!(hall.receiver.asked(), [start(&church.id, CHURCH)]);
    assert_eq!(hall.page_hears(), [format!("on: {CHURCH}")]);
}

/// The second one waits for the first one, so the receiver ends with the source
/// the database has (#745).
#[tokio::test]
async fn two_changes_at_once_go_one_after_the_other() {
    let mut hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    let balcony = hall.source(SECOND).await;
    let (reached, go) = hall.receiver.hold_the_start_of(&church.id.to_string());
    let switch_on = |id| {
        let cameras = hall.cameras.clone();
        tokio::spawn(async move { cameras.switch_on(id, "test").await })
    };
    let first = switch_on(church.id);
    reached.notified().await;

    let mut second = switch_on(balcony.id);

    let waits = timeout(A_MOMENT, &mut second).await;
    assert!(waits.is_err(), "the second one did not wait: {waits:?}");
    assert_eq!(hall.receiver.asked(), [start(&church.id, CHURCH)]);
    go.notify_one();
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    let last = Asked::StopOthers(balcony.id.to_string());
    assert_eq!(hall.receiver.asked().last(), Some(&last));
    assert_eq!(hall.stored().await.as_deref(), Some(SECOND));
    assert_eq!(hall.page_hears(), [&format!("on: {SECOND}"), "connected"]);
}

/// Otherwise the source would be off in the database and go on being received.
#[tokio::test]
async fn switching_off_waits_for_a_start_that_goes_on() {
    let mut hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    let (reached, go) = hall.receiver.hold_the_start_of(&church.id.to_string());
    let cameras = hall.cameras.clone();
    let on = tokio::spawn(async move { cameras.switch_on(church.id, "test").await });
    reached.notified().await;

    let cameras = hall.cameras.clone();
    let mut off = tokio::spawn(async move { cameras.switch_off("test").await });

    let waits = timeout(A_MOMENT, &mut off).await;
    assert!(waits.is_err(), "it did not wait: {waits:?}");
    go.notify_one();
    on.await.unwrap().unwrap();
    off.await.unwrap().unwrap();
    assert_eq!(hall.receiver.asked().last(), Some(&Asked::StopAll));
    assert_eq!(hall.page_hears(), ["off"]);
    assert_eq!(hall.stored().await, None);
}

/// Otherwise the start would bring back a source that is no longer there.
#[tokio::test]
async fn deleting_waits_for_a_start_that_goes_on() {
    let mut hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    let id = church.id;
    let (reached, go) = hall.receiver.hold_the_start_of(&id.to_string());
    let cameras = hall.cameras.clone();
    let on = tokio::spawn(async move { cameras.switch_on(id, "test").await });
    reached.notified().await;

    let cameras = hall.cameras.clone();
    let mut gone = tokio::spawn(async move { cameras.remove(id, "test").await });

    let waits = timeout(A_MOMENT, &mut gone).await;
    assert!(waits.is_err(), "it did not wait: {waits:?}");
    go.notify_one();
    on.await.unwrap().unwrap();
    gone.await.unwrap().unwrap();
    assert_eq!(
        hall.receiver.asked().last(),
        Some(&Asked::Stop(id.to_string()))
    );
    assert_eq!(hall.page_hears(), ["off"]);
    assert!(hall.cameras.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_source_that_is_deleted_goes_off_when_it_was_on() {
    let (mut hall, church) = Hall::with_a_picture().await;
    let balcony = hall.source(SECOND).await;

    hall.cameras.remove(balcony.id, "test").await.unwrap();
    assert_eq!(hall.receiver.asked(), [Asked::Stop(balcony.id.to_string())]);
    assert_eq!(hall.page_hears(), [""; 0]);

    hall.cameras.remove(church.id, "test").await.unwrap();
    assert_eq!(hall.receiver.asked(), [Asked::Stop(church.id.to_string())]);
    assert_eq!(hall.page_hears(), ["off"]);
    assert!(hall.cameras.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_source_that_is_not_there_changes_nothing() {
    let (mut hall, _) = Hall::with_a_picture().await;

    let nobody = VideoSourceId::new();
    hall.cameras.switch_on(nobody, "test").await.unwrap_err();
    hall.cameras.remove(nobody, "test").await.unwrap_err();

    assert_eq!(hall.receiver.asked(), []);
    assert_eq!(hall.page_hears(), [""; 0]);
    assert_eq!(hall.stored().await.as_deref(), Some(CHURCH));
}

/// The page that asked is closed while the source starts. The source is on and
/// received, and the other receiver has ended, as if the page had waited.
#[tokio::test]
async fn a_change_is_finished_also_when_its_page_has_left() {
    let (mut hall, _) = Hall::with_a_picture().await;
    let balcony = hall.source(SECOND).await;
    let (reached, go) = hall.receiver.hold_the_start_of(&balcony.id.to_string());
    tokio::select! {
        _ = hall.cameras.switch_on(balcony.id, "test") => panic!("it waits for the start"),
        () = reached.notified() => {}
    }

    go.notify_one();

    // Whoever comes next has to wait for it.
    hall.cameras.look_after().await;
    let id = balcony.id;
    let asked = [start(&id, SECOND), Asked::StopOthers(id.to_string())];
    assert_eq!(hall.receiver.asked(), asked);
    assert_eq!(hall.page_hears(), [&format!("on: {SECOND}"), "connected"]);
}

#[tokio::test]
async fn after_a_restart_the_source_that_was_on_is_on_again() {
    let (mut hall, church) = Hall::with_a_picture().await;

    hall.restarted().await;

    let id = church.id;
    let asked = [start(&id, CHURCH), Asked::StopOthers(id.to_string())];
    assert_eq!(hall.receiver.asked(), asked);
    assert_eq!(hall.page_hears(), [&format!("on: {CHURCH}"), "connected"]);

    hall.cameras.switch_off("test").await.unwrap();
    hall.restarted().await;
    assert_eq!(hall.receiver.asked(), []);
    assert_eq!(hall.page_hears(), ["off"]);
}

/// Without an encoder every start would fail at once, and the displays would ask
/// for the next one without end (#333). When the encoder is there later, the
/// source starts without a restart of the server (#443).
#[tokio::test]
async fn without_an_encoder_the_source_waits_for_it() {
    let (mut hall, church) = Hall::with_a_picture().await;
    hall.receiver.has_an_encoder(false);

    hall.restarted().await;
    hall.cameras.look_after().await;
    assert_eq!(hall.receiver.asked(), []);
    assert_eq!(hall.page_hears(), [format!("on: {CHURCH}")]);

    hall.receiver.has_an_encoder(true);
    hall.cameras.look_after().await;
    assert_eq!(hall.receiver.asked()[0], start(&church.id, CHURCH));
    assert_eq!(hall.page_hears(), ["connected"]);
}

/// A computer without the NDI library: the source can be chosen, and it is said
/// that this server sees nothing.
#[tokio::test]
async fn without_the_library_a_source_can_be_chosen_only() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    let cameras = Cameras::on_a_test(hall.repository.clone(), None);

    cameras.switch_on(church.id, "test").await.unwrap();
    cameras.look_after().await;

    let on = cameras.follow().borrow().clone().expect("a source is on");
    assert_eq!(on.source.ndi_name, CHURCH);
    assert!(!cameras.has_library());
    assert_eq!(cameras.network(), Err(NoLibrary));
    let health = cameras.health().await;
    assert!(health
        .receivers
        .is_some_and(|receivers| receivers.is_empty()));
    cameras.switch_off("test").await.unwrap();
    assert!(cameras.follow().borrow().is_none());
    assert_eq!(Arc::strong_count(&hall.receiver), 2, "nobody used it");
}
