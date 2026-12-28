use super::*;

use crate::fixture::{a_source, Hall, CHURCH};
use crate::receiver::stand_in::Start;

const BALCONY: &str = "HALL (balcony)";
const ADDRESS: &str = "192.0.2.7:5961";

fn source(is_active: bool) -> VideoSource {
    a_source(CHURCH, is_active)
}

fn ended(why: &str) -> Receiving {
    Receiving::Ended(Some(why.to_string()))
}

/// Every state the operator can read, and what it is read from. The names in
/// the network are `None` when nobody could look.
#[test]
fn the_state_says_where_the_fault_is() {
    use VideoSourceState as State;
    const HERE: Option<&[&str]> = Some(&[CHURCH, BALCONY]);
    const RENAMED: Option<&[&str]> = Some(&[BALCONY]);
    const EMPTY: Option<&[&str]> = Some(&[]);
    let failed = Receiving::Failed("no encoder".to_string());
    // The source that is on.
    let on = [
        // At PP the chosen name was not in the network, and another one was.
        (RENAMED, Receiving::Not, State::NotFound),
        (EMPTY, Receiving::Not, State::NotFound),
        (RENAMED, Receiving::Parked, State::NotFound),
        (HERE, Receiving::Streams, State::Live),
        // The picture is the better proof than a list that is behind.
        (EMPTY, Receiving::Streams, State::Live),
        (HERE, Receiving::Starting, State::Connecting),
        // Could not be read is not "there is none".
        (HERE, Receiving::Busy, State::Connecting),
        (HERE, Receiving::Not, State::NotBroadcasting),
        (HERE, Receiving::Ended(None), State::NotBroadcasting),
        (HERE, ended("the sender left"), State::NotBroadcasting),
        (HERE, Receiving::Parked, State::Parked),
        // Who cannot look does not accuse the sender.
        (None, Receiving::Not, State::Unknown),
        (None, Receiving::Busy, State::Unknown),
        // Our own fault is known without looking at the network.
        (HERE, failed.clone(), State::Failed),
        (EMPTY, failed.clone(), State::Failed),
        (None, failed.clone(), State::Failed),
    ];
    // One that is not on. Its receiver may still be ending.
    let off = [
        (HERE, Receiving::Not, State::Ready),
        (HERE, Receiving::Streams, State::Ready),
        (HERE, failed, State::Ready),
        (RENAMED, Receiving::Not, State::NotFound),
        (None, Receiving::Not, State::Unknown),
    ];
    let on = on.into_iter().map(|case| (true, case));
    let off = off.into_iter().map(|case| (false, case));
    for (is_active, (network, receiving, expected)) in on.chain(off) {
        let names = network.map(|names| names.iter().map(ToString::to_string).collect::<Vec<_>>());
        let state = state(&source(is_active), names.as_deref(), &receiving, false);
        assert_eq!(state, expected, "{is_active} {network:?} {receiving:?}");
    }
}

/// An address that does not answer explains a silent sender, and nothing else
/// (#925).
#[test]
fn an_address_that_does_not_answer_explains_only_the_silence() {
    use VideoSourceState as State;
    let network = [CHURCH.to_string()];
    let explained = [
        (Receiving::Not, State::Unreachable),
        (Receiving::Ended(None), State::Unreachable),
        // Its own error says more.
        (ended("the sender left"), State::NotBroadcasting),
        (Receiving::Streams, State::Live),
        (Receiving::Starting, State::Connecting),
        (Receiving::Busy, State::Connecting),
        (Receiving::Parked, State::Parked),
    ];
    for (receiving, expected) in explained {
        let on = state(&source(true), Some(&network), &receiving, true);
        assert_eq!(on, expected, "{receiving:?}");
    }
    let off = state(&source(false), Some(&network), &Receiving::Not, true);
    assert_eq!(off, State::Ready);
    let gone = state(&source(true), Some(&[]), &Receiving::Not, true);
    assert_eq!(gone, State::NotFound);
}

impl Hall {
    /// The one source of the hall, as the Settings page shows it.
    async fn row(&self) -> CameraStatus {
        let now = self.cameras.status().await.expect("the sources");
        assert_eq!(now.sources.len(), 1);
        now.sources[0].camera.clone()
    }
}

/// The network has another name than the operator chose: the names are shown
/// side by side.
#[tokio::test]
async fn a_name_that_is_not_in_the_network_is_shown_next_to_those_that_are() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.sees(Some(&[BALCONY]));
    hall.receiver.starts(Start::Silent);
    hall.on(&church).await;

    let now = hall.cameras.status().await.unwrap();

    assert!(now.ndi_available);
    assert_eq!(now.discovered, [BALCONY]);
    let row = &now.sources[0].camera;
    assert_eq!(row.state, VideoSourceState::NotFound);
    assert!(row.is_active);
}

#[tokio::test]
async fn the_row_follows_the_receiver() {
    let (hall, church) = Hall::with_a_picture().await;
    let id = church.id.to_string();
    hall.receiver.sees(Some(&[CHURCH]));
    assert_eq!(hall.row().await.state, VideoSourceState::Live);

    let broken = PipelineState::Errored("the sender left".to_string());
    hall.receiver.has_the_pipeline(&id, Some(broken));
    let row = hall.row().await;
    assert_eq!(row.state, VideoSourceState::NotBroadcasting);
    assert_eq!(row.detail.as_deref(), Some("the sender left"));

    // Who is parked can be read also while the receivers cannot.
    hall.receiver.park(&id);
    hall.receiver.is_busy(true);
    assert_eq!(hall.row().await.state, VideoSourceState::Parked);
}

