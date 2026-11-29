//! #1010: what a stage display is told at a song start. Every test drives the
//! REAL path — OSC UDP packets into the real listener, the real AbleSet
//! tracker against a controllable HTTP AbleSet — and records every stage
//! snapshot the live hub publishes (both the selected layout's and the
//! camera-crew one), so a wrong song that flashes for one frame fails.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use presenter_core::{
    AbleSetSettingsDraft, Library, LibraryId, OscSettings, Presentation, PresentationId, Slide,
    SlideContent, SlideGroup, SlideId, SlideText, StageDisplaySnapshot, VelocityMode,
};
use presenter_persistence::SettingsAuditSource;
use rosc::{encoder, OscMessage, OscPacket, OscType};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::broadcast::error::RecvError;

use super::AppState;
use crate::live::LiveEvent;

const ALPHA: &str = "077 Alpha";
const BETA: &str = "085 Beta";
const GAMMA: &str = "097 Gamma";
/// The songs of the setlist, in order; the lower-case word of the name marks
/// every text, group and name of a song.
const SONGS: [&str; 3] = [ALPHA, BETA, GAMMA];

// ─── The controllable AbleSet ───

struct FakeAbleSet {
    /// `(id, name)` of every song the setlist lists.
    songs: Vec<(String, String)>,
    active: Option<String>,
    /// How long an answer takes. It describes the moment the request ARRIVED,
    /// so a slow answer is as stale as it can be.
    latency: Duration,
    failing: bool,
    requests: u32,
}

#[derive(Clone)]
struct AbleSetHandle(Arc<Mutex<FakeAbleSet>>);

impl AbleSetHandle {
    async fn start() -> (Self, SocketAddr) {
        let songs = SONGS
            .iter()
            .map(|name| ((*name).to_string(), (*name).to_string()))
            .collect();
        let handle = Self(Arc::new(Mutex::new(FakeAbleSet {
            songs,
            active: Some(ALPHA.to_string()),
            latency: Duration::ZERO,
            failing: false,
            requests: 0,
        })));
        let app = Router::new()
            .route("/api/setlist", get(serve_setlist))
            .with_state(handle.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (handle, addr)
    }

    fn with<T>(&self, f: impl FnOnce(&mut FakeAbleSet) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }

    fn set_active(&self, id: &str) {
        self.with(|fake| fake.active = Some(id.to_string()));
    }

    /// AbleSet reports `id` only `delay` after now.
    fn set_active_after(&self, id: &'static str, delay: Duration) {
        let handle = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            handle.set_active(id);
        });
    }

    fn set_failing(&self, failing: bool) {
        self.with(|fake| fake.failing = failing);
    }

    fn requests(&self) -> u32 {
        self.with(|fake| fake.requests)
    }
}

