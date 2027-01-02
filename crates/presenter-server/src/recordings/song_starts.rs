//! Starts of songs as they happened at SNV, played again (#1142).
//!
//! `song_starts.txt` has one example of every kind found in the journal of
//! 16.–27.12.2026: when AbleSet changed the song, when it did not answer, when
//! the notes came and when the operator chose a slide. The lines with `>` are
//! what happened, in seconds from the first slide's note (songs are letters).
//! The line below them is what the TVs showed one after the other; in brackets
//! what the next picture replaced at once. A page is told the newest picture
//! only, so it sees such a flash or it does not. A busy machine can need longer
//! for the picture of a wait than the start waited, and then nobody saw it wait:
//! the slide itself came as late as after a wait.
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
use super::service::Service;
use super::text;
use crate::osc::song_start::SETTLE;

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
/// Nobody sees a picture that is on for less.
const FLASH: Duration = Duration::from_millis(100);
/// The server reads AbleSet's song every 0.25 s.
const READ_WITHIN: Duration = Duration::from_millis(270);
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
        let recorded = entry.lines().find_map(|line| line.strip_prefix(TVS));
        let recorded = recorded.unwrap_or_default().to_string();
        async move {
            let played = tokio::spawn(tokio::time::timeout(TOO_LONG, play(happened, recorded)));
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

/// When the things of a start are due.
struct Timetable {
    began: Instant,
}

impl Timetable {
    /// Waits for what comes `at` seconds after the first thing. A busy machine
    /// wakes late, and then everything after it comes as much later: a note must
    /// not stand nearer to the change before it than it did in the hall.
    async fn reach(&mut self, at: f64) {
        let due = self.began + Duration::from_secs_f64(at);
        tokio::time::sleep_until(due).await;
        self.began += due.elapsed();
    }
}

#[tokio::test(start_paused = true)]
async fn what_follows_a_late_change_comes_as_much_later() {
    let began = Instant::now();
    let mut times = Timetable { began };
    tokio::time::advance(Duration::from_millis(500)).await;
    times.reach(0.0).await;
    times.reach(2.1).await;
    assert!(began.elapsed() >= Duration::from_millis(2600));
}

const TVS: &str = "TVs: ";
const WAITS: &str = "waits";

/// The lines of one start with what the TVs showed.
async fn play(happened: Vec<String>, recorded: String) -> String {
    let home = tempfile::tempdir().unwrap();
    let mut service = Service::start(&home.path().join("church.db")).await;
    let base = format!("http://{}", service.pages);
    let http = text::client();
    let songs = church::hymns(&http, &base, &SONGS, SLIDES).await;
    let ableset = AbleSet::start(&SONGS, crate::ports::free()).await;
    church::follow_ableset(&http, &base, &ableset).await;
    ableset.is_read().await;
    let mut screens = messages_to_a_tv(service.pages).await;
    ableset.note(ON_BEFORE).await;
    let on = format!("A {ON_BEFORE}");
    while shown(&screens.recv().await.unwrap().1).as_deref() != Some(&on) {}
    let is_on = Instant::now();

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
    let mut times = Timetable {
        began: Instant::now() + Duration::from_millis(200),
    };
    let mut is_silent = false;
    let mut notes = Vec::new();
    for (index, (at, event)) in events.iter().enumerate() {
        times.reach(at - first).await;
        match event {
            Event::Plays(song) => {
                ableset.answers_again();
                ableset.now_plays(*song);
                // A busy machine lets the server read it later than the hall's
                // does, and then a change stood too near to the note after it:
                // what follows comes as much later. After a silence the server
                // is late by itself, and of a change in the moment AbleSet falls
                // silent it learns nothing.
                let unread =
                    matches!(events.get(index + 1), Some((next, Event::Silent)) if next == at);
                if !std::mem::take(&mut is_silent) && !unread {
                    times.began += service.learns(*song).await.saturating_sub(READ_WITHIN);
                }
            }
            Event::Silent => {
                is_silent = true;
                ableset.falls_silent();
            }
            Event::Answers => {
                is_silent = false;
                ableset.answers_again();
            }
            Event::Note(slide) => {
                notes.push(Instant::now());
                ableset.note(*slide).await;
            }
            Event::ByHand => choose(&http, &base, &songs[BY_HAND]).await,
        }
    }
    tokio::time::sleep(LATEST).await;

    let mut lines = happened;
    let tvs = in_order(on, is_on, &mut screens);
    lines.push(format!("{TVS}{}", as_recorded(&recorded, &tvs, &notes)));
    let now = http.get(format!("{base}/stage/snapshot"));
    let now: Value = now.send().await.unwrap().json().await.unwrap();
    let now = describe(&now);
    if tvs.last().map(|last| &last.what) != Some(&now) {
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

/// A picture on the TVs.
struct Picture {
    what: String,
    at: Instant,
    is_flash: bool,
}

/// What the TVs showed since `on`, without repeating what stayed. The monitor
/// of the crew always gets the same.
fn in_order(
    on: String,
    since: Instant,
    screens: &mut UnboundedReceiver<(Instant, Value)>,
) -> Vec<Picture> {
    let first = || Picture {
        what: on.clone(),
        at: since,
        is_flash: false,
    };
    let (mut tvs, mut crew) = (vec![first()], vec![first()]);
    while let Ok((at, message)) = screens.try_recv() {
        if message["type"] != "stage" {
            continue;
        }
        let snapshot = &message["snapshot"];
        let screen: &mut Vec<Picture> = match snapshot["layout"]["code"].as_str() {
            Some("camera-crew") => &mut crew,
            _ => &mut tvs,
        };
        let what = describe(snapshot);
        let is_first = screen.len() == 1;
        if let Some(last) = screen.last_mut().filter(|last| last.what != what) {
            last.is_flash = !is_first && at.duration_since(last.at) < FLASH;
            screen.push(Picture {
                what,
                at,
                is_flash: false,
            });
        }
    }
    let names = |screen: &[Picture]| -> Vec<String> {
        screen.iter().map(|picture| picture.what.clone()).collect()
    };
    assert_eq!(names(&tvs), names(&crew), "the TVs and the crew's monitor");
    tvs
}

/// The line of what was shown. It is the recorded one when nothing else than
/// some of its flashes is missing, or one wait that nobody saw.
fn as_recorded(recorded: &str, shown: &[Picture], notes: &[Instant]) -> String {
    let names: Vec<&str> = shown.iter().map(|one| one.what.as_str()).collect();
    let ways = without_some_flashes(recorded);
    let with_a_wait = |before: usize| {
        let mut names = names.clone();
        names.insert(before, WAITS);
        names
    };
    let mut late = (1..shown.len()).filter(|&index| came_after_a_wait(shown, index, notes));
    if ways.contains(&names) || late.any(|index| ways.contains(&with_a_wait(index))) {
        return recorded.to_string();
    }
    let line = shown.iter().map(|one| match one.is_flash {
        true => format!("({})", one.what),
        false => one.what.clone(),
    });
    line.collect::<Vec<_>>().join(", ")
}

/// Whether this picture came so long after its note as a start waits.
fn came_after_a_wait(shown: &[Picture], index: usize, notes: &[Instant]) -> bool {
    let before = shown[index - 1].at;
    let note = notes.iter().find(|note| **note > before);
    note.is_some_and(|note| shown[index].at >= *note + SETTLE)
}

/// Every way in which a TV can see the recorded line.
fn without_some_flashes(recorded: &str) -> Vec<Vec<&str>> {
    let mut ways: Vec<Vec<&str>> = vec![Vec::new()];
    for one in recorded.split(", ") {
        let flash = one
            .strip_prefix('(')
            .and_then(|flash| flash.strip_suffix(')'));
        let skipped = flash.map(|_| ways.clone()).unwrap_or_default();
        for way in &mut ways {
            // What was between two of the same was skipped.
            if way.last() != Some(&flash.unwrap_or(one)) {
                way.push(flash.unwrap_or(one));
            }
        }
        ways.extend(skipped);
    }
    ways
}

#[test]
fn a_flash_may_be_missing_and_nothing_else() {
    let ways = without_some_flashes("A 3, (waits), A 3, B 1");
    assert_eq!(
        ways,
        [vec!["A 3", "waits", "A 3", "B 1"], vec!["A 3", "B 1"]]
    );
    assert_eq!(without_some_flashes("A 3, B 1"), [vec!["A 3", "B 1"]]);
}

#[test]
fn a_wait_nobody_saw_is_known_by_the_late_slide() {
    let began = Instant::now();
    let at = |ms| began + Duration::from_millis(ms);
    let seen = |slide_at| {
        [("A 3", 0), ("B without a slide", 100), ("B 1", slide_at)].map(|(what, ms)| Picture {
            what: what.to_string(),
            at: at(ms),
            is_flash: false,
        })
    };
    let recorded = "A 3, B without a slide, waits, B 1";
    let notes = [at(2000)];
    assert_eq!(as_recorded(recorded, &seen(2400), &notes), recorded);
    let at_once = "A 3, B without a slide, B 1";
    assert_eq!(as_recorded(recorded, &seen(2020), &notes), at_once);
    assert_eq!(as_recorded(at_once, &seen(2400), &notes), at_once);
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
        return WAITS.to_string();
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
