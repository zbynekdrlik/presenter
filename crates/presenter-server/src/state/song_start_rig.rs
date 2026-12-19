//! #1010: the rig of the song start tests. Every test drives the
//! REAL path — OSC UDP packets into the real listener, the real AbleSet
//! tracker against a controllable HTTP AbleSet — and records every stage
//! snapshot the live hub publishes (both the selected layout's and the
//! camera-crew one), so a wrong song that flashes for one frame fails.

use std::collections::{BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{extract::State, routing::get, Router};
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

pub(super) const ALPHA: &str = "077 Alpha";
pub(super) const BETA: &str = "085 Beta";
pub(super) const GAMMA: &str = "097 Gamma";
/// The songs of the setlist, in order; the lower-case word of the name marks
/// every text, group and name of a song.
pub(super) const SONGS: [&str; 3] = [ALPHA, BETA, GAMMA];

// ─── The controllable AbleSet ───

/// How AbleSet sends the body of a full answer (#1095). Its headers always
/// come at once (after `latency`).
#[derive(Clone, Copy)]
pub(super) enum BodyPace {
    AtOnce,
    /// In [`BODY_PARTS`] parts with this pause before each: a lossy network.
    Slowly(Duration),
    /// The first part, then nothing more.
    Stops,
}

pub(super) const BODY_PARTS: u32 = 6;

pub(super) struct FakeAbleSet {
    /// `(id, name)` of every song the setlist lists.
    pub(super) songs: Vec<(String, String)>,
    pub(super) active: Option<String>,
    /// How long an answer takes. It describes the moment the request ARRIVED,
    /// so a slow answer is as stale as it can be.
    pub(super) latency: Duration,
    pub(super) body: BodyPace,
    /// The connection is closed without an answer: AbleSet is down.
    pub(super) failing: bool,
    /// The same for that many requests from now on.
    pub(super) fail_next: u32,
    /// Answers carry an `ETag`, and a request with the current one gets a 304,
    /// as AbleSet does it. Off = a server that knows no `ETag`.
    pub(super) etag: bool,
    pub(super) requests: u32,
    /// Answers sent: a request the tracker dropped is not one.
    pub(super) answers: u32,
    /// Of these, the ones with the whole setlist …
    pub(super) full_answers: u32,
    /// … and the ones without a body (304).
    pub(super) not_modified: u32,
    /// The active song of the next answers, one each; then `active` again.
    pub(super) script: VecDeque<&'static str>,
}

#[derive(Clone)]
pub(super) struct AbleSetHandle(Arc<Mutex<FakeAbleSet>>);

impl AbleSetHandle {
    pub(super) async fn start() -> (Self, SocketAddr) {
        let songs = SONGS
            .iter()
            .map(|name| ((*name).to_string(), (*name).to_string()))
            .collect();
        let handle = Self(Arc::new(Mutex::new(FakeAbleSet {
            songs,
            active: Some(ALPHA.to_string()),
            latency: Duration::ZERO,
            body: BodyPace::AtOnce,
            failing: false,
            fail_next: 0,
            etag: true,
            requests: 0,
            answers: 0,
            full_answers: 0,
            not_modified: 0,
            script: VecDeque::new(),
        })));
        let app = Router::new()
            .route("/api/setlist", get(serve_setlist))
            .with_state(handle.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (handle, addr)
    }

    pub(super) fn with<T>(&self, f: impl FnOnce(&mut FakeAbleSet) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }

    pub(super) fn set_active(&self, id: &str) {
        self.with(|fake| fake.active = Some(id.to_string()));
    }

    /// AbleSet reports `id` only `delay` after now.
    pub(super) fn set_active_after(&self, id: &'static str, delay: Duration) {
        let handle = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            handle.set_active(id);
        });
    }

    pub(super) fn set_failing(&self, failing: bool) {
        self.with(|fake| fake.failing = failing);
    }

    pub(super) fn requests(&self) -> u32 {
        self.with(|fake| fake.requests)
    }

    pub(super) fn answers(&self) -> u32 {
        self.with(|fake| fake.answers)
    }

    /// The next answers name these songs, one each, then the active one again.
    pub(super) fn script(&self, ids: &[&'static str]) {
        self.with(|fake| fake.script = ids.iter().copied().collect());
    }

    /// Wait until the script is used up and one more answer was sent.
    pub(super) async fn script_done(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.with(|fake| fake.script.is_empty()) {
            assert!(Instant::now() < deadline, "the script was never served");
            tokio::time::sleep(ms(5)).await;
        }
        let served = self.answers();
        while self.answers() < served + 2 {
            assert!(Instant::now() < deadline, "no answer after the script");
            tokio::time::sleep(ms(5)).await;
        }
    }
}

async fn serve_setlist(State(handle): State<AbleSetHandle>, request: HeaderMap) -> Response {
    let (failing, latency, etag, pace, body) = handle.with(|fake| {
        fake.requests += 1;
        let songs: Vec<_> = fake
            .songs
            .iter()
            .map(|(id, name)| serde_json::json!({ "id": id, "meta": { "name": name } }))
            .collect();
        let active = match fake.script.pop_front() {
            Some(id) => Some(id.to_string()),
            None => fake.active.clone(),
        };
        // The active song comes after the songs, as in AbleSet's own answer.
        let (songs, active) = (serde_json::json!(songs), serde_json::json!(active));
        let body = format!("{{\"songs\":{songs},\"activeSongId\":{active}}}");
        let failing = fake.failing || fake.fail_next > 0;
        fake.fail_next = fake.fail_next.saturating_sub(1);
        (failing, fake.latency, fake.etag, fake.body, body)
    });
    tokio::time::sleep(latency).await;
    if failing {
        // Ends the task of this connection, which closes it; without the panic
        // hook, so nothing is printed.
        std::panic::resume_unwind(Box::new("AbleSet is down"));
    }
    let tag = etag.then(|| etag_of(&body));
    let known = request.get(header::IF_NONE_MATCH);
    if let Some(tag) = tag.clone().filter(|tag| known == Some(tag)) {
        handle.with(|fake| {
            fake.answers += 1;
            fake.not_modified += 1;
        });
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response();
    }
    let mut response = send_body(handle, body, pace).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    if let Some(tag) = tag {
        headers.insert(header::ETAG, tag);
    }
    response
}

/// A weak one made of the content, like Express's.
fn etag_of(body: &str) -> HeaderValue {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    HeaderValue::from_str(&format!("W/\"{:x}\"", hasher.finish())).unwrap()
}

/// The body of a full answer, counted once all of it was sent.
fn send_body(handle: AbleSetHandle, body: String, pace: BodyPace) -> Body {
    let sent = move || {
        handle.with(|fake| {
            fake.answers += 1;
            fake.full_answers += 1;
        });
    };
    if matches!(pace, BodyPace::AtOnce) {
        sent();
        return Body::from(body);
    }
    let part = body.len().div_ceil(BODY_PARTS as usize);
    let parts: Vec<Bytes> = body
        .as_bytes()
        .chunks(part)
        .map(Bytes::copy_from_slice)
        .collect();
    Body::from_stream(async_stream::stream! {
        for part in parts {
            if let BodyPace::Slowly(pause) = pace {
                tokio::time::sleep(pause).await;
            }
            yield Ok::<_, std::convert::Infallible>(part);
            if matches!(pace, BodyPace::Stops) {
                std::future::pending::<()>().await;
            }
        }
        sent();
    })
}

// ─── The rig ───

pub(super) fn slide(order: u32, main: &str, group: Option<&str>) -> Slide {
    let text = |value: &str| SlideText::new(value).unwrap();
    Slide::new(
        order,
        SlideContent::new(text(main), text(""), text(""), group.map(SlideGroup::new)),
    )
    .with_id(SlideId::new())
}

/// The shape of the six songs of 29.11: slide 0 has no text, only the
/// singers' group; the first text is slide 1.
pub(super) fn song(name: &str, word: &str) -> Presentation {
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

pub(super) struct Rig {
    pub(super) state: AppState,
    pub(super) ableset: AbleSetHandle,
    pub(super) osc: UdpSocket,
    pub(super) osc_target: SocketAddr,
    pub(super) frames: Arc<Mutex<Vec<(Instant, StageDisplaySnapshot)>>>,
    pub(super) recorder: tokio::task::JoinHandle<()>,
    pub(super) songs: Vec<Presentation>,
}

impl Rig {
    /// AbleSet plays Alpha and the stage shows its slide 2 (verse two).
    pub(super) async fn playing_alpha() -> Self {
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

    pub(super) async fn start() -> Self {
        let state = AppState::in_memory().await.unwrap();
        let songs = seed_songs(&state).await;
        let (ableset, addr) = AbleSetHandle::start().await;
        state.spawn_ableset_rebroadcast(&state.ableset_bridge);
        let rig = Self::assemble(state, ableset, songs).await;
        rig.track(addr).await;
        rig.wait_for_song("077").await;
        rig
    }

    /// A server on the database file `url`. `restarted` is the rig of the
    /// server that ran on it before (and is shut down): the same songs, the
    /// same AbleSet, whose settings the database already holds.
    pub(super) async fn on_database(url: &str, restarted: Option<Rig>) -> Self {
        let before = match restarted {
            Some(rig) => {
                rig.shut_down().await;
                Some((rig.ableset.clone(), rig.songs.clone()))
            }
            None => None,
        };
        let state = AppState::from_config(config_for_db(url)).await.unwrap();
        match before {
            Some((ableset, songs)) => Self::assemble(state, ableset, songs).await,
            None => {
                let songs = seed_songs(&state).await;
                let (ableset, addr) = AbleSetHandle::start().await;
                let rig = Self::assemble(state, ableset, songs).await;
                rig.track(addr).await;
                rig.wait_for_song("077").await;
                rig
            }
        }
    }

    /// Stop what would go on writing to the database. Nothing is saved.
    async fn shut_down(&self) {
        let mut ableset = self.state.ableset_settings().await.unwrap();
        ableset.enabled = false;
        self.state
            .ableset_bridge
            .apply_settings(ableset)
            .await
            .unwrap();
        let mut osc = self.state.osc_settings().await.unwrap();
        osc.enabled = false;
        let app = self.state.clone();
        self.state
            .osc_bridge
            .apply_settings(osc, app)
            .await
            .unwrap();
    }

    /// Follow the fake AbleSet (a saved setting).
    async fn track(&self, addr: SocketAddr) {
        let draft = AbleSetSettingsDraft {
            enabled: true,
            host: addr.ip().to_string(),
            osc_port: 39051,
            http_port: addr.port(),
            library_name: "Hymnal".to_string(),
            song_prefix_length: 3,
        };
        self.state
            .update_ableset_settings(draft, SettingsAuditSource::HttpSetter, "test")
            .await
            .unwrap();
    }

    async fn assemble(state: AppState, ableset: AbleSetHandle, songs: Vec<Presentation>) -> Self {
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

        let (osc, osc_target) = start_osc(&state).await;
        Self {
            state,
            ableset,
            osc,
            osc_target,
            frames,
            recorder,
            songs,
        }
    }

    /// Wait until the notes are resolved to this song. The status has it a
    /// moment sooner, and a note in between finds no song at all.
    pub(super) async fn wait_for_song(&self, prefix: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if self.state.song_observation().prefix() == prefix {
                return;
            }
            assert!(Instant::now() < deadline, "the tracker never saw {prefix}");
            tokio::time::sleep(ms(5)).await;
        }
    }

    /// Send the note of slide `index` (production's one-based velocity).
    pub(super) async fn note(&self, index: i32) -> Instant {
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
    pub(super) async fn click(&self, song: usize, index: usize) {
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

    pub(super) fn frames_since(&self, since: Instant) -> Vec<StageDisplaySnapshot> {
        assert!(!self.recorder.is_finished(), "the recorder stopped");
        let frames = self.frames.lock().unwrap();
        frames
            .iter()
            .filter(|(at, _)| *at >= since)
            .map(|(_, frame)| frame.clone())
            .collect()
    }

    /// Wait until the LAST published frame satisfies `check`; when it came.
    /// Every broadcast publishes the camera-crew frame and then the one of the
    /// displays' layout: only that one ends the wait, or the second could
    /// still arrive after the test's next step began.
    pub(super) async fn wait_for(
        &self,
        what: &str,
        check: impl Fn(&StageDisplaySnapshot) -> bool,
    ) -> Instant {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let last = self.frames.lock().unwrap().last().cloned();
            if let Some((at, frame)) = &last {
                if frame.layout.code != "camera-crew" && check(frame) {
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

    pub(super) async fn wait_for_slide(&self, song: usize, index: usize) -> Instant {
        let slide_id = self.songs[song].slides[index].id;
        self.wait_for(&format!("{} slide {index}", SONGS[song]), |frame| {
            frame.current_slide_id == Some(slide_id)
        })
        .await
    }

    /// The `(song, slide)` order shown since `since`, repeats collapsed.
    pub(super) fn slides_since(&self, since: Instant) -> Vec<(usize, usize)> {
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

/// What the stage shows now, as `GET /stage/snapshot` answers it.
pub(super) async fn stage_now(rig: &Rig) -> StageDisplaySnapshot {
    let read = rig.state.stage_display_snapshot("worship-snv").await;
    read.unwrap().unwrap()
}

async fn seed_songs(state: &AppState) -> Vec<Presentation> {
    let songs: Vec<_> = SONGS
        .iter()
        .map(|name| song(name, &name[4..].to_lowercase()))
        .collect();
    let library = Library::new("Hymnal", songs.clone())
        .unwrap()
        .with_id(LibraryId::new());
    state.repository.upsert_library(&library).await.unwrap();
    songs
}

fn config_for_db(url: &str) -> crate::config::ServerConfig {
    crate::config::ServerConfig {
        http: crate::config::HttpConfig { port: 0 },
        database: crate::config::DatabaseConfig {
            url: url.to_string(),
        },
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

pub(super) async fn start_osc(state: &AppState) -> (UdpSocket, SocketAddr) {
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

pub(super) fn current_text(frame: &StageDisplaySnapshot) -> &str {
    frame.current.as_ref().map_or("", |slide| &slide.main)
}

/// The songs this frame describes by its name, texts and groups. The next
/// song's name is checked on its own by [`mixed`].
pub(super) fn songs_in(frame: &StageDisplaySnapshot) -> BTreeSet<&'static str> {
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
pub(super) fn mixed(frame: &StageDisplaySnapshot) -> bool {
    let songs = songs_in(frame);
    if songs.len() > 1 {
        return true;
    }
    match frame.next_song_name.as_deref() {
        None => false,
        Some(GAMMA) => !songs.contains("beta"),
        Some(BETA | ALPHA) => !songs.contains("alpha"),
        // Some tests add it at the end of the setlist.
        Some("200 Foreign") => !songs.contains("gamma"),
        Some(_) => true,
    }
}

pub(super) fn describe(frame: &StageDisplaySnapshot) -> String {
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

pub(super) fn mixed_frames(frames: &[StageDisplaySnapshot]) -> Vec<String> {
    frames.iter().filter(|f| mixed(f)).map(describe).collect()
}

/// The frames that describe any song but `allowed`.
pub(super) fn frames_of_other_songs(frames: &[StageDisplaySnapshot], allowed: &str) -> Vec<String> {
    frames
        .iter()
        .filter(|frame| songs_in(frame).iter().any(|song| *song != allowed))
        .map(describe)
        .collect()
}

pub(super) const NONE: Vec<String> = Vec::new();

pub(super) fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}