async fn serve_setlist(State(handle): State<AbleSetHandle>) -> axum::response::Response {
    let (failing, latency, body) = handle.with(|fake| {
        fake.requests += 1;
        let songs: Vec<_> = fake
            .songs
            .iter()
            .map(|(id, name)| serde_json::json!({ "id": id, "meta": { "name": name } }))
            .collect();
        let body = serde_json::json!({ "activeSongId": fake.active, "songs": songs });
        (fake.failing, fake.latency, body)
    });
    tokio::time::sleep(latency).await;
    if failing {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    Json(body).into_response()
}

// ─── The rig ───

fn slide(order: u32, main: &str, group: Option<&str>) -> Slide {
    let text = |value: &str| SlideText::new(value).unwrap();
    Slide::new(
        order,
        SlideContent::new(text(main), text(""), text(""), group.map(SlideGroup::new)),
    )
    .with_id(SlideId::new())
}

/// The shape of the six songs of 29.11: slide 0 has no text, only the
/// singers' group; the first text is slide 1.
fn song(name: &str, word: &str) -> Presentation {
    let slides = vec![
        slide(0, "", Some(&format!("{word} singers"))),
        slide(1, &format!("{word} verse one"), None),
        slide(
            2,
            &format!("{word} verse two"),
            Some(&format!("{word} choir")),
        ),
        slide(3, &format!("{word} verse three"), None),
    ];
    Presentation::new(name, slides)
        .unwrap()
        .with_id(PresentationId::new())
}

struct Rig {
    state: AppState,
    ableset: AbleSetHandle,
    osc: UdpSocket,
    osc_target: SocketAddr,
    frames: Arc<Mutex<Vec<(Instant, StageDisplaySnapshot)>>>,
    recorder: tokio::task::JoinHandle<()>,
    songs: Vec<Presentation>,
}

impl Rig {
    /// AbleSet plays Alpha and the stage shows its slide 2 (verse two).
    async fn playing_alpha() -> Self {
        let rig = Self::start().await;
        rig.note(2).await;
        rig.wait_for("Alpha's verse two on the stage", |frame| {
            current_text(frame) == "alpha verse two"
        })
        .await;
        // The first note of the rig is no part of any scenario.
        tokio::time::sleep(ms(150)).await;
        rig.frames.lock().unwrap().clear();
        rig
    }

    async fn start() -> Self {
        let state = AppState::in_memory().await.unwrap();
        let songs: Vec<_> = SONGS
            .iter()
            .map(|name| song(name, &name[4..].to_lowercase()))
            .collect();
        let library = Library::new("Hymnal", songs.clone())
            .unwrap()
            .with_id(LibraryId::new());
        state.repository.upsert_library(&library).await.unwrap();

        let frames = Arc::new(Mutex::new(Vec::new()));
        let mut rx = state.live_hub.subscribe();
        let sink = frames.clone();
        let recorder = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(LiveEvent::Stage { snapshot }) => {
                        sink.lock().unwrap().push((Instant::now(), snapshot));
                    }
                    Ok(_) => {}
                    Err(RecvError::Closed) => break,
                    // A missed frame could be the wrong one.
                    Err(RecvError::Lagged(missed)) => panic!("{missed} frames missed"),
                }
            }
        });

        let (ableset, addr) = AbleSetHandle::start().await;
        state.spawn_ableset_rebroadcast(&state.ableset_bridge);
        let draft = AbleSetSettingsDraft {
            enabled: true,
            host: addr.ip().to_string(),
            osc_port: 39051,
            http_port: addr.port(),
            library_name: "Hymnal".to_string(),
            song_prefix_length: 3,
        };
        state
            .update_ableset_settings(draft, SettingsAuditSource::HttpSetter, "test")
            .await
            .unwrap();

        let (osc, osc_target) = start_osc(&state).await;
        let rig = Self {
            state,
            ableset,
            osc,
            osc_target,
            frames,
            recorder,
            songs,
        };
        rig.wait_for_song("077").await;
        rig
    }

    async fn wait_for_song(&self, prefix: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let song = self.state.current_ableset_song().await;
            if song.is_some_and(|song| song.prefix == prefix) {
                return;
            }
            assert!(Instant::now() < deadline, "the tracker never saw {prefix}");
            tokio::time::sleep(ms(5)).await;
        }
    }

    /// Send the note of slide `index` (production's one-based velocity).
    async fn note(&self, index: i32) -> Instant {
        let packet = OscPacket::Message(OscMessage {
            addr: "/note".to_string(),
            args: vec![OscType::Int(20), OscType::Int(index + 1)],
        });
        let bytes = encoder::encode(&packet).unwrap();
        let sent = Instant::now();
        self.osc.send_to(&bytes, self.osc_target).await.unwrap();
        sent
    }

    /// The operator clicks slide `index` of song number `song`.
    async fn click(&self, song: usize, index: usize) {
        let presentation = &self.songs[song];
        let next = presentation.slides.get(index + 1).map(|slide| slide.id);
        self.state
            .update_stage_state(
                presentation.id,
                presentation.slides[index].id,
                next,
                None,
                None,
            )
            .await
            .unwrap();
    }

    fn frames_since(&self, since: Instant) -> Vec<StageDisplaySnapshot> {
        assert!(!self.recorder.is_finished(), "the recorder stopped");
        let frames = self.frames.lock().unwrap();
        frames
            .iter()
            .filter(|(at, _)| *at >= since)
            .map(|(_, frame)| frame.clone())
            .collect()
    }

    /// Wait until the LAST published frame satisfies `check`; when it came.
    async fn wait_for(&self, what: &str, check: impl Fn(&StageDisplaySnapshot) -> bool) -> Instant {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let last = self.frames.lock().unwrap().last().cloned();
            if let Some((at, frame)) = &last {
                if check(frame) {
                    return *at;
                }
            }
            assert!(
                Instant::now() < deadline,
                "never saw: {what}; last frame: {}",
                last.map(|(_, frame)| describe(&frame)).unwrap_or_default()
            );
            tokio::time::sleep(ms(5)).await;
        }
    }

    async fn wait_for_slide(&self, song: usize, index: usize) -> Instant {
        let slide_id = self.songs[song].slides[index].id;
        self.wait_for(&format!("{} slide {index}", SONGS[song]), |frame| {
            frame.current_slide_id == Some(slide_id)
        })
        .await
    }

    /// The `(song, slide)` order shown since `since`, repeats collapsed.
    fn slides_since(&self, since: Instant) -> Vec<(usize, usize)> {
        let mut shown = Vec::new();
        for frame in self.frames_since(since) {
            let Some(id) = frame.current_slide_id else {
                continue;
            };
            let place = self.songs.iter().enumerate().find_map(|(song, p)| {
                let index = p.slides.iter().position(|slide| slide.id == id)?;
                Some((song, index))
            });
            if let Some(place) = place {
                if shown.last() != Some(&place) {
                    shown.push(place);
                }
            }
        }
        shown
    }
}