/// While a start goes on nothing else can be read, and that is no fault of the
/// sender.
#[tokio::test]
async fn a_receiver_that_cannot_be_read_is_connecting() {
    let (hall, _) = Hall::with_a_picture().await;
    hall.receiver.sees(Some(&[CHURCH]));
    hall.receiver.is_busy(true);

    assert_eq!(hall.row().await.state, VideoSourceState::Connecting);
}

/// The reason holds until a start succeeds, also while the next one goes on. It
/// used to disappear with the receiver, and the row blamed the sender.
#[tokio::test]
async fn a_start_that_failed_says_why_until_one_succeeds() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    let id = church.id.to_string();
    hall.receiver.sees(Some(&[CHURCH]));
    hall.receiver.starts(Start::Fails);
    hall.cameras.switch_on(church.id, "test").await.unwrap_err();
    let failed = CameraStatus {
        id: church.id,
        ndi_name: CHURCH.to_string(),
        is_active: true,
        state: VideoSourceState::Failed,
        detail: Some("simulated start failure".to_string()),
        unreachable_address: None,
    };
    assert_eq!(hall.row().await, failed);

    hall.receiver
        .has_the_pipeline(&id, Some(PipelineState::Starting));
    assert_eq!(hall.row().await, failed);
    hall.receiver.is_busy(true);
    assert_eq!(hall.row().await, failed);
    hall.receiver.is_busy(false);

    hall.receiver.has_the_pipeline(&id, None);
    hall.receiver.starts(Start::Streams);
    hall.cameras.look_after().await;
    let row = hall.row().await;
    assert_eq!(row.state, VideoSourceState::Live);
    assert_eq!(row.detail, None);
}

#[tokio::test]
async fn a_source_that_failed_and_was_switched_off_is_ready() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.sees(Some(&[CHURCH]));
    hall.receiver.starts(Start::Fails);
    hall.cameras.switch_on(church.id, "test").await.unwrap_err();

    hall.cameras.switch_off("test").await.unwrap();

    let row = hall.row().await;
    assert_eq!((row.state, row.detail), (VideoSourceState::Ready, None));
}

/// The first silent start is no diagnosis yet. The address is named from the
/// second one on, as long as the sender is silent.
#[tokio::test]
async fn an_address_that_does_not_answer_is_named() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.sees(Some(&[CHURCH]));
    hall.receiver.addresses(Some(ADDRESS), None);
    hall.receiver.starts(Start::Silent);
    let row = || async {
        let row = hall.row().await;
        (row.state, row.unreachable_address)
    };

    hall.on(&church).await;
    assert_eq!(row().await, (VideoSourceState::NotBroadcasting, None));
    let named = (VideoSourceState::Unreachable, Some(ADDRESS.to_string()));
    for _ in 0..2 {
        hall.cameras.look_after().await;
        assert_eq!(row().await, named);
    }

    hall.receiver.starts(Start::Streams);
    hall.cameras.look_after().await;
    assert_eq!(row().await, (VideoSourceState::Live, None));
    hall.receiver
        .has_the_pipeline(&church.id.to_string(), Some(PipelineState::Stopped));
    assert_eq!(row().await, (VideoSourceState::NotBroadcasting, None));
}

/// The sender answers and sends nothing: its output is switched off, however
/// long it lasts.
#[tokio::test]
async fn a_sender_that_answers_is_never_unreachable() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.sees(Some(&[CHURCH]));
    hall.receiver.addresses(Some(ADDRESS), Some(ADDRESS));
    hall.receiver.starts(Start::Silent);

    for _ in 0..3 {
        hall.on(&church).await;
        let row = hall.row().await;
        assert_eq!(row.state, VideoSourceState::NotBroadcasting);
        assert_eq!(row.unreachable_address, None);
    }
}

/// Right after the start nobody has looked at the network yet.
#[tokio::test]
async fn a_network_nobody_has_seen_is_not_an_empty_one() {
    let hall = Hall::new().await;
    let church = hall.source(CHURCH).await;
    hall.receiver.starts(Start::Silent);
    hall.on(&church).await;

    hall.receiver.sees(None);
    let now = hall.cameras.status().await.unwrap();
    assert!(!now.ndi_available);
    assert_eq!(now.discovered, [""; 0]);
    assert_eq!(now.sources[0].camera.state, VideoSourceState::Unknown);
    assert_eq!(hall.cameras.network(), Ok(Vec::new()));

    hall.receiver.sees(Some(&[]));
    let now = hall.cameras.status().await.unwrap();
    assert!(now.ndi_available);
    assert_eq!(now.sources[0].camera.state, VideoSourceState::NotFound);
}

#[tokio::test]
async fn without_the_library_nothing_is_known() {
    let hall = Hall::new().await;
    hall.source(CHURCH).await;

    let blind = Cameras::on_a_test(hall.repository.clone(), None);

    let now = blind.status().await.unwrap();
    assert!(!now.ndi_available);
    assert_eq!(now.sources[0].camera.state, VideoSourceState::Unknown);
}
