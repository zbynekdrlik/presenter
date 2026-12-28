//! Songs that AbleSet plays: its setlist over HTTP, a note for every slide.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use rosc::{encoder, OscMessage, OscPacket, OscType};
use tokio::net::UdpSocket;

use super::recorder::Recorder;
use super::songs::slide_of;
use crate::ableset::fake::AbleSetHandle;

/// Longer than a song may be active and still count as a slip of the hand, so
/// a recording never depends on how fast the test runs.
const SONG_IS_STEADY: Duration = Duration::from_millis(1700);

/// Longer than any request waits for its answer.
const NEVER: Duration = Duration::from_secs(600);

pub(super) struct AbleSet {
    setlist: AbleSetHandle,
    pub(super) setlist_port: u16,
    notes: UdpSocket,
    pub(super) notes_port: u16,
}

impl AbleSet {
    pub(super) async fn start(songs: &[&str], notes_port: u16) -> Self {
        let (setlist, address) = AbleSetHandle::start(songs).await;
        Self {
            setlist,
            setlist_port: address.port(),
            notes: UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap(),
            notes_port,
        }
    }

    /// The server has read that `song` is active, and read it again.
    pub(super) async fn play(&self, song: &str) {
        self.setlist.set_active(song);
        self.is_read().await;
    }

    /// The song it names from now on, `None` = no active one.
    pub(super) fn now_plays(&self, song: Option<&str>) {
        self.setlist
            .with(|ableset| ableset.active = song.map(ToString::to_string));
    }

    /// Requests are taken and no answer comes.
    pub(super) fn falls_silent(&self) {
        self.setlist.with(|ableset| ableset.latency = NEVER);
    }

    pub(super) fn answers_again(&self) {
        self.setlist
            .with(|ableset| ableset.latency = Duration::ZERO);
    }

    pub(super) async fn is_read(&self) {
        let before = self.setlist.answers();
        while self.setlist.answers() < before + 3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(SONG_IS_STEADY).await;
    }

    /// The note of a slide, counted from one, as the MIDI track sends it.
    pub(super) async fn note(&self, slide: i32) {
        let note = OscPacket::Message(OscMessage {
            addr: "/note".to_string(),
            args: vec![OscType::Int(20), OscType::Int(slide)],
        });
        let target = SocketAddr::from((Ipv4Addr::LOCALHOST, self.notes_port));
        let bytes = encoder::encode(&note).unwrap();
        self.notes.send_to(&bytes, target).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ableset() {
    let mut on = Recorder::start("ableset").await;
    let church = on.church.clone();
    let (grace, night) = ("001 Amazing Grace", "002 Silent Night");
    let ableset = on.connect_ableset(&[grace, night]).await;
    on.note("the note of its first slide", &ableset, 1).await;
    on.note("the note of its second slide", &ableset, 2).await;
    on.note("a note the song has no slide for", &ableset, 9)
        .await;
    on.plays("the next song starts", &ableset, night).await;
    on.note("the note of the new song's first slide", &ableset, 1)
        .await;
    on.post(
        "the operator shows a slide of another song",
        "/stage/state",
        slide_of(&church.joy, 0),
    )
    .await;
    on.plays("AbleSet goes back to the first song", &ableset, grace)
        .await;
    on.note("the note of its last slide", &ableset, 3).await;
    on.post(
        "the operator clears the screens",
        "/stage/clear",
        serde_json::Value::Null,
    )
    .await;
    on.note("the next note", &ableset, 2).await;
    on.finish();
}