async fn start_osc(state: &AppState) -> (UdpSocket, SocketAddr) {
    for _ in 0..20 {
        let probe = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let now = chrono::Utc::now();
        let mode = VelocityMode::OneBased;
        let settings = OscSettings::new(true, port, "/note".to_string(), mode, now, now);
        let started = state
            .osc_bridge
            .apply_settings(settings, state.clone())
            .await;
        if started.is_ok() {
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            return (socket, SocketAddr::from(([127, 0, 0, 1], port)));
        }
    }
    panic!("no free OSC port");
}

// ─── What a frame says ───

fn current_text(frame: &StageDisplaySnapshot) -> &str {
    frame.current.as_ref().map_or("", |slide| &slide.main)
}

/// The songs this frame describes by its name, texts and groups. The next
/// song's name is checked on its own by [`mixed`].
fn songs_in(frame: &StageDisplaySnapshot) -> BTreeSet<&'static str> {
    let mut texts = vec![
        frame.song_name.clone().unwrap_or_default(),
        frame.presentation_name.clone().unwrap_or_default(),
    ];
    for slide in frame.current.iter().chain(frame.next.iter()) {
        texts.push(slide.main.clone());
        texts.push(slide.group.clone().unwrap_or_default());
    }
    texts.extend(frame.upcoming_groups.iter().map(|group| group.name.clone()));
    let all = texts.join("|").to_lowercase();
    ["alpha", "beta", "gamma"]
        .into_iter()
        .filter(|word| all.contains(word))
        .collect()
}

/// A frame that mixes two songs, or names a next song that does not follow
/// the song it shows.
fn mixed(frame: &StageDisplaySnapshot) -> bool {
    let songs = songs_in(frame);
    if songs.len() > 1 {
        return true;
    }
    match frame.next_song_name.as_deref() {
        None => false,
        Some(GAMMA) => !songs.contains("beta"),
        Some(BETA | ALPHA) => !songs.contains("alpha"),
        Some(_) => true,
    }
}

fn describe(frame: &StageDisplaySnapshot) -> String {
    let slide = |slide: &Option<presenter_core::StageDisplaySlide>| {
        slide.as_ref().map_or("-".to_string(), |slide| {
            format!("{:?}/{:?}", slide.main, slide.group)
        })
    };
    format!(
        "[{}] name={:?} next_name={:?} current={} next={}",
        frame.layout.code,
        frame.song_name,
        frame.next_song_name,
        slide(&frame.current),
        slide(&frame.next),
    )
}

