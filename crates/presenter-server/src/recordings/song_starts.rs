//! Starts of songs as they happened at SNV, played again (#1142).
//!
//! `song_starts.txt` has one example of every kind found in the journal of
//! 16.–27.12.2026: when AbleSet changed the song, when it did not answer, when
//! the notes came and when the operator chose a slide. The lines with `>` are
//! what happened, in seconds from the first slide's note (songs are letters).
//! The line below them is what the TVs showed one after the other.
//!
//! Every start has a server of its own and takes the time it took, so they are
//! played side by side.

use std::time::Duration;

use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use super::ableset::AbleSet;
use super::church::{self, Song};
use super::recorder::messages_to_a_tv;
use super::service::{free_port, Service};
use super::text;

const FILE: &str = "song_starts";
const SONGS: [&str; 4] = ["001 A", "002 B", "003 C", "004 D"];
/// The song the operator chooses a slide of. AbleSet plays another one.
const BY_HAND: usize = 3;
const SLIDES: usize = 6;
/// The slide that is on before a start.
const ON_BEFORE: i32 = 3;
const SIDE_BY_SIDE: usize = 20;
/// The longest time after which a start still changes the TVs by itself.
const LATEST: Duration = Duration::from_millis(4500);
/// Much longer than the longest start takes.
const TOO_LONG: Duration = Duration::from_secs(120);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn song_starts() {
    let recorded = text::commands(FILE);
    let starts = recorded.trim_end().split("\n\n").map(|entry| {
        let happened: Vec<String> = entry
            .lines()
            .filter(|line| line.starts_with("==") || line.starts_with('>'))
            .map(ToString::to_string)
            .collect();
        let title = happened[0].clone();
        async move {
            let played = tokio::spawn(tokio::time::timeout(TOO_LONG, play(happened)));
            played.await.unwrap().expect(&title)
        }
    });
    let played: Vec<String> = stream::iter(starts).buffered(SIDE_BY_SIDE).collect().await;
    text::finish(FILE, &(played.join("\n\n") + "\n"));
}

/// Something that happened, and when.
enum Event<'a> {
    Plays(Option<&'a str>),
    Silent,
    Answers,
    Note(i32),
    ByHand,
}

impl<'a> Event<'a> {
    fn of(what: &'a str) -> Self {
        match what.split_once(" plays ") {
            Some((_, "-")) => Self::Plays(None),
            Some((_, letter)) => {
                let song = SONGS.iter().find(|name| name.ends_with(letter));
                Self::Plays(Some(song.unwrap()))
            }
            None if what == "AbleSet is silent" => Self::Silent,
            None if what == "AbleSet answers" => Self::Answers,
            None if what == "by hand" => Self::ByHand,
            None => Self::Note(what.strip_prefix("note ").unwrap().parse().unwrap()),
        }
    }
}

/// The lines of one start with what the TVs showed.
async fn play(happened: Vec<String>) -> String {
    let home = tempfile::tempdir().unwrap();
    let mut service = Service::start(&home.path().join("church.db")).await;
    let base = format!("http://{}", service.pages);
    let http = text::client();
    let songs = church::hymns(&http, &base, &SONGS, SLIDES).await;
    let ableset = AbleSet::start(&SONGS, free_port()).await;
    church::follow_ableset(&http, &base, &ableset).await;
    ableset.is_read().await;
    let mut screens = messages_to_a_tv(service.pages).await;
    ableset.note(ON_BEFORE).await;
    let on = format!("A {ON_BEFORE}");
    while shown(&screens.recv().await.unwrap()).as_deref() != Some(&on) {}

    let mut events = Vec::new();
    for line in happened.iter().filter_map(|line| line.strip_prefix("> ")) {
        let (at, what) = line.split_once(' ').unwrap();
        if at == "before:" {
            if let Event::Plays(None) = Event::of(what) {
                ableset.now_plays(None);
                ableset.is_read().await;
            }
        } else {
            events.push((at.parse::<f64>().unwrap(), Event::of(what)));
        }
    }
    let first = events[0].0;
    let began = Instant::now() + Duration::from_millis(200);
    for (at, event) in &events {
        tokio::time::sleep_until(began + Duration::from_secs_f64(at - first)).await;
        match event {
            Event::Plays(song) => {
                ableset.answers_again();
                ableset.now_plays(*song);
            }
            Event::Silent => ableset.falls_silent(),
            Event::Answers => ableset.answers_again(),
            Event::Note(slide) => ableset.note(*slide).await,
            Event::ByHand => choose(&http, &base, &songs[BY_HAND]).await,
        }
    }
    tokio::time::sleep(LATEST).await;

    let mut lines = happened;
    let tvs = in_order(on, &mut screens);
    lines.push(format!("TVs: {}", tvs.join(", ")));
    let now = http.get(format!("{base}/stage/snapshot"));
    let now: Value = now.send().await.unwrap().json().await.unwrap();
    let now = describe(&now);
    if tvs.last() != Some(&now) {
        lines.push(format!("a screen switched on now: {now}"));
    }
    service.end().await;
    lines.join("\n")
}

/// The operator chooses the last slide but one.
async fn choose(http: &reqwest::Client, base: &str, song: &Song) {
    let slide = &song.slides[SLIDES - 2];
    let body = json!({ "presentationId": song.id, "currentSlideId": slide });
    let request = http.post(format!("{base}/stage/state")).json(&body);
    assert!(request.send().await.unwrap().status().is_success());
}

/// What the TVs showed since `on`, without repeating what stayed. The monitor
/// of the crew always gets the same.
fn in_order(on: String, screens: &mut UnboundedReceiver<Value>) -> Vec<String> {
    let (mut tvs, mut crew) = (vec![on.clone()], vec![on]);
    while let Ok(message) = screens.try_recv() {
        if message["type"] != "stage" {
            continue;
        }
        let snapshot = &message["snapshot"];
        let screen = match snapshot["layout"]["code"].as_str() {
            Some("camera-crew") => &mut crew,
            _ => &mut tvs,
        };
        let now = describe(snapshot);
        if screen.last() != Some(&now) {
            screen.push(now);
        }
    }
    assert_eq!(tvs, crew, "the TVs and the crew's monitor");
    tvs
}

/// The TVs' slide in a live message; `None` for the crew's monitor.
fn shown(message: &Value) -> Option<String> {
    let snapshot = &message["snapshot"];
    let tv = message["type"] == "stage" && snapshot["layout"]["code"] != "camera-crew";
    tv.then(|| describe(snapshot))
}

/// The song and its slide. A song's name that belongs to another song is told.
fn describe(snapshot: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    if snapshot["songStartPending"] == json!(true) {
        return "waits".to_string();
    }
    let (name, words) = (
        text(&snapshot["songName"]),
        text(&snapshot["current"]["main"]),
    );
    // AbleSet's names have the number of the song.
    let name = name.trim_start_matches(|one: char| one.is_ascii_digit() || one == ' ');
    match (name, words.as_str()) {
        ("", "") => "nothing".to_string(),
        (name, "") => format!("{name} without a slide"),
        (name, words) if words.starts_with(name) && !name.is_empty() => words.to_string(),
        (name, words) => format!("{words} under the name {name:?}"),
    }
}