fn mixed_frames(frames: &[StageDisplaySnapshot]) -> Vec<String> {
    frames.iter().filter(|f| mixed(f)).map(describe).collect()
}

/// The frames that describe any song but `allowed`.
fn frames_of_other_songs(frames: &[StageDisplaySnapshot], allowed: &str) -> Vec<String> {
    frames
        .iter()
        .filter(|frame| songs_in(frame).iter().any(|song| *song != allowed))
        .map(describe)
        .collect()
}

const NONE: Vec<String> = Vec::new();

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

// ─── The note comes before AbleSet's song change (29.11, songs 085 and 097) ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_note_before_the_song_change_never_shows_the_previous_song() {
    for delay in [0, 60, 200, 400, 700, 1100] {
        let rig = Rig::playing_alpha().await;
        let sent = rig.note(0).await;
        rig.ableset.set_active_after(BETA, ms(delay));
        rig.wait_for_slide(1, 0).await;
        tokio::time::sleep(ms(300)).await;

        let frames = rig.frames_since(sent);
        assert_eq!(
            frames_of_other_songs(&frames, "beta"),
            NONE,
            "AbleSet changed the song {delay} ms after the note"
        );
        assert_eq!(mixed_frames(&frames), NONE, "delay {delay} ms");
        assert_eq!(rig.slides_since(sent), [(1, 0)], "delay {delay} ms");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_during_the_wait_stay_in_order_and_reach_the_new_song() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(600));
    tokio::time::sleep(ms(200)).await;
    rig.note(1).await;
    tokio::time::sleep(ms(150)).await;
    rig.note(2).await;
    rig.wait_for_slide(1, 2).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert_eq!(rig.slides_since(sent), [(1, 0), (1, 1), (1, 2)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_ableset_answers_never_show_the_previous_song() {
    for delay in [100, 500] {
        let rig = Rig::playing_alpha().await;
        rig.ableset.with(|fake| fake.latency = ms(500));
        // Let a slow read get under way: it was asked before the note.
        tokio::time::sleep(ms(400)).await;
        let sent = rig.note(0).await;
        rig.ableset.set_active_after(BETA, ms(delay));
        rig.wait_for_slide(1, 0).await;
        tokio::time::sleep(ms(700)).await;

        let frames = rig.frames_since(sent);
        assert_eq!(
            frames_of_other_songs(&frames, "beta"),
            NONE,
            "AbleSet changed the song {delay} ms after the note"
        );
        assert_eq!(rig.slides_since(sent), [(1, 0)], "delay {delay} ms");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_reads_at_the_start_never_show_the_previous_song() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    let sent = rig.note(0).await;
    tokio::time::sleep(ms(450)).await;
    rig.ableset.set_active(BETA);
    rig.ableset.set_failing(false);
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(300)).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert_eq!(rig.slides_since(sent), [(1, 0)]);
}

/// A long outage puts the tracker on a back-off of seconds. The note must not
/// wait for the next scheduled read to learn that AbleSet is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_note_reads_ableset_at_once_after_an_outage() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    // After four failures the next scheduled read is 4 s away.
    let deadline = Instant::now() + Duration::from_secs(10);
    let before = rig.ableset.requests();
    while rig.ableset.requests() < before + 4 {
        assert!(Instant::now() < deadline, "the tracker stopped reading");
        tokio::time::sleep(ms(20)).await;
    }
    tokio::time::sleep(ms(100)).await;
    rig.ableset.set_active(BETA);
    rig.ableset.set_failing(false);

    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(1, 0).await;
    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert!(
        shown - sent < ms(900),
        "the first read after the note already names Beta, it took {:?}",
        shown - sent
    );
}

/// AbleSet stood on one song and another one is started: 29.11, 10:02:31 —
/// parked on 077 (not played since 9:05), 085 was started.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_another_song_than_the_parked_one_never_shows_the_parked_one() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(1800)).await;

    let sent = rig.note(0).await;
    rig.ableset.set_active_after(GAMMA, ms(500));
    rig.wait_for_slide(2, 0).await;
    tokio::time::sleep(ms(300)).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);
    assert_eq!(rig.slides_since(sent), [(2, 0)]);
}

/// Two jumps in quick succession, each reported 400 ms late: the first change
/// belongs to the first note, so it must not answer the second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_quick_jumps_end_on_the_second_song_only() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(400));
    tokio::time::sleep(ms(250)).await;
    let second = rig.note(0).await;
    rig.ableset.set_active_after(GAMMA, ms(400));
    rig.wait_for_slide(2, 0).await;

    let frames = rig.frames_since(second);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);
    assert_eq!(rig.slides_since(second), [(2, 0)]);
}

/// AbleSet reports the change only after the longest wait. Nothing can tell
/// this from a restart of Alpha in time; the late report must correct it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_after_the_wait_is_corrected_without_a_mixed_frame() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    let wrong = rig.wait_for_slide(0, 0).await;
    rig.ableset.set_active(BETA);
    let changed = Instant::now();
    let corrected = rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(300)).await;

    assert!(wrong - sent >= ms(1400), "waited only {:?}", wrong - sent);
    assert!(corrected - changed < ms(800), "{:?}", corrected - changed);
    let frames = rig.frames_since(sent);
    assert_eq!(mixed_frames(&frames), NONE);
    assert_eq!(rig.slides_since(sent), [(0, 0), (1, 0)]);
}

// ─── AbleSet changes the song before the note ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_change_clears_the_previous_text_and_never_mixes() {
    let rig = Rig::playing_alpha().await;
    let before = Instant::now();
    rig.ableset.set_active(BETA);
    rig.wait_for("Beta's name without any text", |frame| {
        frame.song_name.as_deref() == Some(BETA)
            && frame.current.is_none()
            && frame.next.is_none()
            && frame.next_song_name.as_deref() == Some(GAMMA)
    })
    .await;

    assert_eq!(mixed_frames(&rig.frames_since(before)), NONE);
    for layout in ["worship-snv", "camera-crew"] {
        let read = rig.state.stage_display_snapshot(layout).await;
        let read = read.unwrap().unwrap();
        assert!(!mixed(&read), "GET snapshot: {}", describe(&read));
        assert!(read.current.is_none(), "GET snapshot: {}", describe(&read));
        assert_eq!(read.song_name.as_deref(), Some(BETA));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_note_right_after_the_song_change_is_shown_at_once() {
    let rig = Rig::playing_alpha().await;
    let before = Instant::now();
    rig.ableset.set_active(BETA);
    rig.wait_for("Beta's name", |frame| {
        frame.song_name.as_deref() == Some(BETA) && frame.current.is_none()
    })
    .await;
    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(1, 0).await;

    assert!(shown - sent < ms(500), "took {:?}", shown - sent);
    assert_eq!(mixed_frames(&rig.frames_since(before)), NONE);
    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert!(
        frames
            .iter()
            .all(|frame| frame.song_name.as_deref() == Some(BETA)),
        "the new song's name must not blink"
    );
}

/// A song without a number in AbleSet's setlist has no song in Presenter. The
/// tracker used to keep the previous song, so its notes showed that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_without_a_number_never_shows_the_previous_song() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| {
        fake.songs.push(("intro".into(), "Intro".into()));
        fake.active = Some("intro".into());
    });
    rig.wait_for("an empty stage", |frame| songs_in(frame).is_empty())
        .await;
    let sent = rig.note(0).await;
    rig.note(1).await;
    tokio::time::sleep(ms(2200)).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "no song at all"), NONE);
    assert_eq!(rig.slides_since(sent), []);
}

// ─── What must keep working ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_of_the_same_song_shows_its_first_slide() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(0, 0).await;
    assert!(shown - sent < ms(2300), "took {:?}", shown - sent);
    rig.note(1).await;
    rig.wait_for_slide(0, 1).await;
    // And once more.
    let again = rig.note(0).await;
    let shown = rig.wait_for_slide(0, 0).await;

    assert!(shown - again < ms(2300), "took {:?}", shown - again);
    assert_eq!(rig.slides_since(sent), [(0, 0), (0, 1), (0, 0)]);
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_inside_a_song_are_shown_at_once_repeats_included() {
    let rig = Rig::playing_alpha().await;
    let start = Instant::now();
    for index in [3, 1, 2, 1, 3, 2] {
        let sent = rig.note(index).await;
        let shown = rig.wait_for_slide(0, index as usize).await;
        assert!(shown - sent < ms(250), "slide {index}: {:?}", shown - sent);
        tokio::time::sleep(ms(90)).await;
    }
    assert_eq!(
        rig.slides_since(start),
        [(0, 3), (0, 1), (0, 2), (0, 1), (0, 3), (0, 2)]
    );
}

/// The setlist lists the same song twice in a row, under two ids.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_song_twice_in_a_row_starts_again() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| {
        fake.songs.insert(1, ("alpha-again".into(), ALPHA.into()));
    });
    let sent = rig.note(0).await;
    rig.ableset.set_active_after("alpha-again", ms(300));
    let shown = rig.wait_for_slide(0, 0).await;

    assert!(shown - sent < ms(1300), "took {:?}", shown - sent);
    assert_eq!(rig.slides_since(sent), [(0, 0)]);
    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "alpha"), NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_ableset_down_the_last_known_song_still_follows_the_notes() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    tokio::time::sleep(ms(900)).await;

    let sent = rig.note(3).await;
    let shown = rig.wait_for_slide(0, 3).await;
    assert!(shown - sent < ms(250), "took {:?}", shown - sent);
    let restart = rig.note(0).await;
    let shown = rig.wait_for_slide(0, 0).await;
    assert!(shown - restart < ms(2300), "took {:?}", shown - restart);
    rig.note(1).await;
    rig.wait_for_slide(0, 1).await;
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

/// AbleSet answers slower than the longest wait: the note must still land.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_is_shown_even_when_ableset_never_answers_in_time() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| fake.latency = ms(5000));
    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(0, 0).await;
    assert!(shown - sent < ms(3200), "took {:?}", shown - sent);
}

// ─── The operator ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_operator_click_during_the_wait_is_never_overwritten() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(600));
    tokio::time::sleep(ms(200)).await;
    let clicked = Instant::now();
    rig.click(2, 1).await;
    rig.wait_for_slide(2, 1).await;
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(2500)).await;

    assert_eq!(rig.slides_since(clicked), [(2, 1)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);
    assert_eq!(mixed_frames(&frames), NONE);
}

/// The click is on the song AbleSet still reports, and the change comes just
/// after it: the correction is late, the click stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_correction_never_overwrites_an_operator_click() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    let clicked = Instant::now();
    rig.click(0, 3).await;
    rig.wait_for_slide(0, 3).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(700)).await;

    assert_eq!(rig.slides_since(clicked), [(0, 3)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "alpha"), NONE);
    assert!(frames.iter().all(|frame| frame.current.is_some()));
}

/// The click settles what is SHOWN, not which song AbleSet plays: the next
/// note still has to wait for the change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_note_after_a_click_during_the_wait_still_waits_for_the_new_song() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(700));
    tokio::time::sleep(ms(200)).await;
    let clicked = Instant::now();
    rig.click(1, 0).await;
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(100)).await;
    rig.note(1).await;
    rig.wait_for_slide(1, 1).await;

    assert_eq!(rig.slides_since(clicked), [(1, 0), (1, 1)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
}

/// A song the operator picked is shown under its own name, and AbleSet moving
/// on does not touch it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picked_song_keeps_its_own_name_and_survives_a_song_change() {
    let rig = Rig::playing_alpha().await;
    let clicked = Instant::now();
    rig.click(2, 1).await;
    rig.wait_for_slide(2, 1).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(500)).await;

    let frames = rig.frames_since(clicked);
    assert_eq!(mixed_frames(&frames), NONE);
    assert_eq!(rig.slides_since(clicked), [(2, 1)]);
    assert!(frames
        .iter()
        .all(|frame| frame.song_name.as_deref() == Some("Gamma")));
}

/// The broom during the wait is a manual action like a click.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_broom_during_the_wait_is_never_overwritten() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(500));
    tokio::time::sleep(ms(200)).await;
    let swept = Instant::now();
    rig.state.clear_stage().await.unwrap();
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(2500)).await;

    assert_eq!(rig.slides_since(swept), []);
    assert_eq!(mixed_frames(&rig.frames_since(swept)), NONE);
}

/// A swept stage holds no slide to protect: the next song's name comes at
/// once, as it always did, however soon after the broom AbleSet moves on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_swept_stage_takes_the_next_songs_name_at_once() {
    let rig = Rig::playing_alpha().await;
    let swept = Instant::now();
    rig.state.clear_stage().await.unwrap();
    rig.ableset.set_active(BETA);
    rig.wait_for("Beta's name on the swept stage", |frame| {
        frame.song_name.as_deref() == Some(BETA)
    })
    .await;

    let frames = rig.frames_since(swept);
    assert_eq!(mixed_frames(&frames), NONE);
    assert!(frames.iter().all(|frame| frame.current.is_none()));
}

/// Broadcasts that re-read the stage (timers, edits) run next to the clicks
/// and notes. None may publish what it read before a newer slide was shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_background_broadcast_never_brings_back_an_older_slide() {
    let rig = Rig::playing_alpha().await;
    let start = Instant::now();
    let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let broadcasts: Vec<_> = (0..4)
        .map(|_| {
            let (state, running) = (rig.state.clone(), running.clone());
            tokio::spawn(async move {
                while running.load(std::sync::atomic::Ordering::SeqCst) {
                    state.broadcast_stage_snapshots().await.unwrap();
                    tokio::time::sleep(ms(1)).await;
                }
            })
        })
        .collect();
    let mut clicked = vec![(0, 2)];
    for round in 0..60 {
        let place = (round % 3, 1 + round % 2);
        rig.click(place.0, place.1).await;
        clicked.push(place);
    }
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    for task in broadcasts {
        task.await.unwrap();
    }
    rig.wait_for_slide(2, 2).await;

    let mut shown = rig.slides_since(start);
    if shown.first() != clicked.first() {
        shown.insert(0, clicked[0]);
    }
    assert_eq!(shown, clicked, "an older slide came back");
    assert_eq!(mixed_frames(&rig.frames_since(start)), NONE);
}

// ─── The log ───

/// The INFO lines of the song-start log whose message contains `needle`.
fn logged(
    capture: &crate::tracing_capture::Capture,
    needle: &str,
) -> Vec<crate::tracing_capture::Captured> {
    let contains = |message: &str| message.contains(needle);
    capture
        .events("presenter::song_start")
        .into_iter()
        .filter(|event| event.level == tracing::Level::INFO)
        .filter(|event| event.field("message").is_some_and(contains))
        .collect()
}

#[tokio::test]
async fn the_log_times_the_note_the_change_and_the_correction() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_slide(1, 0).await;

    let notes = logged(&capture, "note received");
    let note = notes.last().expect("the note is logged");
    assert_eq!(note.field("index"), Some("0"));
    assert_eq!(note.field("prefix"), Some("077"));
    let changes = logged(&capture, "song change seen");
    let change = changes.last().expect("the song change is logged");
    assert_eq!(change.field("from"), Some("077"));
    assert_eq!(change.field("to"), Some("085"));
    let corrections = logged(&capture, "correction applied");
    assert_eq!(corrections.len(), 1);
    assert_eq!(corrections[0].field("from"), Some("077"));
    assert_eq!(corrections[0].field("to"), Some("085"));
    let elapsed = corrections[0].field("since_note_ms").unwrap_or_default();
    let elapsed: u64 = elapsed.parse().unwrap();
    assert!((1400..4000).contains(&elapsed), "{elapsed} ms");
}

#[tokio::test]
async fn a_burst_of_notes_cannot_flood_the_log() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    for round in 0..60 {
        rig.note(1 + round % 3).await;
        tokio::time::sleep(ms(2)).await;
    }
    rig.wait_for_slide(0, 3).await;
    tokio::time::sleep(ms(200)).await;

    let lines = logged(&capture, "").len();
    assert!((1..=30).contains(&lines), "{lines} INFO lines for 60 notes");
}
